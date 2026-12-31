//! What a group says about itself and its members, read live from its host.

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use happyview_plugin_sdk::{json, BlobData, Map, PluginError, Value};

use crate::coverage::Held;
use crate::nsid;

const MAX_LIST_PAGES: usize = 20;
const MAX_INVITES: usize = 100;

/// The reads this plugin makes, so the rules can be tested without a host.
pub trait Network {
    /// A DID or handle's DID, and its handle when it has one.
    fn resolve_identity(&self, identifier: &str) -> Result<(String, Option<String>), PluginError>;
    /// The `#atproto_pds` endpoint in a DID's document, which for a group is
    /// its host.
    fn resolve_host(&self, did: &str) -> Result<Option<String>, PluginError>;
    /// A page of the caller's spaces of one type, from their own PDS.
    fn caller_spaces(&self, space_type: &str, cursor: Option<String>)
        -> Result<Value, PluginError>;
    /// One record from `repo`'s copy of a space, read as the caller.
    fn space_record(
        &self,
        space: &str,
        repo: &str,
        collection: &str,
        rkey: &str,
    ) -> Result<Option<Value>, PluginError>;
    /// An image blob from `repo`'s copy of a space, read as the caller.
    fn space_blob(
        &self,
        space: &str,
        repo: &str,
        cid: &str,
    ) -> Result<Option<BlobData>, PluginError>;
    /// A page of the writers of a space, from its host, read as the caller.
    fn space_writers(&self, space: &str, cursor: Option<String>) -> Result<Value, PluginError>;
    /// A page of `repo`'s records in one collection of a space, read as the
    /// caller.
    fn space_records(
        &self,
        space: &str,
        repo: &str,
        collection: &str,
        cursor: Option<String>,
    ) -> Result<Value, PluginError>;
    /// A record created or replaced in the caller's own repo in a space.
    fn put_space_record(
        &self,
        space: &str,
        collection: &str,
        rkey: &str,
        record: Value,
    ) -> Result<Value, PluginError>;
    /// A DID's document, or `None` when it has none.
    fn did_document(&self, did: &str) -> Result<Option<Value>, PluginError>;
    /// A procedure sent through the caller's own PDS to `proxy`.
    fn caller_procedure(
        &self,
        method: &str,
        input: Value,
        proxy: &str,
    ) -> Result<Value, PluginError>;
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Did(String);

impl Did {
    pub fn parse(value: &str) -> Result<Self, PluginError> {
        match value.strip_prefix("did:") {
            Some(rest) if rest.contains(':') => Ok(Self(value.to_string())),
            _ => Err(PluginError::bad_input(format!("'{value}' is not a DID"))),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where someone stands in a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// The group's own account: implicitly a member with every permission.
    Group,
    Member {
        roles: Vec<String>,
    },
    Outsider,
}

impl Standing {
    pub fn is_member(&self) -> bool {
        !matches!(self, Standing::Outsider)
    }
}

pub struct Groups<'a, N: Network> {
    net: &'a N,
}

impl<'a, N: Network> Groups<'a, N> {
    pub fn new(net: &'a N) -> Self {
        Self { net }
    }

    /// A group named by DID or handle.
    pub fn group_did(&self, group: &str) -> Result<Did, PluginError> {
        if group.starts_with("did:") {
            return Did::parse(group);
        }
        let (did, _) = self.net.resolve_identity(group)?;
        Did::parse(&did)
    }

    pub fn resolve(&self, group: &str) -> Result<Value, PluginError> {
        let (did, handle) = self.net.resolve_identity(group)?;
        let host = self.net.resolve_host(&did)?;
        Ok(json!({"did": did, "handle": handle, "host": host}))
    }

