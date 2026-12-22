You need HappyView v3 (this plugin's `api_version` is `"2"`) and an interpreter plugin (`happyview-lua`, `happyview-javascript` or `happyview-typescript`). Without one, no scripts run and nothing can call this library.

Installing takes one manifest URL. HappyView fetches the `.wasm` from the same place.

```
https://github.com/happyproto/plugins/releases/download/happyview-spaces-v1.0.0/manifest.json
```

That's 1.0.0, the latest release as I write this. Newer ones are on the [releases page](https://github.com/happyproto/plugins/releases).

## Install it

Pick one:

1. **Dashboard.** Go to **Settings > Plugins > Add Plugin**, paste the manifest URL, review it and click **Install Plugin**.
2. **Environment.** Set `PLUGIN_URLS` to `id|url`, optionally with `|sha256:<hash>` on the end. Separate multiple plugins with commas:
   ```
   PLUGIN_URLS=happyview-spaces|https://github.com/happyproto/plugins/releases/download/happyview-spaces-v1.0.0/manifest.json
   ```
3. **Filesystem.** Put `manifest.json` and `happyview-spaces.wasm` in a directory under `./plugins/`.

There are no secrets to configure. The record calls on a space hosted somewhere else work as installed. Spaces hosted on this instance are experimental and off by default: turn on the `feature.spaces_enabled` instance setting (dashboard **Settings**, or the admin API) to use them. Until you do, every call on them fails with `SPACES_DISABLED`.

## Check it worked

It shows up on **Settings > Plugins**, and `require("happyview.spaces")` in a Lua script (or `import` from `"happyview.spaces"` in JavaScript or TypeScript) loads without an error.
