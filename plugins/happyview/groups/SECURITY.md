## Reporting a vulnerability

Please report vulnerabilities privately through [GitHub's advisory form](https://github.com/happyproto/plugins/security/advisories/new). Don't open a public issue for a vulnerability.

Only the latest release of this plugin gets fixes.

## What this plugin can do

It declares `atproto:read`, `spaces:read`, `caller:proxy`, and `record_scripts:shipped`. It imports `host_atproto_resolve_identity`, `host_atproto_resolve_service`, `host_atproto_resolve_did_doc`, `host_caller_spaces_list`, `host_caller_space_get_record`, and `host_caller_pds_procedure`, and nothing else. It writes nothing itself. Its record script runs only on `org.atgrp.declaration`, the lexicon it ships, and only keeps or drops a record.

Every space read goes through the caller's own session, so it can read only what the caller could read themselves. `caller:proxy` is used for two methods only, `org.atgrp.requestJoin` and `org.atgrp.leaveGroup`, sent through the caller's own PDS to the group's host.

## What's worth reporting

- `is_member`, `roles`, or `can` answering for someone the records don't support.
- Any way to read a group's spaces as someone other than the caller.
- Any way to make `join` or `leave` call a method other than those two, or reach a service other than the group's host.
