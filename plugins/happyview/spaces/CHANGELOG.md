## Unreleased

- **Spaces on other hosts.** A space this instance doesn't host is no longer `NOT_FOUND` for its records. `query`, `records`, `write_record`, `put_record`, and `delete_record` reach it as the caller: reads go to the space's host across every writer's repo, and writes go into the caller's own repo through their PDS. `collection` is required for those reads, and `swap_cid` isn't supported there. Membership, invites, and settings stay with spaces hosted here. Declares the new `spaces:write:remote` capability, so updating asks the operator for consent again. Needs a HappyView with the `host_caller_space_*` write imports.

## [1.0.0 (2026-10-07)](https://github.com/happyproto/plugins/releases/tag/happyview-spaces-v1.0.0)

- **First release on HappyView v3's plugin API.** Ships `happyview.spaces` as a standalone library plugin: `create`, `accept_invite`, `info` and `query` at the top level, plus a `get(uri)` handle for a space's records, members, invites and settings.
