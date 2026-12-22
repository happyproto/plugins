//! `happyview.spaces`: read and write permissioned spaces — records,
//! membership and invites. A thin translator over SDK host wrappers; this
//! crate enforces no access itself. A space this instance doesn't host has
//! its records read from its host and written through the caller's PDS.

#![cfg_attr(target_arch = "wasm32", no_std)]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use happyview_plugin_sdk::host;
use happyview_plugin_sdk::{
    json, library_plugin, ApiExport, ApiMethod, ApiSurface, CallContext, CallerSpaceCreateRecord,
    CallerSpaceDeleteRecord, CallerSpaceListRecords, CallerSpaceListWriters, CallerSpacePutRecord,
    Map, ObjectCall, PluginError, PluginInfo, RecordRef, SpaceDelete, SpaceInfo, SpaceInviteCreate,
    SpaceInviteInfo, SpaceMemberAdd, SpaceMemberInfo, SpaceMemberRemove, SpaceRecordDelete,
    SpaceRecordInfo, SpaceRecordPut, SpaceRecordWrite, SpaceRecordsPage, SpaceUpdate,
    SpacesAcceptInvite, SpacesAccess, SpacesCreate, SpacesInfo, SpacesMembers, SpacesQuery, Value,
};

library_plugin! {
    info: PluginInfo::new("happyview-spaces", "Spaces", "0.1.0"),
    surface: surface,
    call: dispatch,
}

fn surface() -> ApiSurface {
    ApiSurface::new("happyview.spaces")
        .describe("Read and write permissioned spaces: records, membership and invites")
        .named_type("Space", "A space's fields", space_shape())
        .named_type("SpaceRecord", "A record in a space", record_shape())
        .named_type("RecordsPage", "One page of a space's records", records_page_shape())
        .named_type(
            "Member",
            "A member and what they may do; access is the nearest word for the read/write pair",
            json!({"type": "object", "properties": [
                {"name": "did", "type": "string"},
                {"name": "access", "type": "string"},
                {"name": "read", "type": "boolean"},
                {"name": "write", "type": "boolean"}
            ]}),
        )
        .named_type(
            "Invite",
            "An invite; token is returned only here, when it is created",
            json!({"type": "object", "properties": [
                {"name": "invite_id", "type": "string"},
                {"name": "token", "type": "string"},
                {"name": "access", "type": "string"},
                {"name": "read", "type": "boolean"},
                {"name": "write", "type": "boolean"},
                {"name": "max_uses", "type": "integer?"},
                {"name": "expires_at", "type": "string?"}
            ]}),
        )
        .named_type(
            "RecordRef",
            "Where a written record is",
            json!({"type": "object", "properties": [
                {"name": "uri", "type": "string"},
                {"name": "cid", "type": "string"}
            ]}),
        )
        .export(
            ApiExport::function("create")
                .describe("Create a space")
                .param_json(json!({"name": "opts", "type": "object", "description": "spaceType, skey and optional fields", "properties": [
                    {"name": "spaceType", "type": "string"},
                    {"name": "skey", "type": "string"},
                    {"name": "display_name", "type": "string?"},
                    {"name": "description", "type": "string?"},
                    {"name": "read_policy", "type": "object?"},
                    {"name": "write_policy", "type": "object?"},
                    {"name": "app_access", "type": "object?"},
                    {"name": "config", "type": "object?"}
                ]}))
                .returns(json!("Space")),
        )
        .export(
            ApiExport::function("accept_invite")
                .describe("Redeem an invite token, joining the space it names")
                .param_json(json!({"name": "opts", "type": "object", "properties": [
                    {"name": "token", "type": "string"}
                ]}))
                .returns(json!("Space")),
        )
        .export(
            ApiExport::function("info")
                .describe("A space's fields by URI, or nil when this instance doesn't host it")
                .param("uri", "string", "Space AT URI")
                .returns(json!("Space?")),
        )
        .export(
            ApiExport::function("query")
                .describe("Page through a space's records")
                .param_json(json!({"name": "opts", "type": "object", "properties": [
                    {"name": "uri", "type": "string"},
                    {"name": "collection", "type": "string?", "description": "Required for a space hosted elsewhere"},
                    {"name": "limit", "type": "integer?"},
                    {"name": "cursor", "type": "string?"}
                ]}))
                .returns(json!("RecordsPage")),
        )
        .export(
            ApiExport::constructor("get")
                .describe("Act on one space, by URI")
                .param("uri", "string", "Space AT URI")
                .method(
                    ApiMethod::immediate("write_record")
                        .describe("Write a new record into the space as the caller")
                        .param_json(json!({"name": "opts", "type": "object", "properties": [
                            {"name": "collection", "type": "string"},
                            {"name": "record", "type": "object"}
                        ]}))
                        .returns(json!("RecordRef")),
                )
                .method(
                    ApiMethod::immediate("put_record")
                        .describe("Create or replace a record at a key")
                        .param_json(json!({"name": "opts", "type": "object", "properties": [
                            {"name": "collection", "type": "string"},
                            {"name": "rkey", "type": "string"},
                            {"name": "record", "type": "object"},
                            {"name": "swap_cid", "type": "string?", "description": "Refuse unless this is the record's current CID; only in a space hosted here"}
                        ]}))
                        .returns(json!("RecordRef")),
                )
                .method(
                    ApiMethod::immediate("delete_record")
                        .describe("Delete a record")
                        .param_json(json!({"name": "opts", "type": "object", "properties": [
                            {"name": "collection", "type": "string"},
                            {"name": "rkey", "type": "string"},
                            {"name": "swap_cid", "type": "string?", "description": "Refuse unless this is the record's current CID; only in a space hosted here"}
                        ]}))
                        .returns(json!("true")),
                )
                .method(member_method("add_member", "Add a member"))
                .method(member_method("set_member", "Add a member or change what they may do"))
                .method(member_method("put_member", "Another name for set_member"))
                .method(
                    ApiMethod::immediate("remove_member")
                        .describe("Remove a member")
                        .param_json(json!({"name": "opts", "type": "object", "properties": [
                            {"name": "did", "type": "string"}
                        ]}))
                        .returns(json!("true")),
                )
                .method(
                    ApiMethod::immediate("update")
                        .describe("Change the space's fields; display_name and description are cleared by false or null")
                        .param_json(json!({"name": "opts", "type": "object?", "properties": [
                            {"name": "display_name", "type": "string | false | null"},
                            {"name": "description", "type": "string | false | null"},
                            {"name": "read_policy", "type": "object?"},
                            {"name": "write_policy", "type": "object?"},
                            {"name": "app_access", "type": "object?"},
                            {"name": "config", "type": "object?"}
                        ]}))
                        .returns(json!("Space")),
                )
                .method(
                    ApiMethod::immediate("delete")
                        .describe("Delete the space")
                        .returns(json!("true")),
                )
                .method(
                    ApiMethod::immediate("create_invite")
                        .describe("Mint an invite; access is given as the access word or as read and write")
                        .param_json(json!({"name": "opts", "type": "object?", "properties": [
                            {"name": "access", "type": "string?"},
                            {"name": "read", "type": "boolean?"},
                            {"name": "write", "type": "boolean?"},
                            {"name": "max_uses", "type": "integer?"},
                            {"name": "expires_at", "type": "string?", "description": "RFC 3339"}
                        ]}))
                        .returns(json!("Invite")),
                )
                .method(
                    ApiMethod::immediate("members")
                        .describe("Every member")
                        .returns(json!("Member[]")),
                )
                .method(
                    ApiMethod::immediate("is_member")
                        .describe("Whether a DID is a member")
                        .param("did", "string", "")
                        .returns(json!("boolean")),
                )
                .method(
                    ApiMethod::immediate("access")
                        .describe("A DID's access word, or null when they are not a member")
                        .param("did", "string", "")
                        .returns(json!("string?")),
                )
                .method(
                    ApiMethod::immediate("records")
                        .describe("Page through the space's records")
                        .param_json(json!({"name": "opts", "type": "object?", "properties": [
                            {"name": "collection", "type": "string?", "description": "Required for a space hosted elsewhere"},
                            {"name": "limit", "type": "integer?"},
                            {"name": "cursor", "type": "string?"}
                        ]}))
                        .returns(json!("RecordsPage")),
                ),
        )
}

