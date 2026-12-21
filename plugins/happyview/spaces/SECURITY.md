## Reporting a vulnerability

Please report vulnerabilities privately through [GitHub's advisory form](https://github.com/happyproto/plugins/security/advisories/new). Don't open a public issue for a vulnerability.

Only the latest release of this plugin gets fixes.

## What this plugin can do

It declares `spaces:read`, `spaces:write`, and `spaces:write:remote`, all **High tier**. `spaces:read` reads every hosted space's members and records, without checking the space's own read policy, so treat it as instance-wide read access to spaces. In a space hosted elsewhere, it reads records as the calling user. `spaces:write` creates spaces, accepts invites, and makes every mutating call on a space hosted here, always as the calling user with that user's own membership and access level. `spaces:write:remote` writes records into the calling user's own repo in a space hosted elsewhere, through their PDS.

It imports the fifteen `host_spaces_*` functions and `host_caller_space_list_writers`, `host_caller_space_list_records`, `host_caller_space_create_record`, `host_caller_space_put_record`, and `host_caller_space_delete_record`. The loader refuses a module whose imports need more than it declares.

The plugin runs sandboxed in WASM with no filesystem access, and it only talks to HappyView through the host functions it imports. Policy enforcement, LtHash state and commit signing all stay in HappyView.

## What's worth reporting

- A write that succeeds without the caller having the membership or access level it needs.
- A write to a PDS-hosted space that lands locally instead of failing without the user's session.
- Any way to act on a space as a different user.
- A write to a space hosted elsewhere that lands anywhere but the calling user's own repo.
