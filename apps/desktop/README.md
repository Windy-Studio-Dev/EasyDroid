# Desktop application

The EasyDroid desktop app is a standard Tauri 2 layout:

```text
apps/desktop/
  src/                     TypeScript UI (vanilla, Vite)
    main.ts                pages, routing, polling, event wiring
    api.ts                 typed invoke() wrappers
    types.ts               shared IPC types
    plugin-host.ts         loads plugin entry modules with a capability token
    styles.css             UI theme
  src-tauri/               Rust shell (Cargo package "easydroid-desktop")
    src/lib.rs             Tauri builder, managed state, command registration
    src/state.rs           paths/config/emulator/plugin grants
    src/commands.rs        app_info, emulator, plugins, reports, open_path
    tauri.conf.json        bundle, window, CSP, NSIS settings
    capabilities/          Tauri capability set (core + dialog)
    icons/                 app icons incl. easydroid.svg master artwork
  index.html
  package.json
  pnpm-lock.yaml
  vite.config.ts
  tsconfig.json
```

The crate is a workspace member declared by the repository-root `Cargo.toml`
(which contains `[workspace]`, not `[package]`).

## Commands

```powershell
# from the repository root
pnpm --dir apps/desktop install
pnpm --dir apps/desktop tauri dev
pnpm --dir apps/desktop build
cargo build -p easydroid-desktop
```

## Adding a command

1. Add a `#[tauri::command] pub fn ...` in `src-tauri/src/commands.rs`.
2. Register it in the `generate_handler!` list in `src-tauri/src/lib.rs`.
3. Add a typed wrapper in `src/api.ts` and use it from `src/main.ts`.
4. If a plugin may call it, add an explicit arm and permission check in
   `plugin_call`, then document it in `docs/plugins.md`.

The frontend `dist/` is generated and ignored by git; build it before
`cargo check`/`tauri build` so `tauri.conf.json`'s `frontendDist` exists.

SPDX-License-Identifier: GPL-2.0-or-later