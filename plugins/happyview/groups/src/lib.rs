//! `happyview.groups`: Atmosphere Groups (`org.atgrp`) from scripts. Every
//! read goes to the group's host as the caller, so a removed member loses
//! access at once. Joining and leaving go to the host through the caller's
//! own PDS.

extern crate alloc;

mod coverage;
mod groups;
mod nsid;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use happyview_plugin_sdk::{abi, host};
use happyview_plugin_sdk::{
    json, ApiExport, ApiSurface, BlobData, CallContext, CallerPdsProcedure, CallerSpaceGetBlob,
    CallerSpaceGetRecord, CallerSpaceListRecords, CallerSpaceListWriters, CallerSpacePutRecord,
    CallerSpacesList, PluginError, PluginInfo, RecordAction, RecordDecision, RecordScriptEvent,
    Value,
};

use groups::{Did, Groups, Network, Standing};

const SPACES_PAGE: u32 = 100;

// `library_plugin!` emits a panic handler for `no_std`, and this plugin links
// `std` through `happyview-scopes`, so it writes the same exports itself.
#[cfg_attr(target_arch = "wasm32", no_mangle)]
pub extern "C" fn alloc(size: u32) -> u32 {
    abi::alloc_bytes(size)
}

#[cfg_attr(target_arch = "wasm32", no_mangle)]
pub extern "C" fn dealloc(ptr: u32, size: u32) {
    abi::free_bytes(ptr, size)
}

#[cfg_attr(target_arch = "wasm32", no_mangle)]
pub extern "C" fn plugin_info() -> i64 {
    abi::return_ok(&PluginInfo::new("happyview-groups", "Groups", "0.1.0"))
}

#[cfg_attr(target_arch = "wasm32", no_mangle)]
pub extern "C" fn get_api_surface() -> i64 {
    abi::return_ok(&surface())
}

#[cfg_attr(target_arch = "wasm32", no_mangle)]
pub extern "C" fn call(ptr: u32, len: u32) -> i64 {
    abi::dispatch_call(ptr, len, dispatch)
}

#[cfg_attr(target_arch = "wasm32", no_mangle)]
pub extern "C" fn handle_record(ptr: u32, len: u32) -> i64 {
    abi::dispatch_input(ptr, len, declaration)
}

/// A declaration is the account's `self` record, so one under any other key
/// declares nothing and isn't indexed.
fn declaration(event: &RecordScriptEvent) -> Result<RecordDecision, PluginError> {
    Ok(match event.action {
        RecordAction::Create | RecordAction::Update
            if event.collection == nsid::DECLARATION && event.rkey != nsid::SELF_KEY =>
        {
            RecordDecision::Skip
        }
        _ => RecordDecision::Proceed,
    })
}

