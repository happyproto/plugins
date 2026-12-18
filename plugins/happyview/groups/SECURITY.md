## Reporting a vulnerability

Please report vulnerabilities privately through [GitHub's advisory form](https://github.com/happyproto/plugins/security/advisories/new). Don't open a public issue for a vulnerability.

Only the latest release of this plugin gets fixes.

## What this plugin can do

It declares `atproto:read` and `spaces:read`. It imports `host_atproto_resolve_identity`, `host_atproto_resolve_service`, `host_caller_spaces_list`, and `host_caller_space_get_record`, and nothing else. It writes nothing.

Every space read goes through the caller's own session, so it can read only what the caller could read themselves.

## What's worth reporting

- `is_member`, `roles`, or `can` answering for someone the records don't support.
- Any way to read a group's spaces as someone other than the caller.
