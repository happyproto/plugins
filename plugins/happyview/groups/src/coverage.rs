//! Whether a member's role permissions cover a permission, as Atmosphere
//! Groups checks it: "covered by their own permissions, after expanding
//! permission sets" (https://www.atmospheregroups.org/spec/, Roles &
//! Access), with coverage as atproto's permission spec defines it
//! (https://atproto.com/specs/permission). HappyView's own scope matcher,
//! `happyview-scopes`, does the matching.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use happyview_plugin_sdk::Value;
use happyview_scopes::{
    AccountPermission, BlobPermission, IdentityPermission, IncludeScope, IncludedPermission,
    LexPermission, LexPermissionSet, LexValue, RepoPermission, RpcPermission, ScopePermissions,
    SpacePermission,
};

use crate::groups::Did;

/// Atmosphere Groups' own permission sets, from group-host 8de8b58 (MIT, see
/// `permission_sets/LICENSE-MIT`). Another app's set would have to be fetched
/// from its publisher, so an `include:` of one expands to nothing.
pub(crate) const SETS: [(&str, &str); 5] = [
    (
        "org.atgrp.authManageAdmin",
        include_str!("permission_sets/authManageAdmin.json"),
    ),
    (
        "org.atgrp.authManageBasic",
        include_str!("permission_sets/authManageBasic.json"),
    ),
    (
        "org.atgrp.authManageMembers",
        include_str!("permission_sets/authManageMembers.json"),
    ),
    (
        "org.atgrp.authModerate",
        include_str!("permission_sets/authModerate.json"),
    ),
    (
        "org.atgrp.authParticipate",
        include_str!("permission_sets/authParticipate.json"),
    ),
];

/// What kind of permission a string is, by its resource prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A resource atproto defines coverage for.
    Resource,
    /// `include:`, expanded when it is one of `SETS`.
    Include,
    /// `atproto`, `transition:`, or anything atproto does not define, which
    /// only the identical string covers.
    Verbatim,
}

impl Kind {
    fn of(permission: &str) -> Self {
        let prefix = permission
            .split_once([':', '?'])
            .map_or(permission, |(prefix, _)| prefix);
        match prefix {
            "repo" | "rpc" | "blob" | "identity" | "account" | "space" => Self::Resource,
            "include" if prefix != permission => Self::Include,
            _ => Self::Verbatim,
        }
    }
}

/// The permissions a member's roles hold together, in `group`.
pub struct Held<'a> {
    group: &'a Did,
    scopes: ScopePermissions,
}

impl<'a> Held<'a> {
    pub fn new<'p>(group: &'a Did, granted: impl IntoIterator<Item = &'p str>) -> Self {
        let mut scopes = Vec::new();
        for permission in granted {
            match Kind::of(permission) {
                Kind::Resource => scopes.push(resolved(group, permission)),
                Kind::Include => {
                    scopes.push(permission.to_string());
                    scopes.extend(expand(group, permission).unwrap_or_default());
                }
                Kind::Verbatim => scopes.push(permission.to_string()),
            }
        }
        Self {
            group,
            scopes: ScopePermissions::from_scopes(scopes),
        }
    }

    /// Whether everything `asked` grants is granted here. Several held
    /// permissions may cover it between them.
    pub fn covers(&self, asked: &str) -> bool {
        match Kind::of(asked) {
            Kind::Resource => {
                valid(asked) && self.scopes.covers_scope(&resolved(self.group, asked))
            }
            Kind::Include => {
                self.scopes.has(asked)
                    || expand(self.group, asked).is_some_and(|granted| {
                        !granted.is_empty() && granted.iter().all(|g| self.scopes.covers_scope(g))
                    })
            }
            Kind::Verbatim => self.scopes.has(asked),
        }
    }
}

fn valid(permission: &str) -> bool {
    RepoPermission::parse(permission).is_some()
        || RpcPermission::parse(permission).is_some()
        || BlobPermission::parse(permission).is_some()
        || IdentityPermission::parse(permission).is_some()
        || AccountPermission::parse(permission).is_some()
        || SpacePermission::parse(permission).is_some()
}

