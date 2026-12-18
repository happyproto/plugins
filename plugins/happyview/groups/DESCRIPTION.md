Lets scripts work with [Atmosphere Groups](https://www.atmospheregroups.org/spec/): the groups a signed-in user is in, a group's card, and whether someone is a member, which roles they hold, and what those roles let them do.

It reads each group's host live, as the caller, and never caches or indexes. Removing someone from a group takes effect on their next call.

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

`atproto:read`, to resolve a group's handle and host, and `spaces:read`, to read the caller's spaces and the group's `meta` and `members` spaces as the caller.
