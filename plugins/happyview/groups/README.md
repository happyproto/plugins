# happyview-groups

Library plugin exposing `happyview.groups`: [Atmosphere Groups](https://www.atmospheregroups.org/spec/) (`org.atgrp`) from scripts. It doesn't host groups or index anything. Every call reads the group's host live, as the caller, so a member who's removed loses access at once.

## Lua

```lua
local groups = require("happyview.groups")

local mine = groups.list_groups()               -- the caller's groups, each a card
local card = groups.group("did:plc:abc")        -- card, or nil
local who = groups.resolve("mygroup.example")   -- {did, handle, host}

groups.is_member(card.did, ctx.caller_did)      -- boolean
groups.roles(card.did, ctx.caller_did)          -- {"admin", "member"}
groups.can(card.did, ctx.caller_did, "space:*?manage=create")
```

## Surface

- `resolve(group)` → `{did, handle?, host?}`. `host` is the group's `#atproto_pds` endpoint.
- `group(group)` → `{did, display_name?, description?, avatar?, website?, join_policy?}`, or nil when the group's `meta` space has neither `about` nor `config`.
- `list_groups(did?)` → cards. It lists the `org.atgrp.members` spaces on the caller's own PDS, so `did` can only be the caller. A group that has no `membership` record for the caller, or no longer lets them read its `members` space, is left out.
- `is_member(group, did)` → boolean. True when the group has a `membership` record for `did`. A `confirmation` alone doesn't count. The group's own DID is always a member.
- `roles(group, did)` → the role keys in `did`'s membership.
- `can(group, did, permission)` → boolean. True when the `permissions` of `did`'s roles, taken together, cover `permission`. The group's own DID can do anything. Per-space `read` and `write` grants live in each space's policy, not here.

`group` can be a DID or a handle.

## Coverage

`can` checks coverage the way the spec asks a host to check a role write: a permission is covered by the member's own permissions after expanding permission sets. Coverage follows the [atproto permission spec](https://atproto.com/specs/permission), using HappyView's `happyview-scopes` matcher:

- A permission asking for several things, such as `space:*?manage=create&manage=delete`, is covered only when each of them is, by one role or several.
- `space:*` covers any one space type, but a grant for one type doesn't cover `space:*`.
- An `rpc:` permission needs its method and audience covered. `aud=*` covers any audience.
- A space authority of `self` means the group.
- `include:org.atgrp.*` sets expand to their permissions, from copies of group-host's sets (MIT) the plugin carries. Another app's set can't be fetched here, so it covers nothing but the same `include:` string.
- Anything that isn't an atproto permission, such as `manage=create`, is covered only by the same string.

## Lexicon

The plugin ships `org.atgrp.declaration`, the record a group publishes in its public repo so apps can find it. On a HappyView that supports plugin lexicons, installing the plugin adds it as an indexed lexicon the plugin owns, and removing the plugin asks whether to keep it. Older versions ignore it.

The plugin's record script indexes a declaration only under the `self` key, the one the spec gives it, and drops one under any other key.

## Sign-in scope

Every read is made as the caller, through a delegation token from their own PDS, so the app's OAuth sign-in must grant both group spaces: `space:org.atgrp.members?authority=*` and `space:org.atgrp.meta?authority=*`. Without the first, the caller's PDS refuses `listSpaces` and membership reads fail. Without the second, cards can't be read.