/// add_member, set_member and put_member take the same table.
fn member_method(name: &str, description: &str) -> ApiMethod {
    ApiMethod::immediate(name)
        .describe(description)
        .param_json(json!({"name": "opts", "type": "object", "description": "access is given as the access word or as read and write", "properties": [
            {"name": "did", "type": "string"},
            {"name": "access", "type": "string?"},
            {"name": "read", "type": "boolean?"},
            {"name": "write", "type": "boolean?"},
            {"name": "is_delegation", "type": "boolean?"}
        ]}))
        .returns(json!("Member"))
}

fn space_shape() -> Value {
    json!({"type": "object", "properties": [
        {"name": "uri", "type": "string"},
        {"name": "id", "type": "string"},
        {"name": "did", "type": "string"},
        {"name": "authority_did", "type": "string"},
        {"name": "creator_did", "type": "string"},
        {"name": "spaceType", "type": "string"},
        {"name": "skey", "type": "string"},
        {"name": "display_name", "type": "string?"},
        {"name": "description", "type": "string?"},
        {"name": "read_policy", "type": "object"},
        {"name": "write_policy", "type": "object"},
        {"name": "app_access", "type": "object"},
        {"name": "config", "type": "object"},
        {"name": "revision", "type": "string?"},
        {"name": "created_at", "type": "string"},
        {"name": "updated_at", "type": "string"}
    ]})
}

fn record_shape() -> Value {
    json!({"type": "object", "properties": [
        {"name": "uri", "type": "string"},
        {"name": "collection", "type": "string"},
        {"name": "rkey", "type": "string"},
        {"name": "record", "type": "object"},
        {"name": "cid", "type": "string"},
        {"name": "author_did", "type": "string"}
    ]})
}

fn records_page_shape() -> Value {
    json!({"type": "object", "properties": [
        {"name": "records", "type": "SpaceRecord[]"},
        {"name": "cursor", "type": "string?"}
    ]})
}

fn dispatch(function: &str, args: &[Value], _ctx: &CallContext) -> Result<Value, PluginError> {
    match function {
        "create" => create(args),
        "accept_invite" => accept_invite(args),
        "info" => info(args),
        "query" => query(args),
        "get" => get(&ObjectCall::from_args(args)?),
        other => Err(PluginError::unknown_function(other)),
    }
}

fn create(args: &[Value]) -> Result<Value, PluginError> {
    let table = table_arg(args, 0)?;
    let type_nsid = required_str_field(table, "spaceType")?;
    let skey = required_str_field(table, "skey")?;
    let display_name = optional_str_field(table, "display_name");
    let description = optional_str_field(table, "description");
    let read_policy = optional_value_field(table, "read_policy");
    let write_policy = optional_value_field(table, "write_policy");
    let app_access = optional_value_field(table, "app_access");
    let config = optional_value_field(table, "config");

    let result = host::spaces_create(&SpacesCreate {
        type_nsid,
        skey,
        display_name,
        description,
        read_policy,
        write_policy,
        app_access,
        config,
    })?;
    Ok(space_value(result))
}

fn accept_invite(args: &[Value]) -> Result<Value, PluginError> {
    let table = table_arg(args, 0)?;
    let token = required_str_field(table, "token")?;
    let result = host::spaces_accept_invite(&SpacesAcceptInvite { token })?;
    Ok(space_value(result))
}

fn info(args: &[Value]) -> Result<Value, PluginError> {
    let uri = str_arg(args, 0, "uri")?;
    let result = host::spaces_info(&SpacesInfo { uri })?;
    Ok(result.map(space_value).unwrap_or(Value::Null))
}

fn query(args: &[Value]) -> Result<Value, PluginError> {
    let table = table_arg(args, 0)?;
    let uri = required_str_field(table, "uri")?;
    let collection = optional_str_field(table, "collection");
    let limit = optional_i64_field(table, "limit");
    let cursor = optional_str_field(table, "cursor");
    records_page(uri, collection, limit, cursor)
}

/// `get(uri)` returns no object of its own — every method re-resolves the
/// space, so there is nothing here to cache between calls. Only the record
/// methods reach a space hosted elsewhere. `get` itself
/// never fails; an unusable or missing URI only ever surfaces as
/// `NOT_FOUND` on the first method call against it.
fn get(call: &ObjectCall) -> Result<Value, PluginError> {
    if !call.steps.is_empty() {
        return Err(PluginError::bad_input(
            "get() takes no lazy steps; call a method directly",
        ));
    }
    let uri = call
        .args
        .first()
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| PluginError::bad_input("uri is required"))?;

    let method_args = call.call.args.as_slice();
    match call.call.name.as_str() {
        "write_record" => write_record(&uri, method_args),
        "put_record" => put_record(&uri, method_args),
        "delete_record" => delete_record(&uri, method_args),
        "add_member" => add_member(&uri, method_args),
        // `put_member` is what the upsert is called on the HTTP surface and
        // in scripts written against it, and the codemod renames no handle
        // method but `query`.
        "set_member" | "put_member" => set_member(&uri, method_args),
        "remove_member" => remove_member(&uri, method_args),
        "update" => update(&uri, method_args),
        "delete" => delete_space(&uri),
        "create_invite" => create_invite(&uri, method_args),
        "members" => members(&uri),
        "is_member" => is_member(&uri, method_args),
        "access" => access(&uri, method_args),
        "records" => records(&uri, method_args),
        other => Err(PluginError::unknown_function(other)),
    }
}

fn write_record(uri: &str, args: &[Value]) -> Result<Value, PluginError> {
    let table = table_arg(args, 0)?;
    let collection = required_str_field(table, "collection")?;
    let record = required_object_field(table, "record")?;

    if !hosted_here(uri)? {
        let answer = host::caller_space_create_record(&CallerSpaceCreateRecord {
            space: uri.to_string(),
            collection,
            rkey: None,
            record,
            validate: None,
        })?;
        return Ok(foreign_record_ref(&answer));
    }
    let result = host::spaces_write_record(&SpaceRecordWrite {
        uri: uri.to_string(),
        collection,
        record,
    })?;
    Ok(record_ref_value(result))
}