fn surface() -> ApiSurface {
    ApiSurface::new("happyview.groups")
        .describe("Atmosphere Groups: a user's groups, a group's card, its members' roles and permissions, and joining and leaving")
        .named_type(
            "Identity",
            "A group's DID, handle and host",
            json!({"type": "object", "properties": [
                {"name": "did", "type": "string"},
                {"name": "handle", "type": "string?"},
                {"name": "host", "type": "string?"}
            ]}),
        )
        .named_type(
            "Group",
            "A group's card, from about and config in its meta space",
            json!({"type": "object", "properties": [
                {"name": "did", "type": "string"},
                {"name": "display_name", "type": "string?"},
                {"name": "description", "type": "string?"},
                {"name": "avatar", "type": "object?"},
                {"name": "website", "type": "string?"},
                {"name": "join_policy", "type": "string?"}
            ]}),
        )
        .export(
            ApiExport::function("resolve")
                .describe("A group's DID, handle and host")
                .param("group", "string", "The group's DID or handle")
                .returns(json!("Identity")),
        )
        .export(
            ApiExport::function("group")
                .describe("A group's card, or nil when its meta space has none")
                .param("group", "string", "The group's DID or handle")
                .returns(json!("Group?")),
        )
        .named_type(
            "Avatar",
            "A group's avatar image, read from its meta space",
            json!({"type": "object", "properties": [
                {"name": "cid", "type": "string"},
                {"name": "mime_type", "type": "string"},
                {"name": "size", "type": "number"},
                {"name": "bytes", "type": "string"}
            ]}),
        )
        .export(
            ApiExport::function("avatar")
                .describe("A group's avatar image, or nil when it has none")
                .param("group", "string", "The group's DID or handle")
                .returns(json!("Avatar?")),
        )
        .export(
            ApiExport::function("list_groups")
                .describe("The groups the caller is a member of")
                .param("did", "string?", "The caller's DID; defaults to the caller")
                .returns(json!("Group[]")),
        )
        .export(
            ApiExport::function("is_member")
                .describe("Whether someone has a membership in the group")
                .param("group", "string", "The group's DID or handle")
                .param("did", "string", "The person's DID")
                .returns(json!("boolean")),
        )
        .export(
            ApiExport::function("roles")
                .describe("The role keys someone's membership gives them")
                .param("group", "string", "The group's DID or handle")
                .param("did", "string", "The person's DID")
                .returns(json!("string[]")),
        )
        .export(
            ApiExport::function("can")
                .describe("Whether someone's roles grant a group-wide permission")
                .param("group", "string", "The group's DID or handle")
                .param("did", "string", "The person's DID")
                .param("permission", "string", "A permission, as role records write it")
                .returns(json!("boolean")),
        )
        .named_type(
            "JoinOptions",
            "An invite to redeem, and a message for the group",
            json!({"type": "object", "properties": [
                {"name": "invite", "type": "string?"},
                {"name": "message", "type": "string?"}
            ]}),
        )
        .named_type(
            "Joined",
            "The host's answer to a join: admitted with the membership, or pending with the request",
            json!({"type": "object", "properties": [
                {"name": "status", "type": "string"},
                {"name": "membership", "type": "object?"},
                {"name": "request", "type": "object?"}
            ]}),
        )
        .export(
            ApiExport::function("join")
                .describe("Ask to join a group as the caller, or redeem an invite")
                .param("group", "string", "The group's DID or handle")
                .param("options", "JoinOptions?", "An invite in the caller's inbox, and a message")
                .returns(json!("Joined")),
        )
        .export(
            ApiExport::function("leave")
                .describe("Leave a group as the caller")
                .param("group", "string", "The group's DID or handle"),
        )
        .named_type(
            "Invite",
            "An invite a group wrote into the caller's inbox",
            json!({"type": "object", "properties": [
                {"name": "uri", "type": "string"},
                {"name": "group", "type": "string"},
                {"name": "created_at", "type": "string"},
                {"name": "expires_at", "type": "string?"},
                {"name": "message", "type": "string?"}
            ]}),
        )
        .export(
            ApiExport::function("invites")
                .describe("The invites in the caller's inbox")
                .returns(json!("Invite[]")),
        )
        .export(
            ApiExport::function("confirm")
                .describe("Write the caller's confirmation of their membership in a group")
                .param("group", "string", "The group's DID or handle")
                .param("created_at", "string", "When the caller confirmed, as an ISO 8601 datetime")
                .returns(json!("object")),
        )
}

fn dispatch(function: &str, args: &[Value], ctx: &CallContext) -> Result<Value, PluginError> {
    run(&Groups::new(&Host), function, args, ctx)
}

fn run<N: Network>(
    groups: &Groups<'_, N>,
    function: &str,
    args: &[Value],
    ctx: &CallContext,
) -> Result<Value, PluginError> {
    match function {
        "resolve" => groups.resolve(&str_arg(args, 0, "group")?),
        "group" => {
            let group = groups.group_did(&str_arg(args, 0, "group")?)?;
            Ok(groups.card(&group)?.unwrap_or(Value::Null))
        }
        "avatar" => {
            let group = groups.group_did(&str_arg(args, 0, "group")?)?;
            Ok(groups.avatar(&group)?.unwrap_or(Value::Null))
        }
        "list_groups" => {
            let member = caller_or("list_groups", args.first(), ctx)?;
            Ok(Value::Array(groups.list_groups(&member)?))
        }
        "is_member" => {
            let (group, member) = group_and_member(groups, args)?;
            Ok(json!(groups.standing(&group, &member)?.is_member()))
        }
        "roles" => {
            let (group, member) = group_and_member(groups, args)?;
            let roles = match groups.standing(&group, &member)? {
                Standing::Member { roles } => roles,
                Standing::Group | Standing::Outsider => Vec::new(),
            };
            Ok(json!(roles))
        }
        "can" => {
            let (group, member) = group_and_member(groups, args)?;
            let permission = str_arg(args, 2, "permission")?;
            Ok(json!(groups.can(&group, &member, &permission)?))
        }
        "join" => {
            let group = groups.group_did(&str_arg(args, 0, "group")?)?;
            // A Lua script's empty table arrives as an empty array.
            let options = args
                .get(1)
                .filter(|v| !v.is_null() && !v.as_array().is_some_and(Vec::is_empty));
            if options.is_some_and(|o| !o.is_object()) {
                return Err(PluginError::bad_input("options must be a table"));
            }
            let option = |name: &str| -> Result<Option<String>, PluginError> {
                match options.map(|o| &o[name]) {
                    None | Some(Value::Null) => Ok(None),
                    Some(Value::String(s)) => Ok(Some(s.clone())),
                    Some(_) => Err(PluginError::bad_input(format!("{name} must be a string"))),
                }
            };
            groups.join(
                &group,
                option("invite")?.as_deref(),
                option("message")?.as_deref(),
            )
        }
        "invites" => {
            let member = caller_or("invites", None, ctx)?;
            Ok(Value::Array(groups.invites(&member)?))
        }
        "confirm" => {
            let group = groups.group_did(&str_arg(args, 0, "group")?)?;
            groups.confirm(&group, &str_arg(args, 1, "created_at")?)
        }
        "leave" => {
            let group = groups.group_did(&str_arg(args, 0, "group")?)?;
            groups.leave(&group)?;
            Ok(Value::Null)
        }
        other => Err(PluginError::unknown_function(other)),
    }
}