/// `permission` with a space authority of `self` read as the group, which is
/// who a role's permissions act as.
fn resolved(group: &Did, permission: &str) -> String {
    match SpacePermission::parse(permission) {
        Some(space) => render_space(&space.with_resolved_authority(group.as_str())),
        None => permission.to_string(),
    }
}

/// The permissions an `include:` of one of `SETS` grants, or `None` for any
/// other set.
pub(crate) fn expand(group: &Did, include: &str) -> Option<Vec<String>> {
    let scope = IncludeScope::parse(include)?;
    let (_, lexicon) = SETS.iter().find(|(nsid, _)| *nsid == scope.nsid)?;
    let set = permission_set(lexicon)?;
    Some(
        scope
            .expand(&set)
            .into_iter()
            .map(|granted| match granted {
                IncludedPermission::Repo(p) => render_repo(&p),
                IncludedPermission::Rpc(p) => render_rpc(&p),
                IncludedPermission::Space(p) => {
                    render_space(&p.with_resolved_authority(group.as_str()))
                }
            })
            .collect(),
    )
}

/// A `permission-set` lexicon's permissions. A permission with a value of a
/// kind no permission takes is left out.
pub(crate) fn permission_set(lexicon: &str) -> Option<LexPermissionSet> {
    let doc: Value = serde_json::from_str(lexicon).ok()?;
    let main = &doc["defs"]["main"];
    if main["type"] != "permission-set" {
        return None;
    }
    let permissions = main["permissions"]
        .as_array()?
        .iter()
        .filter_map(|p| {
            let p = p.as_object()?;
            let resource = p.get("resource")?.as_str()?.to_string();
            let params = p
                .iter()
                .filter(|(key, _)| !matches!(key.as_str(), "type" | "resource"))
                .map(|(key, value)| Some((key.clone(), lex_value(value)?)))
                .collect::<Option<Vec<_>>>()?;
            Some(LexPermission { resource, params })
        })
        .collect();
    Some(LexPermissionSet { permissions })
}

fn lex_value(value: &Value) -> Option<LexValue> {
    match value {
        Value::String(s) => Some(LexValue::Scalar(s.clone())),
        Value::Bool(b) => Some(LexValue::Bool(*b)),
        Value::Array(items) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .map(LexValue::List),
        _ => None,
    }
}

/// A scope string in the query form `happyview-scopes` parses back to the
/// same permission.
struct Query(String);

impl Query {
    fn new(resource: &str) -> Self {
        Self(resource.to_string())
    }

    fn param(mut self, key: &str, value: &str) -> Self {
        self.0.push(if self.0.contains('?') { '&' } else { '?' });
        self.0.push_str(key);
        self.0.push('=');
        for byte in value.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~*".contains(&byte) {
                self.0.push(byte as char);
            } else {
                self.0.push_str(&alloc::format!("%{byte:02X}"));
            }
        }
        self
    }

    fn params<'v>(self, key: &str, values: impl IntoIterator<Item = &'v str>) -> Self {
        values
            .into_iter()
            .fold(self, |q, value| q.param(key, value))
    }
}

fn render_repo(p: &RepoPermission) -> String {
    Query::new("repo")
        .params("collection", p.collection.iter().map(String::as_str))
        .params("action", p.action.iter().map(|a| a.as_str()))
        .0
}

fn render_rpc(p: &RpcPermission) -> String {
    Query::new("rpc")
        .params("lxm", p.lxm.iter().map(String::as_str))
        .param("aud", &p.aud)
        .0
}

fn render_space(p: &SpacePermission) -> String {
    Query::new("space")
        .param("spaceType", &p.space_type)
        .param("authority", &p.authority)
        .param("skey", &p.skey)
        .params("collection", p.collection.iter().map(String::as_str))
        .params("action", p.action.iter().map(|a| a.as_str()))
        .params("manage", p.manage.iter().map(|m| m.as_str()))
        .0
}
