//! What a group says about itself and its members, read live from its host.

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use happyview_plugin_sdk::{json, Map, PluginError, Value};

use crate::nsid;

const MAX_LIST_PAGES: usize = 20;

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

    /// The groups `member` is in, from the `members` spaces their PDS lists.
    /// A group whose membership record for them is gone, or that no longer
    /// lets them read it, is left out.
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
            match self.standing(&group, member) {
                Ok(standing) if standing.is_member() => {}
                Ok(_) => continue,
                Err(e) if gone(&e) => continue,
                Err(e) => return Err(e),
            }
            let card = self.card(&group)?;
            cards.push(card.unwrap_or_else(|| json!({"did": group.as_str()})));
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

    pub fn can(&self, group: &Did, member: &Did, permission: &str) -> Result<bool, PluginError> {
        let standing = self.standing(group, member)?;
        Ok(self
            .permissions(group, &standing)?
            .is_none_or(|granted| granted.iter().any(|g| grants(g, permission))))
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

/// Whether a role's `granted` permission covers the `asked` one. The spec
/// defines no matching for role permissions, so only the same string does.
fn grants(granted: &str, asked: &str) -> bool {
    granted == asked
}

/// The host's way of saying a space or record is no longer the caller's to
/// read.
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
