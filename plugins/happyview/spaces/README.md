# happyview-spaces

Library plugin exposing `happyview.spaces`: read and write permissioned
spaces — records, membership and invites. Every export is a thin
translator over SDK host wrappers; the host owns policy enforcement,
LtHash state and commit signing.

## Lua

```lua
local spaces = require("happyview.spaces")

local space = spaces.create({spaceType = "app.example.thing", skey = "s1"})
local info = spaces.info(space.uri)             -- table, or nil if no such space
local page = spaces.query({uri = space.uri, limit = 50})

local h = spaces.get(space.uri)
h:write_record({collection = "app.example.thing", record = {text = "hi"}})
h:add_member({did = "did:plc:abc", access = "write"})
h:update({display_name = "New name"})
h:is_member("did:plc:abc")                      -- boolean
```

## Surface

- `create{spaceType, skey, display_name?, description?, read_policy?, write_policy?, app_access?, config?}` → space
- `accept_invite{token}` → space
- `info(uri)` → space, or nil when this instance doesn't host it
- `query{uri, collection?, limit?, cursor?}` → `{records, cursor}`
- `get(uri)` — an object bound to one space, with thirteen immediate methods:
  `write_record{collection, record}`, `put_record{collection, rkey, record, swap_cid?}`,
  `delete_record{collection, rkey, swap_cid?}` → `true`, `add_member{did, access?, is_delegation?}`,
  `set_member{did, access?, is_delegation?}`, `remove_member{did}` → `true`,
  `update{display_name?, description?, read_policy?, write_policy?, app_access?, config?}` → space,
  `delete()` → `true`, `create_invite{access?, max_uses?, expires_at?}`,
  `members()`, `is_member(did)` → boolean, `access(did)` → string or nil,
  `records{collection?, limit?, cursor?}`

`get` itself never fails — it just remembers the URI. A missing or
unusable URI is `NOT_FOUND` on the first method that needs the space to
exist, except `access`/`is_member`, which return nil/`false` instead; a
malformed URI is `BAD_INPUT`. `info` covers the nil-able lookup `get`
doesn't: check before committing to a space at all.

## Spaces hosted elsewhere

When `info` finds no space here, or spaces are off on this instance, the
record calls act on the space wherever it is hosted, as the caller:

- `query` and `records` list the writers from the space's host, then page
  through each writer's repo in DID order. The space's authority counts as
  a writer even when its host doesn't list it. `collection` is required;
  `limit` defaults to 50 and stops at 100. The cursor is opaque.
- `write_record`, `put_record` and `delete_record` write to the caller's
  own repo through their PDS. They need the caller's OAuth session with a
  `space:` scope that allows the write. `swap_cid` is `BAD_INPUT` there.

Membership, invites, `update` and `delete` act only on spaces hosted here:
on a space hosted elsewhere they're `NOT_FOUND`, and `access`/`is_member`
answer nil/`false`.

`update`'s `display_name`/`description` are patches — omit to leave alone,
`false`/`nil` to clear, a string to set. The policy fields (`read_policy`,
`write_policy`, `app_access`, `config`) are plain replacements: a script
always sends a complete document rather than editing one in place.

Every read (`info`, `query`, `members`, `access`, `records`, `is_member`)
needs no caller, and none check a space's read policy — `spaces:read` sees
every space's members and records regardless of who runs the script.
Every write acts strictly as the calling user, with that user's own
membership and access level, same as the HTTP handlers enforce. A write on
a space migrated to the user's own PDS needs that user's OAuth session;
without one it's `NOT_AUTHORIZED`, not a silent local write that forks the
two copies.

## Errors

- `BAD_INPUT` — a missing/malformed argument or field, naming it; raised
  before any host call, except a `swap_cid` or missing `collection` in a
  space hosted elsewhere.
- `NOT_FOUND` — no space exists at this URI, or no record/invite matched.
- `NOT_AUTHORIZED` — not a member, or lacks the access level needed. In a
  space hosted elsewhere, also when the space's host or the caller's PDS
  refuses the caller, for example without a `space:` scope that allows the
  write.
- `NO_SESSION` — a call on a space hosted elsewhere ran in a script context
  with no calling user's session, or a write ran under a read-only session,
  such as a query's.
- `CONFLICT` — `add_member` on an existing member, or a stale `swap_cid`.
- `PDS_ERROR` — a PDS or space host refused the request with an error
  HappyView doesn't map, or answered with something it couldn't use, such
  as an answer too large to read. That covers a migrated space's PDS, the
  caller's PDS, and the host of a space hosted elsewhere.
- `ACCOUNT_MOVED` — the caller's account moved to another PDS since their
  session began, so a write to a space hosted elsewhere can't go through
  it.
- `FORBIDDEN` — the plugin lacks the capability the call needs.
- `SPACES_DISABLED` — the spaces feature isn't enabled on this instance.
  The record calls on a space hosted elsewhere don't need it.
- `HOST_ERROR` — a database or transport failure inside the host.

## Capabilities

Both `spaces:read` and `spaces:write` are **High tier**, and both apply
wherever the space is hosted. `spaces:read` reaches `info`, `query`,
`members`, `access`, `is_member`, `records`, unfiltered by any hosted
space's own read policy. `spaces:write` reaches everything else,
including `create`, `accept_invite` and every mutating `get(uri)` method.

Imports the fifteen `host_spaces_*` functions (`info`, `query`, `members`,
`access`, `create`, `accept_invite`, `write_record`, `put_record`,
`delete_record`, `add_member`, `set_member`, `remove_member`, `update`,
`delete`, `create_invite`) and five caller imports
(`host_caller_space_list_writers`, `list_records`, `create_record`,
`put_record`, `delete_record`).

## Build

```bash
cargo test -p happyview-spaces
cargo build --release --target wasm32-unknown-unknown -p happyview-spaces
```