fn put_record(uri: &str, args: &[Value]) -> Result<Value, PluginError> {
    let table = table_arg(args, 0)?;
    let collection = required_str_field(table, "collection")?;
    let rkey = required_str_field(table, "rkey")?;
    let record = required_object_field(table, "record")?;
    let swap_cid = optional_str_field(table, "swap_cid");

    if !hosted_here(uri)? {
        refuse_swap_elsewhere(&swap_cid)?;
        let answer = host::caller_space_put_record(&CallerSpacePutRecord {
            space: uri.to_string(),
            collection,
            rkey,
            record,
            validate: None,
        })?;
        return Ok(foreign_record_ref(&answer));
    }
    let result = host::spaces_put_record(&SpaceRecordPut {
        uri: uri.to_string(),
        collection,
        rkey,
        record,
        swap_cid,
    })?;
    Ok(record_ref_value(result))
}

fn delete_record(uri: &str, args: &[Value]) -> Result<Value, PluginError> {
    let table = table_arg(args, 0)?;
    let collection = required_str_field(table, "collection")?;
    let rkey = required_str_field(table, "rkey")?;
    let swap_cid = optional_str_field(table, "swap_cid");

    if !hosted_here(uri)? {
        refuse_swap_elsewhere(&swap_cid)?;
        host::caller_space_delete_record(&CallerSpaceDeleteRecord {
            space: uri.to_string(),
            collection,
            rkey,
        })?;
        return Ok(Value::Bool(true));
    }
    host::spaces_delete_record(&SpaceRecordDelete {
        uri: uri.to_string(),
        collection,
        rkey,
        swap_cid,
    })?;
    Ok(Value::Bool(true))
}

fn add_member(uri: &str, args: &[Value]) -> Result<Value, PluginError> {
    let spec = member_add_spec(uri, args)?;
    let result = host::spaces_add_member(&spec)?;
    Ok(member_value(result))
}

fn set_member(uri: &str, args: &[Value]) -> Result<Value, PluginError> {
    let spec = member_add_spec(uri, args)?;
    let result = host::spaces_set_member(&spec)?;
    Ok(member_value(result))
}

/// Access is named either as `read`/`write` or as the `access` word; the
/// host refuses half a pair and refuses a pair beside a word, so neither
/// rule is restated here.
fn member_add_spec(uri: &str, args: &[Value]) -> Result<SpaceMemberAdd, PluginError> {
    let table = table_arg(args, 0)?;
    let did = required_str_field(table, "did")?;
    let access = optional_str_field(table, "access");
    let read = optional_bool_field(table, "read");
    let write = optional_bool_field(table, "write");
    let is_delegation = optional_bool_field(table, "is_delegation");
    Ok(SpaceMemberAdd {
        uri: uri.to_string(),
        did,
        access,
        read,
        write,
        is_delegation,
    })
}

fn remove_member(uri: &str, args: &[Value]) -> Result<Value, PluginError> {
    let table = table_arg(args, 0)?;
    let did = required_str_field(table, "did")?;
    host::spaces_remove_member(&SpaceMemberRemove {
        uri: uri.to_string(),
        did,
    })?;
    Ok(Value::Bool(true))
}

fn update(uri: &str, args: &[Value]) -> Result<Value, PluginError> {
    let spec = update_spec(uri, args)?;
    let result = host::spaces_update(&spec)?;
    Ok(space_value(result))
}

/// Builds `SpaceUpdate` by deserialising the method's table straight into it
/// after inserting `uri`, so `display_name`/`description`'s three-way patch
/// rule (absent = unchanged, `false`/`null` = clear, string = set) applies
/// exactly as the wire type defines it, with no restating of that rule here.
/// `uri` is inserted last and always wins: a table can't carry its own `uri`
/// to redirect the update at a different space than the handle names.
fn update_spec(uri: &str, args: &[Value]) -> Result<SpaceUpdate, PluginError> {
    let mut map = object_or_empty(args, 0)?;
    map.insert("uri".to_string(), Value::String(uri.to_string()));
    Ok(serde_json::from_value(Value::Object(map))?)
}

fn delete_space(uri: &str) -> Result<Value, PluginError> {
    host::spaces_delete(&SpaceDelete {
        uri: uri.to_string(),
    })?;
    Ok(Value::Bool(true))
}

/// Access follows `member_add_spec`'s rule.
fn create_invite(uri: &str, args: &[Value]) -> Result<Value, PluginError> {
    let spec = invite_create_spec(uri, args)?;
    let result = host::spaces_create_invite(&spec)?;
    Ok(invite_value(result))
}

fn invite_create_spec(uri: &str, args: &[Value]) -> Result<SpaceInviteCreate, PluginError> {
    let map = object_or_empty(args, 0)?;
    let table = Value::Object(map);
    Ok(SpaceInviteCreate {
        uri: uri.to_string(),
        access: optional_str_field(&table, "access"),
        read: optional_bool_field(&table, "read"),
        write: optional_bool_field(&table, "write"),
        max_uses: optional_i64_field(&table, "max_uses"),
        expires_at: optional_str_field(&table, "expires_at"),
    })
}

fn members(uri: &str) -> Result<Value, PluginError> {
    let result = host::spaces_members(&SpacesMembers {
        uri: uri.to_string(),
    })?;
    Ok(Value::Array(result.into_iter().map(member_value).collect()))
}

/// Derived from `access`, the same host lookup `access()` uses: a DID is a
/// member exactly when it has an access level at all.
fn is_member(uri: &str, args: &[Value]) -> Result<Value, PluginError> {
    let did = str_arg(args, 0, "did")?;
    let result = host::spaces_access(&SpacesAccess {
        uri: uri.to_string(),
        did,
    })?;
    Ok(Value::Bool(result.is_some()))
}

fn access(uri: &str, args: &[Value]) -> Result<Value, PluginError> {
    let did = str_arg(args, 0, "did")?;
    let result = host::spaces_access(&SpacesAccess {
        uri: uri.to_string(),
        did,
    })?;
    Ok(result.map(Value::String).unwrap_or(Value::Null))
}

fn records(uri: &str, args: &[Value]) -> Result<Value, PluginError> {
    let map = object_or_empty(args, 0)?;
    let table = Value::Object(map);
    let collection = optional_str_field(&table, "collection");
    let limit = optional_i64_field(&table, "limit");
    let cursor = optional_str_field(&table, "cursor");
    records_page(uri.to_string(), collection, limit, cursor)
}

fn hosted_here(uri: &str) -> Result<bool, PluginError> {
    hosted(host::spaces_info(&SpacesInfo {
        uri: uri.to_string(),
    }))
}

/// An instance with spaces off hosts none, but can still reach spaces
/// hosted elsewhere.
fn hosted(found: Result<Option<SpaceInfo>, PluginError>) -> Result<bool, PluginError> {
    match found {
        Ok(space) => Ok(space.is_some()),
        Err(e) if e.code == "SPACES_DISABLED" => Ok(false),
        Err(e) => Err(e),
    }
}

fn refuse_swap_elsewhere(swap_cid: &Option<String>) -> Result<(), PluginError> {
    match swap_cid {
        Some(_) => Err(PluginError::bad_input(
            "swap_cid is only supported in a space hosted here",
        )),
        None => Ok(()),
    }
}

