Lets scripts work with [Atmosphere Groups](https://www.atmospheregroups.org/spec/): the groups a signed-in user is in, a group's card, and whether someone is a member, which roles they hold, and what those roles let them do. It can also join and leave a group as the user, list the invites in their inbox, and confirm a membership.

It reads each group's host live, as the caller, and never caches what it reads. Removing someone from a group takes effect on their next call. The one thing it indexes is group declarations, so apps can find groups.

## Usage

```lua
local groups = require("happyview.groups")

for _, group in ipairs(groups.list_groups()) do
  if groups.can(group.did, ctx.caller_did, "space:*?manage=create") then
    -- ...
  end
end
```

## Capabilities

`atproto:read`, to resolve a group's handle, host, and the host's DID document, `spaces:read`, to read the caller's spaces, their inbox, and the group's `meta` and `members` spaces as the caller, `spaces:write`, to write the caller's confirmation in a group's `members` space, `caller:proxy`, to join and leave a group through the caller's own PDS, and `record_scripts:shipped`, to check each declaration before it's indexed.