/// `list_groups` and `invites` read the caller's own PDS, so they answer
/// only for the caller.
fn caller_or(function: &str, given: Option<&Value>, ctx: &CallContext) -> Result<Did, PluginError> {
    let caller = ctx.caller_did.as_deref().ok_or_else(|| {
        PluginError::new("NO_SESSION", format!("{function} needs a signed-in caller"))
    })?;
    match given.and_then(Value::as_str) {
        Some(did) if did != caller => Err(PluginError::bad_input(format!(
            "{function} answers for the caller alone, and {did} is not the caller"
        ))),
        _ => Did::parse(caller),
    }
}

fn group_and_member<N: Network>(
    groups: &Groups<'_, N>,
    args: &[Value],
) -> Result<(Did, Did), PluginError> {
    let group = groups.group_did(&str_arg(args, 0, "group")?)?;
    let member = Did::parse(&str_arg(args, 1, "did")?)?;
    Ok((group, member))
}

fn str_arg(args: &[Value], index: usize, name: &str) -> Result<String, PluginError> {
    args.get(index)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .ok_or_else(|| PluginError::bad_input(format!("{name} must be a string")))
}

struct Host;

impl Network for Host {
    fn resolve_identity(&self, identifier: &str) -> Result<(String, Option<String>), PluginError> {
        let resolved = host::atproto_resolve_identity(identifier)?;
        Ok((resolved.did, resolved.handle))
    }

    fn resolve_host(&self, did: &str) -> Result<Option<String>, PluginError> {
        host::atproto_resolve_service(did)
    }

    fn caller_spaces(
        &self,
        space_type: &str,
        cursor: Option<String>,
    ) -> Result<Value, PluginError> {
        host::caller_spaces_list(&CallerSpacesList {
            space_type: Some(space_type.to_string()),
            space_did: None,
            limit: Some(SPACES_PAGE),
            cursor,
        })
    }

    fn space_record(
        &self,
        space: &str,
        repo: &str,
        collection: &str,
        rkey: &str,
    ) -> Result<Option<Value>, PluginError> {
        host::caller_space_get_record(&CallerSpaceGetRecord {
            space: space.to_string(),
            repo: repo.to_string(),
            collection: collection.to_string(),
            rkey: rkey.to_string(),
        })
    }

    fn space_blob(
        &self,
        space: &str,
        repo: &str,
        cid: &str,
    ) -> Result<Option<BlobData>, PluginError> {
        host::caller_space_get_blob(&CallerSpaceGetBlob {
            space: space.to_string(),
            repo: repo.to_string(),
            cid: cid.to_string(),
        })
    }

    fn space_writers(&self, space: &str, cursor: Option<String>) -> Result<Value, PluginError> {
        host::caller_space_list_writers(&CallerSpaceListWriters {
            space: space.to_string(),
            limit: Some(SPACES_PAGE),
            cursor,
        })
    }

    fn space_records(
        &self,
        space: &str,
        repo: &str,
        collection: &str,
        cursor: Option<String>,
    ) -> Result<Value, PluginError> {
        host::caller_space_list_records(&CallerSpaceListRecords {
            space: space.to_string(),
            repo: repo.to_string(),
            collection: collection.to_string(),
            limit: Some(SPACES_PAGE),
            cursor,
        })
    }

    fn put_space_record(
        &self,
        space: &str,
        collection: &str,
        rkey: &str,
        record: Value,
    ) -> Result<Value, PluginError> {
        host::caller_space_put_record(&CallerSpacePutRecord {
            space: space.to_string(),
            collection: collection.to_string(),
            rkey: rkey.to_string(),
            record,
            validate: None,
        })
    }

    fn did_document(&self, did: &str) -> Result<Option<Value>, PluginError> {
        host::atproto_resolve_did_doc(did)
    }

    fn caller_procedure(
        &self,
        method: &str,
        input: Value,
        proxy: &str,
    ) -> Result<Value, PluginError> {
        host::caller_pds_procedure(&CallerPdsProcedure {
            method: method.to_string(),
            input,
            proxy: proxy.to_string(),
        })
    }
}

#[cfg(test)]
mod tests;
