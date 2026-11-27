# Architecture

EasyDroid is a cross-platform-oriented Android emulator stack. The first target
is Windows x86_64, combining QEMU/WHPX as the virtual machine, ANGLE as the
OpenGL ES renderer, a LineageOS guest, and a Rust + Tauri desktop shell. The
accelerator, renderer, and host layer are kept replaceable so additional hosts
can be supported later. An optional proprietary ARM translation layer is
installed separately.

> Status: the shell, plugin runtime, native report analyzer, patch schema and
> in-app component installer are implemented. The QEMU/ANGLE/LineageOS boot
> path is being brought up and is intentionally marked experimental.

## Components

```mermaid
flowchart LR
  subgraph Desktop["Desktop shell · Rust + Tauri"]
    UI["TypeScript UI"]
    HOST["Rust host<br/>config · plugin grants · process control"]
  end

  subgraph Runtime["Runtime"]
    QEMU["QEMU<br/>WHPX (current) / replaceable accelerator"]
    ANGLE["ANGLE<br/>EGL / GLES"]
  end

  subgraph Guest["Guest"]
    IMAGES["LineageOS images<br/>system · vendor · userdata"]
    APPS["Android apps"]
  end

  REPORT["Rust report analyzer"]
  PLUGINS["Plugins (MIT)"]
  LAYER["libhoudini / libndk<br/>proprietary, opt-in"]

  UI -->|IPC| HOST
  HOST --> QEMU
  HOST --> REPORT
  HOST -.-> PLUGINS
  QEMU --> ANGLE
  QEMU --> IMAGES
  IMAGES --> APPS
  HOST -.-> LAYER
```

- **Frontend** (`apps/desktop`): vanilla TypeScript, no UI framework. Tauri 2.
- **Core** (`crates/easydroid-core`): paths, config, QEMU launch spec and
  process control.
- **Plugin host** (`crates/easydroid-plugin`): manifest validation, discovery,
  enable state, staged installation, safe asset resolution.
- **Reports** (`crates/easydroid-reports`): native log/tombstone parsing,
  redaction, classification, Markdown/JSON output.
- **Translation installer** (`crates/easydroid-translation`): hashes, ZIP
  allow-list extraction, staged install and manifest.
- **External artifacts**: QEMU (GPL), ANGLE (BSD-like), LineageOS images, and
  optionally libhoudini/libndk (proprietary, never in this repository).

## Data directory

Everything mutable lives under `%LOCALAPPDATA%\EasyDroid` (override with
`EASYDROID_DATA_DIR`):

```text
config.json          user configuration (camelCase JSON)
images/              system.img, vendor.img, userdata.img, kernel, initrd.img
qemu/                optional portable qemu-system-x86_64.exe
plugins/<id>/        plugin.json + ui/... + state.json in the plugins root
logs/                qemu-<stamp>.log and serial-<stamp>.log
reports/             capture-*.log, report-<stamp>/{report.json,report.md}
translation/         optional houdini/ or libndk/ trees with manifest.json
```

## Emulator launch

`build_launch_spec` validates configuration and emits an argv array (never a
shell string):

- `-accel whpx` (or `tcg` for diagnostics), `-machine q35`, `-cpu max`;
- `-smp`, `-m`, SDL display with `gl=es` when ANGLE is selected;
- `virtio-vga-gl` for the ANGLE path, `virtio-vga` for software;
- `system.img` (required), optional `vendor.img`, `userdata.img`;
- optional `kernel` + `initrd.img` and a default Android boot command line;
- user networking with `hostfwd=tcp:127.0.0.1:<adbPort>-:5555`;
- user-supplied extra arguments appended verbatim.

The guest boot protocol (super partition, AVB, gfxstream) is **not** complete.
The current launch path is a direct-kernel/virtio prototype; see
[`docs/building.md`](building.md) and [`docs/roadmap.md`](roadmap.md).

## Renderer path

ANGLE translates OpenGL ES to Direct3D 11. QEMU links against ANGLE's
`libEGL`/`libGLESv2` and exposes GLES to the guest through virtio-gpu. ANGLE is
built separately (`angle/`) and is not vendored. The webview's WebView2 runtime
is unrelated to ANGLE: WebView2 renders the UI, ANGLE renders the guest.

## Plugin capability flow

1. The host validates `plugin.json` (reverse-DNS id, SemVer, API version,
   safe entry path, known permissions).
2. `plugin_session` returns the entry source, optional sibling `style.css`,
   and a random 48-character token bound to that plugin's permissions.
3. Plugin calls go through `plugin_call(token, command, args)`. Rust looks up
   the token, re-checks the permission for that command, and only then touches
   the emulator or analyzer. Tokens are invalidated per plugin when a new
   session is issued.
4. Plugins share the app webview in this version. Permission checks are real;
   JavaScript isolation is not. The trusted-plugin model is documented in
   [`plugins.md`](plugins.md).

## Error reporting flow

The UI sends pasted text or a file path to `analyze_report`. The host builds
device metadata and calls `easydroid-reports` in-process, then writes
`report.json` and `report.md` into `reports/`. Nothing is uploaded. Redaction
is best effort and is disclosed in the report.

## Security boundaries

- Config and data paths are fixed under the data directory; `open_path`
  canonicalizes and refuses paths outside it.
- Plugin assets are resolved with canonicalization, extension allow-listing,
  and a root-prefix check.
- Installations are staged then swapped; symlinks in plugin trees are rejected.
- QEMU is spawned without a shell, with `CREATE_NO_WINDOW` and log redirection.
- The in-app installer downloads proprietary layers only with explicit consent
  and a pinned SHA-256.
- UAC, Windows features, and drivers are never modified automatically.

## Extension points

- Plugins: local folders with declarative permissions (v1 API).
- Patches: `patches/<id>/{patch.json,patch.patch}` validated against a schema.
- Translation installer: official ZIP/HTTPS + SHA-256, allow-listed files.
- QEMU patch series: `qemu/patches/` (GPL-compatible), applied at build time.

SPDX-License-Identifier: MIT