    /// The group's card, from `about` and `config` in its `meta` space. `None`
    /// when it has neither.
    pub fn card(&self, group: &Did) -> Result<Option<Value>, PluginError> {
        let meta = nsid::space_uri(group.as_str(), nsid::META_SPACE);
        let about = self.self_record(&meta, group, nsid::ABOUT)?;
        let config = self.self_record(&meta, group, nsid::CONFIG)?;
        if about.is_none() && config.is_none() {
            return Ok(None);
        }
        let about = about.unwrap_or(Value::Null);
        let mut card = Map::new();
        card.insert("did".into(), json!(group.as_str()));
        for (from, to) in [
            ("displayName", "display_name"),
            ("description", "description"),
            ("avatar", "avatar"),
            ("website", "website"),
        ] {
            if let Some(value) = about.get(from).filter(|v| !v.is_null()) {
                card.insert(to.into(), value.clone());
            }
        }
        if let Some(policy) = config.as_ref().and_then(|c| c.get("joinPolicy")) {
            card.insert("join_policy".into(), policy.clone());
        }
        Ok(Some(Value::Object(card)))
    }

    /// The image the group's `about` names as its avatar, with its CID.
    /// `None` when it names none, or its host no longer has it.
    pub fn avatar(&self, group: &Did) -> Result<Option<Value>, PluginError> {
        let meta = nsid::space_uri(group.as_str(), nsid::META_SPACE);
        let about = self.self_record(&meta, group, nsid::ABOUT)?;
        let Some(cid) = about.as_ref().and_then(|a| blob_cid(&a["avatar"])) else {
            return Ok(None);
        };
        let Some(blob) = self.net.space_blob(&meta, group.as_str(), cid)? else {
            return Ok(None);
        };
        let mut avatar = serde_json::to_value(blob).map_err(PluginError::from)?;
        avatar["cid"] = json!(cid);
        Ok(Some(avatar))
    }

    /// The groups `member` is in, from the `members` spaces their PDS lists.
    /// A group whose membership record for them is gone, or that no longer
    /// lets them read it, is left out. One whose host fails is marked
    /// `unreachable`.
    pub fn list_groups(&self, member: &Did) -> Result<Vec<Value>, PluginError> {
        let mut groups = BTreeSet::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_LIST_PAGES {
            let page = self.net.caller_spaces(nsid::MEMBERS_SPACE, cursor.take())?;
            for listed in page["spaces"].as_array().into_iter().flatten() {
                let uri = listed["space"].as_str().or_else(|| listed["uri"].as_str());
                let Some(uri) = uri else { continue };
                if nsid::space_type(uri) != Some(nsid::MEMBERS_SPACE) {
                    continue;
                }
                if let Some(group) = nsid::space_authority(uri) {
                    groups.insert(Did(group.to_string()));
                }
            }
            match page["cursor"].as_str() {
                Some(next) if !next.is_empty() => cursor = Some(next.to_string()),
                _ => break,
            }
        }

        let mut cards = Vec::new();
        for group in groups {
            let unreachable = json!({"did": group.as_str(), "unreachable": true});
            match self.standing(&group, member) {
                Ok(standing) if standing.is_member() => {}
                Ok(_) => continue,
                Err(e) if gone(&e) => continue,
                Err(_) => {
                    cards.push(unreachable);
                    continue;
                }
            }
            cards.push(match self.card(&group) {
                Ok(Some(card)) => card,
                Ok(None) => json!({"did": group.as_str()}),
                Err(e) if gone(&e) => json!({"did": group.as_str()}),
                Err(_) => unreachable,
            });
        }
        Ok(cards)
    }

    /// `member`'s standing, from their `membership` record in the group's
    /// `members` space. A `confirmation` alone counts for nothing.
    pub fn standing(&self, group: &Did, member: &Did) -> Result<Standing, PluginError> {
        if group == member {
            return Ok(Standing::Group);
        }
        let members = nsid::space_uri(group.as_str(), nsid::MEMBERS_SPACE);
        let key = nsid::membership_key(member.as_str());
        let Some(membership) = self.record(&members, group, nsid::MEMBERSHIP, &key)? else {
            return Ok(Standing::Outsider);
        };
        Ok(Standing::Member {
            roles: strings(&membership["roles"]),
        })
    }