fn records_page(
    uri: String,
    collection: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
) -> Result<Value, PluginError> {
    if hosted_here(&uri)? {
        let result = host::spaces_query(&SpacesQuery {
            uri,
            collection,
            limit,
            cursor,
        })?;
        return Ok(records_page_value(result));
    }
    let collection = collection.ok_or_else(|| {
        PluginError::bad_input("collection is required for a space hosted elsewhere")
    })?;
    let limit = foreign_limit(limit)?;
    let writers = foreign_writers(&uri)?;
    fill_page(
        &writers,
        &collection,
        limit,
        cursor.as_deref(),
        |repo, want, inner| {
            host::caller_space_list_records(&CallerSpaceListRecords {
                space: uri.clone(),
                repo: repo.to_string(),
                collection: collection.clone(),
                limit: Some(want),
                cursor: inner,
            })
        },
    )
}

const DEFAULT_FOREIGN_LIMIT: u32 = 50;
const MAX_FOREIGN_LIMIT: u32 = 100;
const WRITERS_PAGE: u32 = 1000;
const MAX_WRITER_PAGES: usize = 1000;

fn foreign_limit(limit: Option<i64>) -> Result<u32, PluginError> {
    match limit {
        None => Ok(DEFAULT_FOREIGN_LIMIT),
        Some(n) if n < 1 => Err(PluginError::bad_input(format!(
            "limit must be at least 1, got {n}"
        ))),
        Some(n) => Ok(n.min(i64::from(MAX_FOREIGN_LIMIT)) as u32),
    }
}

/// The space's current writers, in DID order so a cursor stays valid while
/// writers come and go. The authority is always one: it may write to any of
/// its spaces, and its own writes never reach its writer set.
fn foreign_writers(uri: &str) -> Result<Vec<String>, PluginError> {
    let mut live = BTreeMap::new();
    page_writers(&mut live, space_authority(uri), |cursor| {
        host::caller_space_list_writers(&CallerSpaceListWriters {
            space: uri.to_string(),
            limit: Some(WRITERS_PAGE),
            cursor,
        })
    })?;
    Ok(live
        .into_iter()
        .filter(|(_, alive)| *alive)
        .map(|(repo, _)| repo)
        .collect())
}

/// Pages through the writer set while the host hands back a new cursor with
/// a non-empty page, whatever size it caps a page at.
fn page_writers(
    live: &mut BTreeMap<String, bool>,
    authority: Option<&str>,
    mut list: impl FnMut(Option<String>) -> Result<Value, PluginError>,
) -> Result<(), PluginError> {
    if let Some(authority) = authority {
        live.insert(authority.to_string(), true);
    }
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_WRITER_PAGES {
        let page = list(cursor.clone())?;
        let entries = page["repos"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        note_writers(live, entries, authority);
        match page["cursor"].as_str() {
            Some(next) if !entries.is_empty() && cursor.as_deref() != Some(next) => {
                cursor = Some(next.to_string())
            }
            _ => return Ok(()),
        }
    }
    Err(PluginError::new(
        "PDS_ERROR",
        format!("the space's host listed more than {MAX_WRITER_PAGES} pages of writers"),
    ))
}

/// Reads both the current `#repoWrite`/`#repoRemoved` entries and the older
/// untyped `listRepos` ones, where a removed repo has no revision. A later
/// entry for a repo wins, and the authority is never removed.
fn note_writers(live: &mut BTreeMap<String, bool>, entries: &[Value], authority: Option<&str>) {
    for entry in entries {
        let Some(repo) = entry["repo"].as_str().or_else(|| entry["did"].as_str()) else {
            continue;
        };
        let removed = Some(repo) != authority
            && match entry["$type"].as_str() {
                Some(t) => t.ends_with("#repoRemoved"),
                None => entry["repoRev"].is_null() && entry["rev"].is_null(),
            };
        live.insert(repo.to_string(), !removed);
    }
}

fn space_authority(uri: &str) -> Option<&str> {
    let rest = ["at:space/", "ats://", "at://"]
        .iter()
        .find_map(|prefix| uri.strip_prefix(prefix))?;
    rest.split('/').next().filter(|did| did.starts_with("did:"))
}

/// Fills one page from the writers' repos in turn. The cursor names the repo
/// to resume at and, when part of it was read, that repo's own cursor. A
/// writer whose host has no repo for it holds nothing in the space.
fn fill_page(
    writers: &[String],
    collection: &str,
    limit: u32,
    cursor: Option<&str>,
    mut list: impl FnMut(&str, u32, Option<String>) -> Result<Value, PluginError>,
) -> Result<Value, PluginError> {
    let (from, mut resume) = match cursor {
        Some(c) => match c.split_once(' ') {
            Some((repo, inner)) => (repo, Some(inner.to_string())),
            None => (c, None),
        },
        None => ("", None),
    };
    let start = writers.partition_point(|w| w.as_str() < from);
    let mut records = Vec::new();
    let mut cap = limit;
    for (i, repo) in writers.iter().enumerate().skip(start) {
        let mut inner = if repo == from { resume.take() } else { None };
        loop {
            let page = loop {
                let want = cap.min(limit - records.len() as u32);
                match list(repo, want, inner.clone()) {
                    Err(e) if want > 1 && too_large(&e) => cap = want / 2,
                    Err(e) if no_repo(&e) => break Value::Null,
                    answer => break answer?,
                }
            };
            inner = None;
            let entries = page["records"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            records.extend(
                entries
                    .iter()
                    .map(|e| foreign_record_value(repo, collection, e)),
            );
            let next = page["cursor"]
                .as_str()
                .filter(|_| !entries.is_empty())
                .map(ToString::to_string);
            if records.len() as u32 >= limit {
                let cursor = match next {
                    Some(c) => Some(format!("{repo} {c}")),
                    None => writers.get(i + 1).cloned(),
                };
                return Ok(json!({"records": records, "cursor": cursor}));
            }
            match next {
                Some(c) => inner = Some(c),
                None => break,
            }
        }
    }
    Ok(json!({"records": records, "cursor": Value::Null}))
}

/// Whether a host's answer was refused for its size, so fewer records at a
/// time might fit.
/// Whether a writer's host answered that it has no such repo, record or
/// space, as opposed to the writer's host not being found at all.
fn no_repo(e: &PluginError) -> bool {
    e.code == "NOT_FOUND"
        && !e.message.starts_with("can't resolve")
        && (["RepoNotFound", "RecordNotFound", "SpaceNotFound", ": 404 "]
            .iter()
            .any(|refusal| e.message.contains(refusal)))
}

fn too_large(e: &PluginError) -> bool {
    e.code == "PDS_ERROR" && e.message.contains("answered with more than")
}

fn foreign_record_value(repo: &str, collection: &str, entry: &Value) -> Value {
    let uri = entry["uri"].as_str().unwrap_or_default();
    json!({
        "uri": uri,
        "collection": collection,
        "rkey": uri.rsplit('/').next().unwrap_or_default(),
        "record": entry["value"],
        "cid": entry["cid"],
        "author_did": repo,
    })
}

fn foreign_record_ref(answer: &Value) -> Value {
    json!({"uri": answer["uri"], "cid": answer["cid"]})
}

fn space_value(space: SpaceInfo) -> Value {
    json!({
        "uri": space.uri,
        "id": space.id,
        "did": space.did,
        "authority_did": space.authority_did,
        "creator_did": space.creator_did,
        "spaceType": space.type_nsid,
        "skey": space.skey,
        "display_name": space.display_name,
        "description": space.description,
        "read_policy": space.read_policy,
        "write_policy": space.write_policy,
        "app_access": space.app_access,
        "config": space.config,
        "revision": space.revision,
        "created_at": space.created_at,
        "updated_at": space.updated_at,
    })
}

/// `read` and `write` are the member's actual pair; `access` is the nearest
/// word for it, which cannot distinguish a write-only member from a
/// read/write one.
fn member_value(member: SpaceMemberInfo) -> Value {
    json!({
        "did": member.did,
        "access": member.access,
        "read": member.read,
        "write": member.write,
    })
}

fn invite_value(invite: SpaceInviteInfo) -> Value {
    json!({
        "invite_id": invite.invite_id,
        "token": invite.token,
        "access": invite.access,
        "read": invite.read,
        "write": invite.write,
        "max_uses": invite.max_uses,
        "expires_at": invite.expires_at,
    })
}

fn space_record_value(record: SpaceRecordInfo) -> Value {
    json!({
        "uri": record.uri,
        "collection": record.collection,
        "rkey": record.rkey,
        "record": record.record,
        "cid": record.cid,
        "author_did": record.author_did,
    })
}

fn records_page_value(page: SpaceRecordsPage) -> Value {
    let records: Vec<Value> = page.records.into_iter().map(space_record_value).collect();
    json!({"records": records, "cursor": page.cursor})
}

fn record_ref_value(record_ref: RecordRef) -> Value {
    json!({"uri": record_ref.uri, "cid": record_ref.cid})
}

fn str_arg(args: &[Value], index: usize, name: &str) -> Result<String, PluginError> {
    args.get(index)
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| PluginError::bad_input(format!("{name} is required")))
}

/// A method's one table argument (`write_record`, `put_record`,
/// `add_member`, `query`, ...). Not optional — every one of these methods
/// needs at least the fields it requires from it.
fn table_arg(args: &[Value], index: usize) -> Result<&Value, PluginError> {
    match args.get(index) {
        Some(value @ Value::Object(_)) => Ok(value),
        _ => Err(PluginError::bad_input(
            "expected a table argument with the method's fields",
        )),
    }
}

/// An optional table argument (`update`, `create_invite`, `records`) whose
/// fields are all themselves optional, so calling the method with no
/// argument is a valid no-op-shaped request rather than a `BAD_INPUT`.
fn object_or_empty(args: &[Value], index: usize) -> Result<Map<String, Value>, PluginError> {
    match args.get(index) {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(map)) => Ok(map.clone()),
        _ => Err(PluginError::bad_input("opts must be an object")),
    }
}

