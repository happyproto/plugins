use std::cell::RefCell;
use std::collections::BTreeMap;

use super::*;

const GROUP: &str = "did:plc:group";
const OTHER_GROUP: &str = "did:plc:other";
const ALICE: &str = "did:plc:alice";
const BOB: &str = "did:plc:bob";

#[derive(Default)]
struct Fake {
    identities: BTreeMap<String, (String, Option<String>)>,
    hosts: BTreeMap<String, String>,
    pages: Vec<Value>,
    records: BTreeMap<(String, String, String, String), Value>,
    refused: BTreeMap<String, &'static str>,
    reads: RefCell<Vec<String>>,
}

impl Fake {
    fn put(&mut self, group: &str, space: &str, collection: &str, rkey: &str, value: Value) {
        self.records.insert(
            (
                nsid::space_uri(group, space),
                group.into(),
                collection.into(),
                rkey.into(),
            ),
            value,
        );
    }

    fn member(&mut self, group: &str, did: &str, roles: &[&str]) {
        let key = nsid::membership_key(did);
        self.put(
            group,
            nsid::MEMBERS_SPACE,
            nsid::MEMBERSHIP,
            &key,
            json!({"roles": roles, "createdAt": "2026-12-01T00:00:00Z"}),
        );
    }

    fn role(&mut self, group: &str, key: &str, permissions: &[&str]) {
        self.put(
            group,
            nsid::MEMBERS_SPACE,
            nsid::ROLE,
            key,
            json!({"permissions": permissions}),
        );
    }
}

impl Network for Fake {
    fn resolve_identity(&self, identifier: &str) -> Result<(String, Option<String>), PluginError> {
        self.identities
            .get(identifier)
            .cloned()
            .ok_or_else(|| PluginError::new("NOT_FOUND", "no such identity"))
    }

    fn resolve_host(&self, did: &str) -> Result<Option<String>, PluginError> {
        Ok(self.hosts.get(did).cloned())
    }

    fn caller_spaces(
        &self,
        space_type: &str,
        cursor: Option<String>,
    ) -> Result<Value, PluginError> {
        assert_eq!(space_type, nsid::MEMBERS_SPACE);
        let index = cursor.map_or(0, |c| c.parse::<usize>().unwrap());
        Ok(self
            .pages
            .get(index)
            .cloned()
            .unwrap_or(json!({"spaces": []})))
    }

    fn space_record(
        &self,
        space: &str,
        repo: &str,
        collection: &str,
        rkey: &str,
    ) -> Result<Option<Value>, PluginError> {
        self.reads
            .borrow_mut()
            .push(format!("{repo} {collection} {rkey}"));
        if let Some(code) = self.refused.get(repo) {
            return Err(PluginError::new(*code, "refused"));
        }
        Ok(self
            .records
            .get(&(space.into(), repo.into(), collection.into(), rkey.into()))
            .map(|value| json!({"uri": "x", "value": value})))
    }
}

fn call(fake: &Fake, function: &str, args: Value) -> Result<Value, PluginError> {
    call_as(fake, function, args, Some(ALICE))
}

fn call_as(
    fake: &Fake,
    function: &str,
    args: Value,
    caller: Option<&str>,
) -> Result<Value, PluginError> {
    let ctx = CallContext {
        caller_did: caller.map(String::from),
        ..Default::default()
    };
    run(&Groups::new(fake), function, args.as_array().unwrap(), &ctx)
}

fn a_group() -> Fake {
    let mut fake = Fake::default();
    fake.put(
        GROUP,
        nsid::META_SPACE,
        nsid::ABOUT,
        "self",
        json!({
            "displayName": "The Group",
            "description": "We do things",
            "website": "https://group.example",
        }),
    );
    fake.put(
        GROUP,
        nsid::META_SPACE,
        nsid::CONFIG,
        "self",
        json!({"joinPolicy": "approval"}),
    );
    fake.role(GROUP, "admin", &["manage=create", "space:*?manage=update"]);
    fake.role(GROUP, "member", &["rpc:org.atgrp.mod.submitReport"]);
    fake.role(
        GROUP,
        "events",
        &["space:*?collection=com.atproto.label.record"],
    );
    fake.member(GROUP, ALICE, &["member", "events"]);
    fake
}

#[test]
fn a_card_comes_from_about_and_config() {
    let fake = a_group();
    assert_eq!(
        call(&fake, "group", json!([GROUP])).unwrap(),
        json!({
            "did": GROUP,
            "display_name": "The Group",
            "description": "We do things",
            "website": "https://group.example",
            "join_policy": "approval",
        })
    );
    assert_eq!(
        call(&fake, "group", json!([OTHER_GROUP])).unwrap(),
        Value::Null
    );
}

#[test]
fn a_group_named_by_handle_is_resolved_first() {
    let mut fake = a_group();
    fake.identities.insert(
        "group.example".into(),
        (GROUP.into(), Some("group.example".into())),
    );
    fake.hosts
        .insert(GROUP.into(), "https://host.example".into());
    assert_eq!(
        call(&fake, "group", json!(["group.example"])).unwrap()["did"],
        GROUP
    );
    assert_eq!(
        call(&fake, "resolve", json!(["group.example"])).unwrap(),
        json!({"did": GROUP, "handle": "group.example", "host": "https://host.example"})
    );
}

