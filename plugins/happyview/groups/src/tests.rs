use std::cell::RefCell;
use std::collections::BTreeMap;

use super::*;
use crate::coverage::{self, Held};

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
    documents: BTreeMap<String, Value>,
    answer: Option<Value>,
    procedures: RefCell<Vec<(String, Value, String)>>,
    writers: Option<Vec<Value>>,
    inbox: BTreeMap<String, Value>,
    puts: RefCell<Vec<(String, String, String, Value)>>,
    blobs: BTreeMap<(String, String, String), BlobData>,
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

    fn space_blob(
        &self,
        space: &str,
        repo: &str,
        cid: &str,
    ) -> Result<Option<BlobData>, PluginError> {
        if let Some(code) = self.refused.get(repo) {
            return Err(PluginError::new(*code, "refused"));
        }
        Ok(self
            .blobs
            .get(&(space.into(), repo.into(), cid.into()))
            .cloned())
    }

    fn space_writers(&self, space: &str, cursor: Option<String>) -> Result<Value, PluginError> {
        assert_eq!(space, nsid::space_uri(ALICE, nsid::INBOX_SPACE));
        let pages = self
            .writers
            .as_ref()
            .ok_or_else(|| PluginError::new("NOT_FOUND", "no such space"))?;
        let index = cursor.map_or(0, |c| c.parse::<usize>().unwrap());
        Ok(pages.get(index).cloned().unwrap_or(json!({"repos": []})))
    }

    fn space_records(
        &self,
        space: &str,
        repo: &str,
        collection: &str,
        _cursor: Option<String>,
    ) -> Result<Value, PluginError> {
        assert_eq!(space, nsid::space_uri(ALICE, nsid::INBOX_SPACE));
        assert_eq!(collection, nsid::INVITE);
        if let Some(code) = self.refused.get(repo) {
            return Err(PluginError::new(*code, "refused"));
        }
        Ok(self
            .inbox
            .get(repo)
            .cloned()
            .unwrap_or(json!({"records": []})))
    }

    fn put_space_record(
        &self,
        space: &str,
        collection: &str,
        rkey: &str,
        record: Value,
    ) -> Result<Value, PluginError> {
        self.puts
            .borrow_mut()
            .push((space.into(), collection.into(), rkey.into(), record));
        Ok(json!({"uri": "at://x", "cid": "c"}))
    }

    fn did_document(&self, did: &str) -> Result<Option<Value>, PluginError> {
        Ok(self.documents.get(did).cloned())
    }

    fn caller_procedure(
        &self,
        method: &str,
        input: Value,
        proxy: &str,
    ) -> Result<Value, PluginError> {
        self.procedures
            .borrow_mut()
            .push((method.into(), input, proxy.into()));
        Ok(self.answer.clone().unwrap_or(Value::Null))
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
    fake.role(
        GROUP,
        "admin",
        &[
            "space:*?manage=create&manage=delete",
            "space:*?manage=update",
        ],
    );
    fake.role(GROUP, "member", &["rpc:org.atgrp.mod.submitReport?aud=*"]);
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

fn with_avatar(avatar: Value) -> Fake {
    let mut fake = a_group();
    fake.put(
        GROUP,
        nsid::META_SPACE,
        nsid::ABOUT,
        "self",
        json!({"displayName": "The Group", "avatar": avatar}),
    );
    fake.blobs.insert(
        (
            nsid::space_uri(GROUP, nsid::META_SPACE),
            GROUP.into(),
            "bafkavatar".into(),
        ),
        BlobData {
            bytes: vec![0x89, b'P', b'N', b'G'],
            mime_type: "image/png".into(),
            size: 4,
        },
    );
    fake
}

#[test]
fn an_avatar_is_read_from_the_meta_space_by_the_cid_about_names() {
    let fake = with_avatar(json!({
        "$type": "blob",
        "ref": {"$link": "bafkavatar"},
        "mimeType": "image/png",
        "size": 4,
    }));
    assert_eq!(
        call(&fake, "avatar", json!([GROUP])).unwrap(),
        json!({
            "cid": "bafkavatar",
            "mime_type": "image/png",
            "size": 4,
            "bytes": {"$bytes": "iVBORw"},
        })
    );
    let legacy = with_avatar(json!({"cid": "bafkavatar", "mimeType": "image/png"}));
    assert_eq!(
        call(&legacy, "avatar", json!([GROUP])).unwrap()["cid"],
        "bafkavatar"
    );
}

#[test]
fn an_avatar_is_nil_without_one_and_refusals_pass_through() {
    assert_eq!(
        call(&a_group(), "avatar", json!([GROUP])).unwrap(),
        Value::Null
    );
    assert_eq!(
        call(&Fake::default(), "avatar", json!([GROUP])).unwrap(),
        Value::Null
    );
    let gone = with_avatar(json!({"ref": {"$link": "bafkgone"}}));
    assert_eq!(call(&gone, "avatar", json!([GROUP])).unwrap(), Value::Null);
    let mut refused = with_avatar(json!({"ref": {"$link": "bafkavatar"}}));
    refused.refused.insert(GROUP.into(), "NOT_AUTHORIZED");
    assert_eq!(
        call(&refused, "avatar", json!([GROUP])).unwrap_err().code,
        "NOT_AUTHORIZED"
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
    assert!(can(ALICE, "rpc:org.atgrp.mod.submitReport?aud=*"));
    assert!(can(ALICE, "space:*?collection=com.atproto.label.record"));
    assert!(!can(ALICE, "space:*?manage=create"));
    assert!(!can(BOB, "rpc:org.atgrp.mod.submitReport?aud=*"));
    assert!(can(GROUP, "space:*?manage=create"));
}

#[test]
fn a_role_with_no_record_grants_nothing() {
    let mut fake = a_group();
    fake.member(GROUP, BOB, &["ghost"]);
    assert_eq!(
        call(&fake, "can", json!([GROUP, BOB, "space:*?manage=create"])).unwrap(),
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
fn list_groups_marks_a_group_whose_host_fails_and_lists_the_rest() {
    let mut fake = a_group();
    fake.refused.insert(OTHER_GROUP.into(), "PDS_ERROR");
    fake.pages = vec![json!({"spaces": [
        {"space": nsid::space_uri(OTHER_GROUP, nsid::MEMBERS_SPACE)},
        {"space": nsid::space_uri(GROUP, nsid::MEMBERS_SPACE)},
    ]})];
    let listed = call(&fake, "list_groups", json!([])).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");
    assert_eq!(listed[0]["display_name"], "The Group");
    assert_eq!(listed[1], json!({"did": OTHER_GROUP, "unreachable": true}));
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

fn held(granted: &[&str]) -> impl Fn(&str) -> bool {
    let group = Did::parse(GROUP).unwrap();
    let granted: Vec<String> = granted.iter().map(|g| g.to_string()).collect();
    move |asked| Held::new(&group, granted.iter().map(String::as_str)).covers(asked)
}

#[test]
fn manage_ops_are_covered_one_by_one() {
    let covers = held(&["space:*?manage=create&manage=delete"]);
    assert!(covers("space:*?manage=create"));
    assert!(covers("space:*?manage=delete&manage=create"));
    assert!(!covers("space:*?manage=update"));
    assert!(!covers("space:*?manage=create&manage=update"));

    let covers = held(&["space:*?manage=create", "space:*?manage=delete"]);
    assert!(covers("space:*?manage=create&manage=delete"));
}

#[test]
fn any_space_type_covers_one_but_not_the_reverse() {
    let covers = held(&["space:*?collection=com.atproto.label.record"]);
    assert!(covers(
        "space:org.atgrp.meta?collection=com.atproto.label.record"
    ));
    assert!(!covers("space:*?collection=org.atgrp.about"));

    let covers = held(&["space:org.atgrp.meta?collection=com.atproto.label.record"]);
    assert!(!covers("space:*?collection=com.atproto.label.record"));
}

#[test]
fn a_self_authority_is_the_group() {
    let covers = held(&["space:org.atgrp.meta?skey=self&collection=org.atgrp.about"]);
    assert!(covers(
        "space:org.atgrp.meta?authority=did:plc:group&skey=self&collection=org.atgrp.about"
    ));
    assert!(!covers(
        "space:org.atgrp.meta?authority=did:plc:other&skey=self&collection=org.atgrp.about"
    ));
    assert!(!covers(
        "space:org.atgrp.meta?authority=*&collection=org.atgrp.about"
    ));
}

#[test]
fn rpc_is_covered_by_its_method_and_audience() {
    let covers = held(&["rpc:org.atgrp.mod.submitReport?aud=*"]);
    assert!(covers("rpc:org.atgrp.mod.submitReport?aud=*"));
    assert!(covers(
        "rpc:org.atgrp.mod.submitReport?aud=did:web:host.example%23atgrp"
    ));
    assert!(!covers("rpc:org.atgrp.mod.submitAppeal?aud=*"));
    assert!(!covers("rpc:org.atgrp.mod.submitReport"));

    let covers = held(&["rpc:org.atgrp.mod.submitReport?aud=did:web:a.example%23atgrp"]);
    assert!(covers(
        "rpc:org.atgrp.mod.submitReport?aud=did:web:a.example%23atgrp"
    ));
    assert!(!covers(
        "rpc:org.atgrp.mod.submitReport?aud=did:web:b.example%23atgrp"
    ));
    assert!(!covers("rpc:org.atgrp.mod.submitReport?aud=*"));
}

#[test]
fn atgrp_permission_sets_are_expanded() {
    let covers = held(&["include:org.atgrp.authManageAdmin"]);
    assert!(covers("include:org.atgrp.authManageAdmin"));
    assert!(covers("include:org.atgrp.authManageBasic"));
    assert!(covers("include:org.atgrp.authManageMembers"));
    assert!(covers("include:org.atgrp.authModerate"));
    assert!(!covers("include:org.atgrp.authParticipate"));
    assert!(covers(
        "space:org.atgrp.members?skey=self&collection=org.atgrp.role&action=create"
    ));
    assert!(covers(
        "rpc:org.atgrp.denyJoinRequest?aud=did:web:host.example%23atgrp"
    ));

    let covers = held(&["include:org.atgrp.authModerate"]);
    assert!(!covers("include:org.atgrp.authManageAdmin"));
    assert!(covers(
        "space:org.atgrp.members?skey=self&collection=org.atgrp.membership&action=delete"
    ));
    assert!(!covers(
        "space:org.atgrp.members?skey=self&collection=org.atgrp.membership&action=create"
    ));
    assert!(!covers("space:*?collection=com.atproto.label.record"));
}

#[test]
fn another_apps_permission_set_is_only_itself() {
    let covers = held(&["include:com.example.authFull"]);
    assert!(covers("include:com.example.authFull"));
    assert!(!covers("include:com.example.authBasic"));
    assert!(!covers("repo:com.example.post"));

    let covers = held(&["include:org.atgrp.authManageAdmin"]);
    assert!(!covers("include:com.example.authFull"));
}

#[test]
fn a_string_that_is_no_permission_needs_the_same_string() {
    let covers = held(&["manage=create", "space:*?manage=create", "foo:*"]);
    assert!(covers("manage=create"));
    assert!(!covers("manage=delete"));
    assert!(covers("foo:*"));
    assert!(!covers("foo:bar"));
    assert!(!covers("atproto"));
    assert!(!covers("transition:generic"));
    assert!(!covers("repo"));
}

#[test]
fn every_bundled_set_expands_and_round_trips() {
    for (nsid, lexicon) in coverage::SETS {
        let set = coverage::permission_set(lexicon).unwrap();
        assert!(!set.permissions.is_empty(), "{nsid}");
        let include = format!("include:{nsid}");
        let granted = coverage::expand(&Did::parse(GROUP).unwrap(), &include).unwrap();
        assert_eq!(granted.len(), set.permissions.len(), "{nsid}");
        assert!(held(&[&include])(&include), "{nsid}");
        for permission in &granted {
            assert!(held(&[permission])(permission), "{permission}");
        }
    }
}

fn declared(action: RecordAction, rkey: &str) -> RecordDecision {
    let record = (action != RecordAction::Delete).then(|| json!({"$type": nsid::DECLARATION}));
    declaration(&RecordScriptEvent {
        action,
        uri: format!("at://{GROUP}/{}/{rkey}", nsid::DECLARATION),
        did: GROUP.into(),
        collection: nsid::DECLARATION.into(),
        rkey: rkey.into(),
        record,
    })
    .unwrap()
}

#[test]
fn a_declaration_is_indexed_only_under_self() {
    for action in [RecordAction::Create, RecordAction::Update] {
        assert_eq!(declared(action, "self"), RecordDecision::Proceed);
        assert_eq!(declared(action, "3lxyz"), RecordDecision::Skip);
    }
    assert_eq!(
        declared(RecordAction::Delete, "self"),
        RecordDecision::Proceed
    );
    assert_eq!(
        declared(RecordAction::Delete, "3lxyz"),
        RecordDecision::Proceed
    );
}

#[test]
fn the_manifest_scripts_only_the_declaration_it_ships() {
    let manifest: Value = serde_json::from_str(include_str!("../manifest.json")).unwrap();
    assert_eq!(manifest["record_scripts"], json!([nsid::DECLARATION]));
    assert!(manifest["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("record_scripts:shipped")));
    let shipped = manifest["lexicons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|lexicon| lexicon["id"] == nsid::DECLARATION)
        .unwrap();
    assert_eq!(shipped["defs"]["main"]["type"], "record");
    assert_eq!(
        shipped["defs"]["main"]["key"],
        format!("literal:{}", nsid::SELF_KEY)
    );
}

const HOST: &str = "https://groups.example";
const HOST_DID: &str = "did:web:groups.example";

/// A group whose host's `did:web` document names its `#atgrp` service.
fn a_hosted_group() -> Fake {
    let mut fake = Fake::default();
    fake.hosts.insert(GROUP.into(), HOST.into());
    fake.documents.insert(
        HOST_DID.into(),
        json!({"id": HOST_DID, "service": [
            {"id": "#atproto_pds", "type": "AtprotoPersonalDataServer", "serviceEndpoint": HOST},
            {"id": "#atgrp", "type": "AtgrpHost", "serviceEndpoint": format!("{HOST}/")}
        ]}),
    );
    fake
}

#[test]
fn joining_asks_the_groups_host_through_the_callers_pds() {
    let mut fake = a_hosted_group();
    fake.answer =
        Some(json!({"status": "pending", "request": {"createdAt": "2026-12-01T00:00:00Z"}}));

    let answer = call(&fake, "join", json!([GROUP, {"message": "hi"}])).unwrap();
    assert_eq!(answer["status"], "pending");
    assert_eq!(
        fake.procedures.take(),
        [(
            nsid::REQUEST_JOIN.to_string(),
            json!({"group": GROUP, "message": "hi"}),
            format!("{HOST_DID}#atgrp"),
        )]
    );

    let invite = "at://did:plc:group/org.atgrp.invite/1";
    call(&fake, "join", json!([GROUP, {"invite": invite}])).unwrap();
    call(&fake, "join", json!([GROUP, []])).unwrap();
    call(&fake, "join", json!([GROUP])).unwrap();
    let inputs: Vec<Value> = fake
        .procedures
        .take()
        .into_iter()
        .map(|(_, input, _)| input)
        .collect();
    assert_eq!(
        inputs,
        [
            json!({"group": GROUP, "invite": invite}),
            json!({"group": GROUP}),
            json!({"group": GROUP}),
        ]
    );
}

#[test]
fn leaving_asks_the_groups_host_through_the_callers_pds() {
    let mut fake = a_hosted_group();
    fake.identities.insert(
        "group.example".into(),
        (GROUP.into(), Some("group.example".into())),
    );

    assert_eq!(
        call(&fake, "leave", json!(["group.example"])).unwrap(),
        Value::Null
    );
    assert_eq!(
        fake.procedures.take(),
        [(
            nsid::LEAVE_GROUP.to_string(),
            json!({"group": GROUP}),
            format!("{HOST_DID}#atgrp"),
        )]
    );
}

#[test]
fn join_options_must_be_strings_in_a_table() {
    let fake = a_hosted_group();
    for args in [
        json!([GROUP, "hi"]),
        json!([GROUP, {"message": 1}]),
        json!([GROUP, {"invite": true}]),
        json!([]),
    ] {
        let err = call(&fake, "join", args.clone()).unwrap_err();
        assert_eq!(err.code, "BAD_INPUT", "{args}");
    }
    assert!(fake.procedures.take().is_empty());
}

/// Nothing is sent unless the host's `did:web` names an `#atgrp` service at
/// the host itself.
#[test]
fn a_host_that_names_no_groups_service_there_is_not_called() {
    let mut no_host = a_hosted_group();
    no_host.hosts.clear();

    let mut no_document = a_hosted_group();
    no_document.documents.clear();

    let mut no_service = a_hosted_group();
    no_service.documents.insert(
        HOST_DID.into(),
        json!({"id": HOST_DID, "service": [
            {"id": "#atproto_pds", "type": "AtprotoPersonalDataServer", "serviceEndpoint": HOST}
        ]}),
    );

    let mut elsewhere = a_hosted_group();
    elsewhere.documents.insert(
        HOST_DID.into(),
        json!({"id": HOST_DID, "service": [
            {"id": "#atgrp", "type": "AtgrpHost", "serviceEndpoint": "https://elsewhere.example"}
        ]}),
    );

    let mut with_path = a_hosted_group();
    with_path.hosts.insert(GROUP.into(), format!("{HOST}/host"));

    let mut plain_http = a_hosted_group();
    plain_http
        .hosts
        .insert(GROUP.into(), "http://groups.example".into());
    plain_http.documents.insert(
        HOST_DID.into(),
        json!({"id": HOST_DID, "service": [
            {"id": "#atgrp", "type": "AtgrpHost", "serviceEndpoint": "http://groups.example"}
        ]}),
    );

    for fake in [
        no_host,
        no_document,
        no_service,
        elsewhere,
        with_path,
        plain_http,
    ] {
        let err = call(&fake, "join", json!([GROUP])).unwrap_err();
        assert_eq!(err.code, "NOT_FOUND", "{}", err.message);
        let err = call(&fake, "leave", json!([GROUP])).unwrap_err();
        assert_eq!(err.code, "NOT_FOUND", "{}", err.message);
        assert!(fake.procedures.take().is_empty());
    }
}

#[test]
fn a_hosts_did_web_names_its_address() {
    assert_eq!(
        groups::web_did("https://groups.example").as_deref(),
        Some("did:web:groups.example")
    );
    assert_eq!(
        groups::web_did("https://groups.example/").as_deref(),
        Some("did:web:groups.example")
    );
    assert_eq!(
        groups::web_did("https://localhost:2600").as_deref(),
        Some("did:web:localhost%3A2600")
    );
    for origin in [
        "http://groups.example",
        "http://localhost:2600",
        "HTTPS://groups.example",
        "wss://groups.example",
        "groups.example",
        "https://",
        "https://groups.example/path",
        "https://user@groups.example",
        "ftp://groups.example",
    ] {
        assert_eq!(groups::web_did(origin), None, "{origin}");
    }
}

#[test]
fn invites_lists_each_groups_invites_in_the_callers_inbox() {
    let mut fake = Fake::default();
    let removed = "did:plc:removed";
    fake.writers = Some(vec![
        json!({"repos": [
            {"$type": "com.atproto.space.defs#repoWrite", "repo": GROUP},
            {"$type": "com.atproto.space.defs#repoRemoved", "repo": removed},
        ], "cursor": "1"}),
        json!({"repos": [
            {"$type": "com.atproto.space.defs#repoWrite", "repo": ALICE},
            {"$type": "com.atproto.space.defs#repoWrite", "repo": OTHER_GROUP},
        ]}),
    ]);
    fake.inbox.insert(
        GROUP.into(),
        json!({"records": [
            {"uri": "at://group/invite/1", "value": {
                "createdAt": "2026-12-20T00:00:00Z",
                "expiresAt": "2027-01-20T00:00:00Z",
                "message": "Join us"
            }},
            {"uri": "at://group/invite/2", "value": {}},
        ]}),
    );
    fake.inbox.insert(
        OTHER_GROUP.into(),
        json!({"records": [
            {"uri": "at://other/invite/1", "value": {"createdAt": "2026-12-21T00:00:00Z"}},
        ]}),
    );
    fake.inbox.insert(
        removed.into(),
        json!({"records": [{"uri": "x", "value": {"createdAt": "y"}}]}),
    );
    assert_eq!(
        call(&fake, "invites", json!([])).unwrap(),
        json!([
            {
                "uri": "at://group/invite/1",
                "group": GROUP,
                "created_at": "2026-12-20T00:00:00Z",
                "expires_at": "2027-01-20T00:00:00Z",
                "message": "Join us"
            },
            {"uri": "at://other/invite/1", "group": OTHER_GROUP, "created_at": "2026-12-21T00:00:00Z"},
        ])
    );
}

#[test]
fn invites_is_empty_without_an_inbox_and_needs_a_caller() {
    let fake = Fake::default();
    assert_eq!(call(&fake, "invites", json!([])).unwrap(), json!([]));
    assert_eq!(
        call_as(&fake, "invites", json!([]), None).unwrap_err().code,
        "NO_SESSION"
    );
}

#[test]
fn confirm_writes_the_callers_confirmation_in_the_groups_members_space() {
    let fake = Fake::default();
    call(&fake, "confirm", json!([GROUP, "2026-12-27T00:00:00Z"])).unwrap();
    assert_eq!(
        fake.puts.borrow().as_slice(),
        &[(
            nsid::space_uri(GROUP, nsid::MEMBERS_SPACE),
            nsid::CONFIRMATION.to_string(),
            nsid::SELF_KEY.to_string(),
            json!({"$type": nsid::CONFIRMATION, "createdAt": "2026-12-27T00:00:00Z"}),
        )]
    );
    assert_eq!(
        call(&fake, "confirm", json!([GROUP])).unwrap_err().code,
        "BAD_INPUT"
    );
}