fn required_str_field(table: &Value, key: &str) -> Result<String, PluginError> {
    table
        .get(key)
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| PluginError::bad_input(format!("{key} is required")))
}

fn optional_str_field(table: &Value, key: &str) -> Option<String> {
    table
        .get(key)
        .and_then(Value::as_str)
        .map(ToString::to_string)
}

fn optional_i64_field(table: &Value, key: &str) -> Option<i64> {
    table.get(key).and_then(Value::as_i64)
}

fn optional_bool_field(table: &Value, key: &str) -> Option<bool> {
    table.get(key).and_then(Value::as_bool)
}

fn required_object_field(table: &Value, key: &str) -> Result<Value, PluginError> {
    match table.get(key) {
        Some(value @ Value::Object(_)) => Ok(value.clone()),
        _ => Err(PluginError::bad_input(format!(
            "{key} is required and must be an object"
        ))),
    }
}

/// A field that is either absent or `null` reads the same as not having been
/// passed at all — the same rule every optional field in this crate follows,
/// `update`'s `Patch` fields excepted (see `update`'s doc comment).
fn optional_value_field(table: &Value, key: &str) -> Option<Value> {
    match table.get(key) {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.clone()),
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn str_arg_reads_the_indexed_string() {
        let args = [json!("at://did:plc:abc/space/x/y")];
        assert_eq!(
            str_arg(&args, 0, "uri").unwrap(),
            "at://did:plc:abc/space/x/y"
        );
    }

    #[test]
    fn str_arg_rejects_a_missing_value() {
        let args: [Value; 0] = [];
        let err = str_arg(&args, 0, "uri").unwrap_err();
        assert_eq!(err.code, "BAD_INPUT");
    }

    #[test]
    fn table_arg_rejects_a_missing_value() {
        let args: [Value; 0] = [];
        let err = table_arg(&args, 0).unwrap_err();
        assert_eq!(err.code, "BAD_INPUT");
    }

    #[test]
    fn table_arg_rejects_a_non_object() {
        let args = [json!("not a table")];
        let err = table_arg(&args, 0).unwrap_err();
        assert_eq!(err.code, "BAD_INPUT");
    }

    #[test]
    fn table_arg_passes_through_an_object() {
        let args = [json!({"collection": "app.test.thing"})];
        assert_eq!(
            table_arg(&args, 0).unwrap(),
            &json!({"collection": "app.test.thing"})
        );
    }

    #[test]
    fn object_or_empty_defaults_to_empty_when_absent() {
        let args: [Value; 0] = [];
        assert_eq!(object_or_empty(&args, 0).unwrap(), Map::new());
    }

    #[test]
    fn object_or_empty_defaults_to_empty_for_null() {
        let args = [Value::Null];
        assert_eq!(object_or_empty(&args, 0).unwrap(), Map::new());
    }

    #[test]
    fn object_or_empty_passes_through_an_object() {
        let args = [json!({"access": "read"})];
        let map = object_or_empty(&args, 0).unwrap();
        assert_eq!(map.get("access"), Some(&json!("read")));
    }

    #[test]
    fn object_or_empty_rejects_a_non_object() {
        let args = [json!("not an object")];
        let err = object_or_empty(&args, 0).unwrap_err();
        assert_eq!(err.code, "BAD_INPUT");
    }

    #[test]
    fn required_str_field_reads_a_present_key() {
        let table = json!({"did": "did:plc:abc"});
        assert_eq!(required_str_field(&table, "did").unwrap(), "did:plc:abc");
    }

    #[test]
    fn required_str_field_names_a_missing_key() {
        let table = json!({});
        let err = required_str_field(&table, "did").unwrap_err();
        assert_eq!(err.code, "BAD_INPUT");
        assert!(err.message.contains("did"));
    }

    #[test]
    fn optional_str_field_reads_a_present_key() {
        let table = json!({"cursor": "abc"});
        assert_eq!(
            optional_str_field(&table, "cursor"),
            Some("abc".to_string())
        );
    }

    #[test]
    fn optional_str_field_is_none_when_absent() {
        let table = json!({});
        assert_eq!(optional_str_field(&table, "cursor"), None);
    }

    #[test]
    fn optional_i64_field_reads_a_present_key() {
        let table = json!({"limit": 50});
        assert_eq!(optional_i64_field(&table, "limit"), Some(50));
    }

    #[test]
    fn optional_i64_field_is_none_when_absent() {
        let table = json!({});
        assert_eq!(optional_i64_field(&table, "limit"), None);
    }

    #[test]
    fn optional_bool_field_reads_a_present_key() {
        let table = json!({"is_delegation": true});
        assert_eq!(optional_bool_field(&table, "is_delegation"), Some(true));
    }

    #[test]
    fn optional_bool_field_is_none_when_absent() {
        let table = json!({});
        assert_eq!(optional_bool_field(&table, "is_delegation"), None);
    }

    #[test]
    fn required_object_field_reads_a_present_object() {
        let table = json!({"record": {"text": "hi"}});
        assert_eq!(
            required_object_field(&table, "record").unwrap(),
            json!({"text": "hi"})
        );
    }

    #[test]
    fn required_object_field_names_a_missing_key() {
        let table = json!({});
        let err = required_object_field(&table, "record").unwrap_err();
        assert_eq!(err.code, "BAD_INPUT");
        assert!(err.message.contains("record"));
    }

    #[test]
    fn required_object_field_rejects_a_non_object() {
        let table = json!({"record": "not an object"});
        let err = required_object_field(&table, "record").unwrap_err();
        assert_eq!(err.code, "BAD_INPUT");
    }

    #[test]
    fn optional_value_field_reads_a_present_key() {
        let table = json!({"read_policy": {"kind": "open"}});
        assert_eq!(
            optional_value_field(&table, "read_policy"),
            Some(json!({"kind": "open"}))
        );
    }

    #[test]
    fn optional_value_field_is_none_when_absent() {
        let table = json!({});
        assert_eq!(optional_value_field(&table, "read_policy"), None);
    }

    #[test]
    fn optional_value_field_is_none_for_null() {
        let table = json!({"read_policy": null});
        assert_eq!(optional_value_field(&table, "read_policy"), None);
    }

    #[test]
    fn get_rejects_lazy_steps() {
        let call = ObjectCall {
            args: vec![json!("at://did:plc:abc/space/x/y")],
            steps: vec![happyview_plugin_sdk::Step {
                name: "where".to_string(),
                args: vec![],
            }],
            call: happyview_plugin_sdk::MethodCall {
                name: "members".to_string(),
                args: vec![],
            },
        };
        let err = get(&call).unwrap_err();
        assert_eq!(err.code, "BAD_INPUT");
    }

    #[test]
    fn get_requires_a_uri() {
        let call = ObjectCall {
            args: vec![],
            steps: vec![],
            call: happyview_plugin_sdk::MethodCall {
                name: "members".to_string(),
                args: vec![],
            },
        };
        let err = get(&call).unwrap_err();
        assert_eq!(err.code, "BAD_INPUT");
    }

    #[test]
    fn update_spec_ignores_a_uri_in_the_table_and_uses_the_handles() {
        use happyview_plugin_sdk::Patch;

        // The table carries a *different* uri than the handle's; the
        // handle's must win, not the table's, or a script could redirect
        // an update at a space other than the one it called `get` on.
        let args = [json!({
            "uri": "at://did:plc:other/space/x/y",
            "display_name": "New name",
        })];
        let spec = update_spec("at://did:plc:abc/space/x/y", &args).unwrap();
        assert_eq!(spec.uri, "at://did:plc:abc/space/x/y");
        assert_eq!(spec.display_name, Patch::Set("New name".to_string()));
        assert_eq!(spec.description, Patch::Unchanged);
    }

    #[test]
    fn update_spec_reads_the_patch_states() {
        use happyview_plugin_sdk::Patch;

        let cleared = update_spec(
            "at://did:plc:abc/space/x/y",
            &[json!({"display_name": false})],
        )
        .unwrap();
        assert_eq!(cleared.display_name, Patch::Clear);

        let unchanged = update_spec("at://did:plc:abc/space/x/y", &[json!({})]).unwrap();
        assert_eq!(unchanged.display_name, Patch::Unchanged);
    }

    /// A space's type is `spaceType` everywhere a script meets it: the
    /// parameter `create` reads, the field a space carries back, and the
    /// surface that documents both.
    #[test]
    fn a_space_type_is_named_spacetype_on_every_surface() {
        let space = space_value(SpaceInfo {
            uri: "at://did:plc:abc/space/app.example.thing/s1".to_string(),
            id: "space-1".to_string(),
            did: "did:plc:abc".to_string(),
            authority_did: "did:plc:abc".to_string(),
            creator_did: "did:plc:abc".to_string(),
            type_nsid: "app.example.thing".to_string(),
            skey: "s1".to_string(),
            display_name: None,
            description: None,
            read_policy: json!({}),
            write_policy: json!({}),
            app_access: json!({}),
            config: json!({}),
            revision: None,
            created_at: "2026-10-02T00:00:00Z".to_string(),
            updated_at: "2026-10-02T00:00:00Z".to_string(),
        });
        assert_eq!(space["spaceType"], json!("app.example.thing"));
        assert_eq!(space.get("type"), None);

        let create = surface()
            .exports
            .into_iter()
            .find(|export| export.name == "create")
            .expect("create export");
        let properties = create.params[0]["properties"]
            .as_array()
            .expect("create's opts properties")
            .clone();
        let names: Vec<&str> = properties
            .iter()
            .filter_map(|property| property["name"].as_str())
            .collect();
        assert!(names.contains(&"spaceType"), "{names:?}");
        assert!(!names.contains(&"type"), "{names:?}");
    }

    #[test]
    fn member_add_spec_reads_required_and_optional_fields() {
        let args = [json!({"did": "did:plc:abc", "access": "write"})];
        let spec = member_add_spec("at://did:plc:xyz/space/t/s", &args).unwrap();
        assert_eq!(spec.uri, "at://did:plc:xyz/space/t/s");
        assert_eq!(spec.did, "did:plc:abc");
        assert_eq!(spec.access, Some("write".to_string()));
        assert_eq!(spec.read, None);
        assert_eq!(spec.write, None);
        assert_eq!(spec.is_delegation, None);
    }

    /// The pair the `access` word cannot name, which is why it is carried
    /// separately at all.
    #[test]
    fn member_add_spec_carries_a_write_only_pair() {
        let args = [json!({"did": "did:plc:abc", "read": false, "write": true})];
        let spec = member_add_spec("at://did:plc:xyz/space/t/s", &args).unwrap();
        assert_eq!(spec.access, None);
        assert_eq!(spec.read, Some(false));
        assert_eq!(spec.write, Some(true));
    }

    #[test]
    fn invite_create_spec_carries_a_write_only_pair() {
        let args = [json!({"read": false, "write": true, "max_uses": 3})];
        let spec = invite_create_spec("at://did:plc:xyz/space/t/s", &args).unwrap();
        assert_eq!(spec.uri, "at://did:plc:xyz/space/t/s");
        assert_eq!(spec.access, None);
        assert_eq!(spec.read, Some(false));
        assert_eq!(spec.write, Some(true));
        assert_eq!(spec.max_uses, Some(3));
    }

    #[test]
    fn invite_create_spec_reads_the_access_word() {
        let args = [json!({"access": "read"})];
        let spec = invite_create_spec("at://did:plc:xyz/space/t/s", &args).unwrap();
        assert_eq!(spec.access, Some("read".to_string()));
        assert_eq!(spec.read, None);
        assert_eq!(spec.write, None);
    }

    #[test]
    fn member_value_carries_the_pair_beside_the_word() {
        let value = member_value(SpaceMemberInfo {
            did: "did:plc:abc".to_string(),
            access: "write".to_string(),
            read: false,
            write: true,
        });
        assert_eq!(value["read"], json!(false));
        assert_eq!(value["write"], json!(true));
        assert_eq!(value["access"], json!("write"));
    }

    #[test]
    fn invite_value_carries_the_pair_beside_the_word() {
        let value = invite_value(SpaceInviteInfo {
            invite_id: "inv-1".to_string(),
            token: "tok".to_string(),
            access: "write".to_string(),
            read: false,
            write: true,
            max_uses: None,
            expires_at: None,
        });
        assert_eq!(value["read"], json!(false));
        assert_eq!(value["write"], json!(true));
    }

    /// `put_member` and `set_member` are the same method under two names, so
    /// neither may be the one that reaches `unknown_function`. Off wasm there
    /// is no host to call, so both stop at the same `HOST_ERROR` — which an
    /// unrouted name never reaches.
    #[test]
    fn put_member_and_set_member_dispatch_alike() {
        let call_named = |name: &str| {
            get(&ObjectCall {
                args: vec![json!("at://did:plc:abc/space/x/y")],
                steps: vec![],
                call: happyview_plugin_sdk::MethodCall {
                    name: name.to_string(),
                    args: vec![json!({"did": "did:plc:member", "read": false, "write": true})],
                },
            })
        };

        let set = call_named("set_member").unwrap_err();
        let put = call_named("put_member").unwrap_err();
        assert_eq!(put.code, set.code);
        assert_eq!(put.message, set.message);
        assert_ne!(put.code, "UNKNOWN_FUNCTION");

        let unknown = call_named("put_memberr").unwrap_err();
        assert_eq!(unknown.code, "UNKNOWN_FUNCTION");
    }

    #[test]
    fn member_add_spec_names_a_missing_did() {
        let args = [json!({})];
        let err = member_add_spec("at://did:plc:xyz/space/t/s", &args).unwrap_err();
        assert_eq!(err.code, "BAD_INPUT");
        assert!(err.message.contains("did"));
    }

    fn writer_page(entries: Value) -> BTreeMap<String, bool> {
        let mut live = BTreeMap::new();
        note_writers(
            &mut live,
            entries.as_array().unwrap(),
            Some("did:plc:authority"),
        );
        live
    }

    #[test]
    fn note_writers_reads_current_and_older_entries() {
        let live = writer_page(json!([
            {"$type": "com.atproto.space.defs#repoWrite", "repo": "did:plc:b", "repoRev": "3b"},
            {"$type": "com.atproto.space.defs#repoRemoved", "repo": "did:plc:c"},
            {"did": "did:plc:a", "rev": "3a"},
            {"did": "did:plc:d"},
        ]));
        assert_eq!(live.get("did:plc:a"), Some(&true));
        assert_eq!(live.get("did:plc:b"), Some(&true));
        assert_eq!(live.get("did:plc:c"), Some(&false));
        assert_eq!(live.get("did:plc:d"), Some(&false));
    }

    #[test]
    fn note_writers_keeps_the_authority_and_the_latest_entry() {
        let live = writer_page(json!([
            {"$type": "com.atproto.space.defs#repoRemoved", "repo": "did:plc:authority"},
            {"$type": "com.atproto.space.defs#repoRemoved", "repo": "did:plc:a"},
            {"$type": "com.atproto.space.defs#repoWrite", "repo": "did:plc:a", "repoRev": "3c"},
        ]));
        assert_eq!(live.get("did:plc:authority"), Some(&true));
        assert_eq!(live.get("did:plc:a"), Some(&true));
    }

    #[test]
    fn page_writers_counts_an_unlisted_authority() {
        let mut live = BTreeMap::new();
        page_writers(&mut live, Some("did:plc:authority"), |_| {
            Ok(json!({"repos": writer_entries(0, 1), "cursor": null}))
        })
        .unwrap();
        assert_eq!(live.get("did:plc:authority"), Some(&true));
        assert_eq!(live.get("did:plc:w00"), Some(&true));
    }

    fn writer_entries(from: usize, to: usize) -> Vec<Value> {
        (from..to)
            .map(|i| json!({"repo": format!("did:plc:w{i:02}"), "repoRev": "3a"}))
            .collect()
    }

    #[test]
    fn page_writers_follows_a_host_with_small_pages() {
        let mut live = BTreeMap::new();
        page_writers(&mut live, None, |cursor| {
            let from: usize = cursor.map_or(0, |c| c.parse().unwrap());
            let to = 5.min(from + 2);
            Ok(json!({"repos": writer_entries(from, to), "cursor": to.to_string()}))
        })
        .unwrap();
        assert_eq!(live.len(), 5);
    }

    #[test]
    fn page_writers_stops_on_a_repeated_cursor() {
        let mut live = BTreeMap::new();
        let mut calls = 0;
        page_writers(&mut live, None, |_| {
            calls += 1;
            Ok(json!({"repos": writer_entries(0, 2), "cursor": "same"}))
        })
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(live.len(), 2);
    }

    #[test]
    fn page_writers_gives_up_on_an_endless_writer_set() {
        let mut live = BTreeMap::new();
        let mut n = 0;
        let err = page_writers(&mut live, None, |_| {
            n += 1;
            Ok(json!({"repos": writer_entries(n, n + 1), "cursor": n.to_string()}))
        })
        .unwrap_err();
        assert_eq!(err.code, "PDS_ERROR");
    }

    #[test]
    fn space_authority_reads_every_uri_form() {
        for uri in [
            "at:space/did:plc:x/app.example.thing/s1",
            "ats://did:plc:x/app.example.thing/s1",
            "at://did:plc:x/space/app.example.thing/s1",
        ] {
            assert_eq!(space_authority(uri), Some("did:plc:x"), "{uri}");
        }
        assert_eq!(space_authority("https://example.com/x"), None);
    }

    #[test]
    fn foreign_limit_defaults_caps_and_refuses() {
        assert_eq!(foreign_limit(None).unwrap(), 50);
        assert_eq!(foreign_limit(Some(7)).unwrap(), 7);
        assert_eq!(foreign_limit(Some(5000)).unwrap(), 100);
        assert_eq!(foreign_limit(Some(0)).unwrap_err().code, "BAD_INPUT");
    }

    #[test]
    fn with_spaces_off_no_space_is_hosted_here() {
        assert!(!hosted(Ok(None)).unwrap());
        let off = PluginError::new("SPACES_DISABLED", "spaces are not enabled");
        assert!(!hosted(Err(off)).unwrap());
        let failed = PluginError::host("database unavailable");
        assert_eq!(hosted(Err(failed)).unwrap_err().code, "HOST_ERROR");
    }

    #[test]
    fn a_swap_cid_is_refused_in_a_space_hosted_elsewhere() {
        assert!(refuse_swap_elsewhere(&None).is_ok());
        let err = refuse_swap_elsewhere(&Some("bafy".to_string())).unwrap_err();
        assert_eq!(err.code, "BAD_INPUT");
    }

    /// Each repo holds `count` records, served `page` at a time with the
    /// index of the next one as the cursor.
    fn fake_repos<'a>(
        repos: &'a [(&'a str, usize)],
        page: usize,
    ) -> impl FnMut(&str, u32, Option<String>) -> Result<Value, PluginError> + 'a {
        move |repo, want, cursor| {
            let count = repos.iter().find(|(r, _)| *r == repo).unwrap().1;
            let from: usize = cursor.map_or(0, |c| c.parse().unwrap());
            let to = count.min(from + page.min(want as usize));
            let records: Vec<Value> = (from..to)
                .map(|i| json!({"uri": format!("at:space/did:plc:x/t/s/{repo}/app.example.thing/{i}"), "cid": "bafy", "value": {"i": i}}))
                .collect();
            let cursor = (to > from).then(|| to.to_string());
            Ok(json!({"records": records, "cursor": cursor}))
        }
    }

    fn keys(page: &Value) -> Vec<String> {
        page["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                format!(
                    "{} {}",
                    r["author_did"].as_str().unwrap(),
                    r["rkey"].as_str().unwrap()
                )
            })
            .collect()
    }

    #[test]
    fn fill_page_spans_writers_and_resumes_mid_repo() {
        let repos = [("did:plc:a", 3), ("did:plc:b", 4)];
        let writers = vec!["did:plc:a".to_string(), "did:plc:b".to_string()];

        let first = fill_page(
            &writers,
            "app.example.thing",
            5,
            None,
            fake_repos(&repos, 2),
        )
        .unwrap();
        assert_eq!(
            keys(&first),
            [
                "did:plc:a 0",
                "did:plc:a 1",
                "did:plc:a 2",
                "did:plc:b 0",
                "did:plc:b 1"
            ]
        );
        assert_eq!(first["cursor"], "did:plc:b 2");
        assert_eq!(first["records"][0]["collection"], "app.example.thing");
        assert_eq!(first["records"][0]["record"], json!({"i": 0}));

        let second = fill_page(
            &writers,
            "app.example.thing",
            5,
            first["cursor"].as_str(),
            fake_repos(&repos, 2),
        )
        .unwrap();
        assert_eq!(keys(&second), ["did:plc:b 2", "did:plc:b 3"]);
        assert!(second["cursor"].is_null());
    }

    #[test]
    fn fill_page_ends_a_full_page_at_a_repo_boundary_with_the_next_repo() {
        let repos = [("did:plc:a", 2), ("did:plc:b", 1)];
        let writers = vec!["did:plc:a".to_string(), "did:plc:b".to_string()];
        let page = fill_page(
            &writers,
            "app.example.thing",
            2,
            None,
            |repo, want, cursor| {
                let mut answer = fake_repos(&repos, 10)(repo, want, cursor)?;
                answer["cursor"] = Value::Null;
                Ok(answer)
            },
        )
        .unwrap();
        assert_eq!(keys(&page), ["did:plc:a 0", "did:plc:a 1"]);
        assert_eq!(page["cursor"], "did:plc:b");
    }

    #[test]
    fn fill_page_resumes_after_a_writer_that_left() {
        let repos = [("did:plc:a", 1), ("did:plc:c", 1)];
        let writers = vec!["did:plc:a".to_string(), "did:plc:c".to_string()];
        let page = fill_page(
            &writers,
            "app.example.thing",
            5,
            Some("did:plc:b 7"),
            fake_repos(&repos, 10),
        )
        .unwrap();
        assert_eq!(keys(&page), ["did:plc:c 0"]);
    }

    #[test]
    fn fill_page_skips_a_writer_with_no_repo_in_the_space() {
        let repos = [("did:plc:b", 1)];
        let writers = vec!["did:plc:a".to_string(), "did:plc:b".to_string()];
        let mut serve = fake_repos(&repos, 10);
        let page = fill_page(
            &writers,
            "app.example.thing",
            5,
            None,
            |repo, want, cursor| match repo {
                "did:plc:a" => Err(PluginError::new(
                    "NOT_FOUND",
                    r#"com.atproto.space.listRecords: 400 Bad Request {"error":"RepoNotFound"}"#,
                )),
                _ => serve(repo, want, cursor),
            },
        )
        .unwrap();
        assert_eq!(keys(&page), ["did:plc:b 0"]);
    }

    #[test]
    fn no_repo_is_only_the_writer_hosts_refusal() {
        let refused = |message: &str| no_repo(&PluginError::new("NOT_FOUND", message));
        assert!(refused(
            "com.atproto.space.listRecords: 404 Not Found {\"error\":\"NotFound\"}"
        ));
        assert!(refused(
            r#"com.atproto.space.listRecords: 400 Bad Request {"error":"SpaceNotFound"}"#
        ));
        assert!(!refused("can't resolve did:plc:a's PDS: request timed out"));
        assert!(!refused(
            "can't resolve did:web:a.example's PDS: HTTP status: 404 "
        ));
        assert!(!no_repo(&PluginError::new("PDS_ERROR", "RepoNotFound")));
    }

    #[test]
    fn fill_page_fails_when_a_writers_host_cant_be_resolved() {
        let writers = vec!["did:plc:a".to_string()];
        let err = fill_page(&writers, "app.example.thing", 5, None, |_, _, _| {
            Err(PluginError::new(
                "NOT_FOUND",
                "can't resolve did:plc:a's PDS: request timed out",
            ))
        })
        .unwrap_err();
        assert_eq!(err.code, "NOT_FOUND");
    }

    fn oversized() -> PluginError {
        PluginError::new(
            "PDS_ERROR",
            "com.atproto.space.listRecords answered with more than 2097152 bytes",
        )
    }

    #[test]
    fn fill_page_asks_for_fewer_records_when_an_answer_is_too_large() {
        let repos = [("did:plc:a", 7)];
        let writers = vec!["did:plc:a".to_string()];
        let mut wants = Vec::new();
        let mut serve = fake_repos(&repos, 10);
        let page = fill_page(
            &writers,
            "app.example.thing",
            10,
            None,
            |repo, want, cursor| {
                wants.push(want);
                if want > 2 {
                    return Err(oversized());
                }
                serve(repo, want, cursor)
            },
        )
        .unwrap();
        assert_eq!(keys(&page).len(), 7);
        assert!(page["cursor"].is_null());
        assert_eq!(wants, [10, 5, 2, 2, 2, 2, 2]);
    }

    #[test]
    fn fill_page_gives_up_when_one_record_is_too_large() {
        let writers = vec!["did:plc:a".to_string()];
        let err = fill_page(&writers, "app.example.thing", 4, None, |_, _, _| {
            Err(oversized())
        })
        .unwrap_err();
        assert_eq!(err.code, "PDS_ERROR");
    }

    #[test]
    fn foreign_record_ref_keeps_uri_and_cid() {
        let answer =
            json!({"uri": "at:space/did:plc:x/t/s/did:plc:a/c/1", "cid": "bafy", "commit": {}});
        assert_eq!(
            foreign_record_ref(&answer),
            json!({"uri": "at:space/did:plc:x/t/s/did:plc:a/c/1", "cid": "bafy"})
        );
    }
}

#[cfg(test)]
mod surface_tests {
    #[test]
    fn the_surface_parses() {
        happyview_plugin_sdk::declarations::assert_surface_parses(&super::surface());
    }
}