#[test]
fn membership_is_the_groups_record_alone() {
    let fake = a_group();
    assert_eq!(
        call(&fake, "is_member", json!([GROUP, ALICE])).unwrap(),
        json!(true)
    );
    assert_eq!(
        call(&fake, "is_member", json!([GROUP, BOB])).unwrap(),
        json!(false)
    );
    assert_eq!(
        call(&fake, "is_member", json!([GROUP, GROUP])).unwrap(),
        json!(true)
    );
}

#[test]
fn roles_are_the_membership_keys() {
    let fake = a_group();
    assert_eq!(
        call(&fake, "roles", json!([GROUP, ALICE])).unwrap(),
        json!(["member", "events"])
    );
    assert_eq!(
        call(&fake, "roles", json!([GROUP, BOB])).unwrap(),
        json!([])
    );
}

#[test]
fn a_member_can_do_what_any_of_their_roles_grants() {
    let fake = a_group();
    let can = |did: &str, permission: &str| {
        call(&fake, "can", json!([GROUP, did, permission])).unwrap() == json!(true)
    };
    assert!(can(ALICE, "rpc:org.atgrp.mod.submitReport"));
    assert!(can(ALICE, "space:*?collection=com.atproto.label.record"));
    assert!(!can(ALICE, "manage=create"));
    assert!(!can(BOB, "rpc:org.atgrp.mod.submitReport"));
    assert!(can(GROUP, "manage=create"));
}

#[test]
fn a_role_with_no_record_grants_nothing() {
    let mut fake = a_group();
    fake.member(GROUP, BOB, &["ghost"]);
    assert_eq!(
        call(&fake, "can", json!([GROUP, BOB, "manage=create"])).unwrap(),
        json!(false)
    );
    assert_eq!(
        call(&fake, "is_member", json!([GROUP, BOB])).unwrap(),
        json!(true)
    );
}

#[test]
fn a_did_web_member_is_read_at_its_unencoded_key() {
    let mut fake = a_group();
    let member = "did:web:localhost%3A2583";
    fake.member(GROUP, member, &["member"]);
    assert_eq!(
        call(&fake, "is_member", json!([GROUP, member])).unwrap(),
        json!(true)
    );
    assert!(fake
        .reads
        .borrow()
        .iter()
        .any(|r| r.ends_with("did:web:localhost:2583")));
}

#[test]
fn list_groups_keeps_the_groups_whose_membership_stands() {
    let mut fake = a_group();
    let left = "did:plc:left";
    let gone = "did:plc:gone";
    fake.refused.insert(gone.into(), "NOT_AUTHORIZED");
    fake.pages = vec![
        json!({"spaces": [
            {"space": nsid::space_uri(GROUP, nsid::MEMBERS_SPACE)},
            {"space": nsid::space_uri(left, nsid::MEMBERS_SPACE)},
            {"space": nsid::space_uri(GROUP, nsid::META_SPACE)},
        ], "cursor": "1"}),
        json!({"spaces": [
            {"uri": format!("at://{gone}/space/{}/self", nsid::MEMBERS_SPACE)},
            {"space": format!("at://{GROUP}/space/{}/self", nsid::MEMBERS_SPACE)},
        ]}),
    ];
    let listed = call(&fake, "list_groups", json!([])).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed[0]["did"], GROUP);
    assert_eq!(listed[0]["display_name"], "The Group");
}

#[test]
fn list_groups_stops_on_an_error_that_isnt_a_lost_membership() {
    let mut fake = a_group();
    fake.refused.insert(GROUP.into(), "PDS_ERROR");
    fake.pages = vec![json!({"spaces": [{"space": nsid::space_uri(GROUP, nsid::MEMBERS_SPACE)}]})];
    assert_eq!(
        call(&fake, "list_groups", json!([])).unwrap_err().code,
        "PDS_ERROR"
    );
}

#[test]
fn list_groups_lists_only_the_callers_own() {
    let fake = a_group();
    assert_eq!(
        call(&fake, "list_groups", json!([BOB])).unwrap_err().code,
        "BAD_INPUT"
    );
    assert_eq!(
        call(&fake, "list_groups", json!([ALICE])).unwrap(),
        json!([])
    );
    assert_eq!(
        call_as(&fake, "list_groups", json!([]), None)
            .unwrap_err()
            .code,
        "NO_SESSION"
    );
}

#[test]
fn bad_arguments_are_refused() {
    let fake = a_group();
    assert_eq!(
        call(&fake, "is_member", json!([GROUP, "alice"]))
            .unwrap_err()
            .code,
        "BAD_INPUT"
    );
    assert_eq!(
        call(&fake, "can", json!([GROUP, ALICE])).unwrap_err().code,
        "BAD_INPUT"
    );
    assert_eq!(
        call(&fake, "nope", json!([])).unwrap_err().code,
        "UNKNOWN_FUNCTION"
    );
}

#[test]
fn the_surface_parses() {
    happyview_plugin_sdk::declarations::assert_surface_parses(&surface());
}