    /// Every permission `member`'s roles grant across the group: the union of
    /// each role record's `permissions`. `None` means every permission.
    pub fn permissions(
        &self,
        group: &Did,
        standing: &Standing,
    ) -> Result<Option<BTreeSet<String>>, PluginError> {
        let roles = match standing {
            Standing::Group => return Ok(None),
            Standing::Outsider => return Ok(Some(BTreeSet::new())),
            Standing::Member { roles } => roles,
        };
        let members = nsid::space_uri(group.as_str(), nsid::MEMBERS_SPACE);
        let mut granted = BTreeSet::new();
        for role in roles {
            if let Some(record) = self.record(&members, group, nsid::ROLE, role)? {
                granted.extend(strings(&record["permissions"]));
            }
        }
        Ok(Some(granted))
    }

    /// Ask to join `group` as the caller, redeeming `invite` when given. The
    /// host's answer: `admitted` with the `membership`, or `pending` with the
    /// `request`.
    pub fn join(
        &self,
        group: &Did,
        invite: Option<&str>,
        message: Option<&str>,
    ) -> Result<Value, PluginError> {
        let mut input = Map::new();
        input.insert("group".into(), json!(group.as_str()));
        if let Some(invite) = invite {
            input.insert("invite".into(), json!(invite));
        }
        if let Some(message) = message {
            input.insert("message".into(), json!(message));
        }
        let service = self.host_service(group)?;
        self.net
            .caller_procedure(nsid::REQUEST_JOIN, Value::Object(input), &service)
    }

    /// The invites in `member`'s inbox, from every group that wrote one. An
    /// inbox that doesn't exist holds none.
    pub fn invites(&self, member: &Did) -> Result<Vec<Value>, PluginError> {
        let inbox = nsid::space_uri(member.as_str(), nsid::INBOX_SPACE);
        let mut writers = BTreeSet::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_LIST_PAGES {
            let page = match self.net.space_writers(&inbox, cursor.take()) {
                Ok(page) => page,
                Err(e) if gone(&e) => return Ok(Vec::new()),
                Err(e) => return Err(e),
            };
            for listed in page["repos"].as_array().into_iter().flatten() {
                let removed = listed["$type"]
                    .as_str()
                    .is_some_and(|t| t.ends_with("#repoRemoved"));
                match listed["repo"].as_str() {
                    Some(repo) if !removed && repo != member.as_str() => {
                        writers.insert(Did(repo.to_string()));
                    }
                    _ => {}
                }
            }
            match page["cursor"].as_str() {
                Some(next) if !next.is_empty() => cursor = Some(next.to_string()),
                _ => break,
            }
        }

        let mut invites = Vec::new();
        for group in writers {
            let mut cursor: Option<String> = None;
            for _ in 0..MAX_LIST_PAGES {
                let page = match self.net.space_records(
                    &inbox,
                    group.as_str(),
                    nsid::INVITE,
                    cursor.take(),
                ) {
                    Ok(page) => page,
                    Err(e) if gone(&e) => break,
                    Err(e) => return Err(e),
                };
                for record in page["records"].as_array().into_iter().flatten() {
                    if let Some(invite) = invite(&group, record) {
                        invites.push(invite);
                    }
                    if invites.len() == MAX_INVITES {
                        return Ok(invites);
                    }
                }
                match page["cursor"].as_str() {
                    Some(next) if !next.is_empty() => cursor = Some(next.to_string()),
                    _ => break,
                }
            }
        }
        Ok(invites)
    }

    /// Write the caller's `confirmation` in `group`'s `members` space, their
    /// side of a membership.
    pub fn confirm(&self, group: &Did, created_at: &str) -> Result<Value, PluginError> {
        let members = nsid::space_uri(group.as_str(), nsid::MEMBERS_SPACE);
        self.net.put_space_record(
            &members,
            nsid::CONFIRMATION,
            nsid::SELF_KEY,
            json!({"$type": nsid::CONFIRMATION, "createdAt": created_at}),
        )
    }

    /// Leave `group` as the caller.
    pub fn leave(&self, group: &Did) -> Result<(), PluginError> {
        let service = self.host_service(group)?;
        self.net.caller_procedure(
            nsid::LEAVE_GROUP,
            json!({"group": group.as_str()}),
            &service,
        )?;
        Ok(())
    }

