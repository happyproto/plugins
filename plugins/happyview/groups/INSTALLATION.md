You need HappyView v3 (this plugin's `api_version` is `"2"`) and an interpreter plugin (`happyview-lua`, `happyview-javascript`, or `happyview-typescript`).

## Install it

Paste the plugin's manifest URL into **Settings > Plugins > Add Plugin**, review it, and click **Install Plugin**. There are no secrets to configure. Installing also adds the `org.atgrp.declaration` lexicon, indexed, so group declarations are indexed as they arrive.

## Sign-in scope

Every read is made as the signed-in caller. Add `space:org.atgrp.members?authority=*` and `space:org.atgrp.meta?authority=*` to your app's OAuth scope. Without them, calls fail with `NOT_AUTHORIZED`.

To join and leave groups, also add `rpc:org.atgrp.requestJoin?aud=*` and `rpc:org.atgrp.leaveGroup?aud=*`. Without them, `join` and `leave` fail.

## Check it worked

It shows up on **Settings > Plugins**, and `require("happyview.groups")` in a Lua script (or `import` from `"happyview.groups"` in JavaScript or TypeScript) loads without an error.
