## Unreleased

- **First release.** Ships `happyview.groups`, [Atmosphere Groups](https://www.atmospheregroups.org/spec/) (`org.atgrp`) from scripts, read live from each group's host as the caller. `resolve`, `group`, and `list_groups` find groups and their cards. `is_member`, `roles`, and `can` answer membership and permission questions. `join` and `leave` go through the caller's own PDS to the group's host. Needs a HappyView with the `host_caller_pds_procedure` import and the `caller:proxy` capability.
- **`list_groups` lists past a failing host.** A group whose host fails is listed as `{did, unreachable = true}` instead of failing the whole call. A group whose card can't be read is listed as `{did}`.