    /// The `#atgrp` service of `group`'s host, for the caller's PDS to relay
    /// member calls to: the `did:web` of the host's address, when that DID's
    /// document names an `#atgrp` service there.
    pub fn host_service(&self, group: &Did) -> Result<String, PluginError> {
        let not_found = |why: String| {
            PluginError::new(
                "NOT_FOUND",
                format!("can't call {}'s host: {why}", group.as_str()),
            )
        };
        let host = self
            .net
            .resolve_host(group.as_str())?
            .ok_or_else(|| not_found("its DID document names no host".into()))?;
        let did = web_did(&host)
            .ok_or_else(|| not_found(format!("{host} isn't an address a did:web can name")))?;
        let document = self
            .net
            .did_document(&did)?
            .ok_or_else(|| not_found(format!("{did} has no DID document")))?;
        if !serves_groups(&document, &did, &host) {
            return Err(not_found(format!(
                "{did} names no #{} service at {host}",
                nsid::HOST_SERVICE
            )));
        }
        Ok(format!("{did}#{}", nsid::HOST_SERVICE))
    }

    pub fn can(&self, group: &Did, member: &Did, permission: &str) -> Result<bool, PluginError> {
        let standing = self.standing(group, member)?;
        Ok(self.permissions(group, &standing)?.is_none_or(|granted| {
            Held::new(group, granted.iter().map(String::as_str)).covers(permission)
        }))
    }

    fn self_record(
        &self,
        space: &str,
        group: &Did,
        collection: &str,
    ) -> Result<Option<Value>, PluginError> {
        self.record(space, group, collection, nsid::SELF_KEY)
    }

    fn record(
        &self,
        space: &str,
        group: &Did,
        collection: &str,
        rkey: &str,
    ) -> Result<Option<Value>, PluginError> {
        Ok(self
            .net
            .space_record(space, group.as_str(), collection, rkey)?
            .map(|found| found["value"].clone()))
    }
}

/// The `did:web` of an `https` origin, with a port written `%3A`. Any other
/// scheme, or an address with a path, has none.
pub fn web_did(origin: &str) -> Option<String> {
    let authority = origin.strip_prefix("https://")?.trim_end_matches('/');
    let valid = !authority.is_empty()
        && authority
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'));
    valid.then(|| format!("did:web:{}", authority.replace(':', "%3A")))
}

/// Whether `document` names an `#atgrp` service at `host`.
fn serves_groups(document: &Value, did: &str, host: &str) -> bool {
    let id = format!("#{}", nsid::HOST_SERVICE);
    let full_id = format!("{did}{id}");
    document["service"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|service| {
            let named = service["id"]
                .as_str()
                .is_some_and(|s| s == id || s == full_id);
            let at_host = service["serviceEndpoint"]
                .as_str()
                .is_some_and(|e| e.trim_end_matches('/') == host.trim_end_matches('/'));
            named && at_host
        })
}

/// The host's way of saying a space or record is no longer the caller's to
/// read.
/// An invite record as scripts see it, or `None` when it has no URI or no
/// `createdAt`.
fn invite(group: &Did, record: &Value) -> Option<Value> {
    let uri = record["uri"].as_str()?;
    let value = &record["value"];
    let created_at = value["createdAt"].as_str()?;
    let mut invite = Map::new();
    invite.insert("uri".into(), json!(uri));
    invite.insert("group".into(), json!(group.as_str()));
    invite.insert("created_at".into(), json!(created_at));
    for (from, to) in [("expiresAt", "expires_at"), ("message", "message")] {
        if let Some(text) = value[from].as_str() {
            invite.insert(to.into(), json!(text));
        }
    }
    Some(Value::Object(invite))
}

fn gone(e: &PluginError) -> bool {
    matches!(e.code.as_str(), "NOT_AUTHORIZED" | "NOT_FOUND")
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(String::from))
        .collect()
}

/// The CID a blob ref names, in its current form or the legacy one.
fn blob_cid(blob: &Value) -> Option<&str> {
    blob["ref"]["$link"]
        .as_str()
        .or_else(|| blob["cid"].as_str())
        .filter(|cid| !cid.is_empty())
}
