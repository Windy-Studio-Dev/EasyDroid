<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="EasyDroid icon" width="180" height="180">
</p>

# EasyDroid

[![CI](https://github.com/Windy-Xiaofei/easydroid/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Windy-Xiaofei/easydroid/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)
[![Platform: cross-platform](https://img.shields.io/badge/platform-cross--platform-4B5563.svg)](#)

EasyDroid is an open-source Android emulator: QEMU provides virtualization,
ANGLE provides OpenGL ES rendering, LineageOS provides the guest system, and
Rust + Tauri provides the desktop UI. **Windows x86_64 is the first target**,
but the host layer, renderer, and UI are kept replaceable rather than tied to a
single platform.

[中文](README.md) · [Docs](docs/README.md) · [Roadmap](docs/roadmap.md) · [Contributing](CONTRIBUTING.md)

> Status: early scaffold. The desktop app, plugin system, native reports, and
> in-app component installer work; the QEMU / ANGLE / LineageOS boot path is
> still in progress. See the [roadmap](docs/roadmap.md).

## Architecture

```mermaid
flowchart LR
  subgraph Desktop["Desktop · Rust + Tauri"]
    UI["TypeScript UI"]
    HOST["Rust host<br/>config · plugin grants · process control"]
  end

  subgraph Runtime["Virtualization and rendering"]
    QEMU["QEMU<br/>WHPX (current) / replaceable accelerator"]
    ANGLE["ANGLE<br/>OpenGL ES → Direct3D 11"]
  end

  subgraph Guest["Android guest"]
    IMAGES["LineageOS images<br/>system · vendor · userdata"]
    APPS["Android apps<br/>x86_64 · ARM needs translation"]
  end

  REPORT["Rust report analyzer<br/>parse · redact · classify"]
  PLUGINS["Plugins<br/>MIT · declared permissions"]
  LAYER["libhoudini / libndk<br/>proprietary · opt-in install"]

  UI -->|Tauri IPC| HOST
  HOST -->|start · stop · logs| QEMU
  HOST -->|invoke| PY
  HOST -.->|load| PLUGINS
  QEMU --> ANGLE
  QEMU --> IMAGES
  IMAGES --> APPS
  HOST -.->|install / detect| LAYER
```

## Components

| Layer | Current implementation | Notes |
| --- | --- | --- |
| Virtualization | QEMU + WHPX | Accelerator abstraction; Windows first |
| Rendering | ANGLE (D3D11) | Exposed to QEMU as EGL/GLES |
| Guest | LineageOS x86_64 | Images built separately, never committed |
| Desktop | Rust + Tauri 2, TypeScript | Dashboard, plugins, reports, settings |
| ARM support | libhoudini / libndk | Proprietary; installer opt-in only |
| Diagnostics | Rust, built in | Log/tombstone parsing, redaction, classification |

## Quick start

Prerequisites: Windows 10/11 x64, Visual Studio Build Tools (Desktop C++ and
Windows SDK), Rust 1.82+, Node.js 20+ with pnpm, WebView2. WHPX requires the
*Windows Hypervisor Platform* feature and firmware virtualization.

```powershell
git clone https://github.com/Windy-Xiaofei/easydroid.git
cd easydroid
pnpm --dir apps/desktop install
cargo check --workspace
cargo test --workspace

pnpm --dir apps/desktop tauri dev
```

QEMU, ANGLE, and LineageOS images are not built by `cargo build`; see
[building](docs/building.md). The UI runs without them and reports missing
components in the environment panel.

## Layout

```text
Cargo.toml               Cargo workspace root ([workspace], no [package])
apps/desktop/src/        TypeScript UI
apps/desktop/src-tauri/  Tauri 2 Rust shell (crate easydroid-desktop)
crates/                  host core, plugin runtime, native reports/installer
patches/                 MIT compatibility patches (no binaries)
qemu/ angle/ system/     QEMU, ANGLE, LineageOS build scaffolding
docs/                    architecture, build, plugins, licensing
```

## Plugins and patches

Plugins are local folders with `plugin.json` and a JavaScript entry point,
using declared permissions. Rust issues a per-plugin token and checks
permissions on every call. See
[`examples/plugins/hello-world`](examples/plugins/hello-world).

`patches/` contains MIT-licensed compatibility fixes. Proprietary libhoudini /
libndk binaries never enter this repository; the in-app Rust installer
downloads them from official sources with explicit consent and a pinned
SHA-256.

## License

- Original EasyDroid source: **MIT**, see [`LICENSE`](LICENSE).
- The **EasyDroid name and logo are not licensed as trademarks**; forks must be
  rebranded. See [`TRADEMARK.md`](TRADEMARK.md).
- QEMU is GPL-2.0-or-later; ANGLE, LineageOS and Tauri keep their own licenses.
  See [`NOTICE`](NOTICE) and [`docs/licensing.md`](docs/licensing.md).
- libhoudini / libndk are proprietary and are never redistributed here.