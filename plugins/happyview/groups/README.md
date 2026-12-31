# happyview-groups

Library plugin exposing `happyview.groups`: [Atmosphere Groups](https://www.atmospheregroups.org/spec/) (`org.atgrp`) from scripts. It doesn't host groups or index anything. Every call reads the group's host live, as the caller, so a member who's removed loses access at once.

## Lua

```lua
local groups = require("happyview.groups")

local mine = groups.list_groups()               -- the caller's groups, each a card
local card = groups.group("did:plc:abc")        -- card, or nil
local who = groups.resolve("mygroup.example")   -- {did, handle, host}
local avatar = groups.avatar(card.did)          -- {cid, mime_type, size, bytes}, or nil

groups.is_member(card.did, ctx.caller_did)      -- boolean
groups.roles(card.did, ctx.caller_did)          -- {"admin", "member"}
groups.can(card.did, ctx.caller_did, "space:*?manage=create")

local joined = groups.join("mygroup.example", { message = "Hi!" })
if joined.status == "admitted" then
  -- joined.membership is the new membership's {uri, cid}
end
groups.leave("mygroup.example")

local time = require("internal.time")
for _, invite in ipairs(groups.invites()) do  -- the caller's inbox
  groups.join(invite.group, { invite = invite.uri })
end
groups.confirm(card.did, time.to_iso8601(time.now()))
```

## Surface

- `resolve(group)` → `{did, handle?, host?}`. `host` is the group's `#atproto_pds` endpoint.
- `group(group)` → `{did, display_name?, description?, avatar?, website?, join_policy?}`, or nil when the group's `meta` space has neither `about` nor `config`.
- `avatar(group)` → `{cid, mime_type, size, bytes}` for the image `about` names as the group's `avatar`, read from the group's `meta` space as the caller, or nil when there's none. Only PNG, JPEG, GIF, WebP, and AVIF images of up to 1 MiB are read, and the bytes are checked against the CID. `bytes` travels like `happyview.blobs`' `bytes`, so `blobs.put(avatar.bytes, avatar.mime_type)` stores it.
- `list_groups(did?)` → cards. It lists the `org.atgrp.members` spaces on the caller's own PDS, so `did` can only be the caller. A group that has no `membership` record for the caller, or no longer lets them read its `members` space, is left out. A group whose host fails is listed as `{did, unreachable = true}`, and the rest still list. A group whose card can't be read is listed as `{did}`.
- `is_member(group, did)` → boolean. True when the group has a `membership` record for `did`. A `confirmation` alone doesn't count. The group's own DID is always a member.
- `roles(group, did)` → the role keys in `did`'s membership.
- `can(group, did, permission)` → boolean. True when the `permissions` of `did`'s roles, taken together, cover `permission`. The group's own DID can do anything. Per-space `read` and `write` grants live in each space's policy, not here.

- `join(group, options?)` → the host's answer: `{status = "admitted", membership}`, or `{status = "pending", request}` while the group decides. `options` takes `invite`, the AT URI of an invite in the caller's inbox, and `message`, shown to the group with a request. The host admits the caller at once under an `open` join policy or with a valid invite, and refuses with `JoinClosed` when the group is invite-only.
- `leave(group)` → nil. The host deletes the caller's membership.
- `invites()` → `{uri, group, created_at, expires_at?, message?}` for each `org.atgrp.invite` in the caller's `org.atgrp.inbox` space, from every group that wrote one, up to 100. An inbox that doesn't exist holds none. Expired invites are listed too, so compare `expires_at` yourself.
- `confirm(group, created_at)` → `{uri, cid}`. Writes the caller's `org.atgrp.confirmation` (key `self`) into the group's `members` space, creating or replacing it.

`group` can be a DID or a handle.

## Joining and leaving

A group's host accepts these calls only from the caller's own PDS, signed for them with service auth. So `join` and `leave` send them through the caller's PDS, with `atproto-proxy` naming the host's `#atgrp` service. The host's DID is the `did:web` of the `https` address the group's DID document gives for it, and the plugin checks that DID's document names an `#atgrp` service at that address. A host without an `https` address, or whose document doesn't name that service, fails with `NOT_FOUND`, and nothing is sent.

Neither call writes the caller's `org.atgrp.confirmation`, the record in the group's `members` space that apps showing a roster look for. Once the caller is admitted, write it with `confirm`, and delete it when they leave.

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

`invites` needs `space:org.atgrp.inbox` read access to the caller's own inbox, and `confirm` needs `space:org.atgrp.members?authority=*&collection=org.atgrp.confirmation`. `confirm` also needs a script that may write as the caller, such as a procedure, and HappyView 3.0.0-beta.51 or later.

`join` and `leave` also need `rpc:org.atgrp.requestJoin?aud=*` and `rpc:org.atgrp.leaveGroup?aud=*`. Without them, the call fails: HappyView refuses it with `NO_SESSION`, naming the scope it needs, where it knows the session's scopes, and the caller's PDS refuses it otherwise.
