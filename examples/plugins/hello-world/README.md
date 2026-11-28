# Hello EasyDroid plugin

Minimal valid plugin used as a reference and by CI (manifest schema + Rust
plugin tests).

```text
hello-world/
  plugin.json      # manifest, validated against schemas/plugin.schema.json
  ui/main.js       # entry module: export default activate(api)
  ui/style.css     # optional, injected while the plugin is active
```

Install it with **Plugins → Install from folder**, select this directory, then
enable it and press **Run plugin**. It adds a card to the dashboard and calls
`api.invoke("emulator.status")`; the Rust host checks the declared
`emulator_logs` permission and returns the live status.

API surface in this version: `api.pluginId`, `api.permissions`,
`api.apiVersion`, `api.invoke(command, args)`, `api.log(...)`,
`api.notify(message, level)`. Allowed host commands are `app.info`,
`emulator.status`, `emulator.start`, `emulator.stop`, `emulator.logs`, and
`reports.analyze`, each gated by a permission.

Note: plugins share the app webview in this version. Only install plugins you
trust; see [`docs/plugins.md`](../../../docs/plugins.md).

SPDX-License-Identifier: GPL-2.0-or-later