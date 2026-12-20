# Plugins

EasyDroid plugins are local folders that add UI and call a small,
permission-checked host API. This is a **trusted-plugin** model in v1: the Rust
host enforces capabilities, but plugin JavaScript shares the app webview and
could manipulate the DOM. Install only plugins you trust.

## Manifest

`plugin.json`, validated in Rust and by
[`schemas/plugin.schema.json`](../schemas/plugin.schema.json):

```json
{
  "id": "dev.example.hello",
  "name": "Hello",
  "version": "1.0.0",
  "apiVersion": 1,
  "entry": "ui/main.js",
  "description": "Optional text",
  "author": "Optional",
  "homepage": "https://example.com",
  "license": "GPL-3.0-or-later",
  "permissions": ["emulator_logs"]
}
```

Constraints: id is lowercase reverse-DNS (≥2 dot-separated segments, ≤64
characters), version is SemVer, `apiVersion` is `1`, entry is a relative
`.js/.mjs/.cjs` path with no `..`, and permissions must be known. Unknown
top-level fields are preserved; unknown permissions are rejected.

## Permissions

| Permission | Unlocks host commands |
| --- | --- |
| `emulator_control` | `emulator.start`, `emulator.stop` |
| `emulator_logs` | `emulator.status`, `emulator.logs` |
| `reports_create` | `reports.analyze` |
| `storage_read` | reserved for reading plugin-owned assets beyond the entry |
| `network_access` | reserved; not granted by any command yet |

`app.info` needs no permission and returns only the app version, plugin id,
and API version.

## Runtime and tokens

- **Install**: choose a folder in **Plugins → Install from folder**. The host
  validates it, copies at most 64 MiB / 4096 files into
  `<data>/plugins/<id>` through a staging directory, rejects symlinks, and
  swaps atomically; overwrite asks for confirmation.
- **Enable/disable**: persisted in `<data>/plugins/state.json`; newly installed
  plugins are enabled.
- **Run**: `plugin_session(id)` returns a fresh random token, the entry source,
  and an optional sibling `style.css`. Issuing a session invalidates older
  tokens for the same plugin.
- **Call**: every `api.invoke(command, args)` goes through
  `plugin_call(token, command, args)`. Rust looks up the token, re-checks the
  permission for that command, and rejects unknown commands. A plugin cannot
  obtain another plugin's token.

## API

The entry module must `export default function activate(api)` (or
`export function activate(api)`). It may return a cleanup function, which is
called when the plugin is deactivated or replaced.

```js
export default function activate(api) {
  const node = document.createElement("p");
  node.textContent = `Plugin ${api.pluginId}, API v${api.apiVersion}`;
  document.querySelector(".main")?.prepend(node);

  api.log("started");                     // goes to the plugin console
  api.notify("Hello", "info");            // toast in the host UI
  api.invoke("emulator.status").then(console.log);

  return () => node.remove();
}
```

`api` fields: `pluginId`, `permissions`, `apiVersion`, `invoke(command, args)`,
`log(...)`, `notify(message, level)`. Only single-file entries are loaded
(relative imports are not resolved) and text assets are limited to 1 MiB for
the entry / 512 KiB for style. Use a bundled build if you need more.

Allowed commands and return shapes match the Tauri commands in
`apps/desktop/src-tauri/src/commands.rs`: status and logs return the same
camelCase objects the UI uses; `reports.analyze` accepts `logText` or
`logPath` plus optional `meta`.

## Installing and distribution

A plugin is distributable as a folder (or any archive the user unpacks first;
signed bundles are on the roadmap). The example in
[`examples/plugins/hello-world`](../examples/plugins/hello-world) is a working
reference. Plugin code should be GPL-3.0-or-later or a compatible license; the EasyDroid
name/logo policy still applies to plugins that imply endorsement.

## Security limitations and roadmap

- No JavaScript sandbox yet; a cross-plugin DOM/event surface exists.
- Tokens are bearer capabilities scoped per plugin; they are not exposed to
  other plugins by the host, but same-webview plugin code could read DOM data.
- A sandboxed iframe/worker model with a postMessage bridge, signed `.edp`
  bundles, and per-plugin update checks are planned. Track
  [`docs/roadmap.md`](roadmap.md).

When debugging, use **Plugins → Plugin console**. Manifest problems appear
under **Unreadable plugins** with the exact validation error.

SPDX-License-Identifier: GPL-3.0-or-later
