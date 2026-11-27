# EasyDroid

[![CI](https://github.com/Windy-Xiaofei/easydroid/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Windy-Xiaofei/easydroid/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)
[![Platform: Windows x64](https://img.shields.io/badge/platform-Windows%20x64-0078D4.svg)](#)

An open-source Android emulator for **Windows on x86_64**, built around QEMU
with WHPX acceleration and ANGLE as the GLES renderer, with LineageOS system
images and a Rust + Tauri desktop frontend.

> **Project status: early scaffold.** The repository currently contains the
> application shell, the plugin runtime, the crash-report analyzer, the patch
> pipeline and CI scaffolding. The QEMU/ANGLE/LineageOS integration is being
> brought up incrementally; see [docs/roadmap.md](docs/roadmap.md).

[中文说明](README.zh-CN.md) · [Architecture](docs/architecture.md) · [Building](docs/building.md) · [Plugins](docs/plugins.md) · [Roadmap](docs/roadmap.md)

## What it is

| Layer | Choice |
| --- | --- |
| Virtualization | QEMU (`qemu-system-x86_64`) with the WHPX accelerator |
| Rendering | ANGLE (OpenGL ES over Direct3D 11), exposed to QEMU as EGL/GLES |
| Guest system | LineageOS built for a custom x86_64 emulator target |
| Frontend | Rust + Tauri 2, vanilla TypeScript UI |
| ARM compatibility | libhoudini or libndk translation layer, installed separately |
| Error reports | Python analyzer (`easydroid-reports`) with redaction + classification |
| CI/CD | GitHub Actions (lint/test, Windows installer, separate QEMU/LineageOS pipelines) |

```text
+----------------------------- Tauri app (Rust) ------------------------------+
|  UI (TypeScript)         Plugin runtime        Emulator controller           |
|  dashboard / plugins     manifests, tokens,    QEMU args, process, logs      |
|  reports / settings      permission grants                                   |
+----------------+------------------+-----------------------------+------------+
                 |                  |                             |
        Python sidecar       plugin packages               qemu-system-x86_64
   (parse, redact, classify)  (MIT, user-installed)     + WHPX + ANGLE (EGL/GLES)
                                                             |
                                                    LineageOS system images
```

## Repository layout

```text
Cargo.toml               Cargo workspace root (has [workspace], no [package])
apps/desktop/src/        TypeScript UI (Vite)
apps/desktop/src-tauri/  Tauri 2 Rust shell (package easydroid-desktop)
crates/easydroid-core/   config, paths, QEMU launch spec, process control, reports
crates/easydroid-plugin/ plugin manifest, validation, discovery, install
python/                  crash/log reporter (stdlib only, MIT)
patches/                 MIT-licensed compatibility patches + schemas (no binaries)
installer/windows/       Inno Setup packaging + opt-in translation-layer downloader
qemu/                    QEMU patch series and Windows/WHPX build scripts
angle/                   ANGLE build notes and scripts (external source)
system/                  LineageOS local manifest, device overlay, build pipeline
docs/                    architecture, licensing, plugin API, error reporting, etc.
schemas/                 JSON Schemas for plugin manifests, patches, reports
```

The root manifest is workspace-only: it declares members and shared
dependencies. The Tauri app crate is `apps/desktop/src-tauri`; `cargo build`
from the root builds all three members. See
[`apps/desktop/README.md`](apps/desktop/README.md) for the desktop layout.

## Quick start (development)

Prerequisites: Windows 10/11 x64, Visual Studio Build Tools with the Desktop C++
workload and Windows SDK, Rust 1.82+, Node.js 20+ and pnpm, Python 3.9+,
WebView2. WHPX requires the *Windows Hypervisor Platform* Windows feature and
virtualization enabled in firmware.

```powershell
git clone https://github.com/Windy-Xiaofei/easydroid.git
cd easydroid
pnpm --dir apps/desktop install
cargo test --workspace
python -m unittest discover -s python/tests -v

# run the desktop app (frontend dev server + Tauri)
pnpm --dir apps/desktop tauri dev
```

The QEMU binary and LineageOS images are not built by `cargo build`; see
[docs/building.md](docs/building.md). Without them the UI still runs, and the
environment panel reports exactly what is missing.

## Plugins

The frontend ships a plugin runtime:

- plugin = a folder with `plugin.json` (manifest) and a JavaScript entry point;
- declarative permissions (`emulator.control`, `emulator.logs`,
  `reports.create`, `storage.read`, `network.access`);
- the Rust side issues a per-plugin token and enforces permissions on every
  plugin call; plugins never receive another plugin's token;
- install from a local folder, enable/disable, persisted state.

See [docs/plugins.md](docs/plugins.md) and the JSON Schema in
[schemas/plugin.schema.json](schemas/plugin.schema.json).

## Compatibility patches

`patches/` holds MIT-licensed patches that fix applications which do not run
under the translation layer (for example properties, wrappers, or shims). Each
patch has metadata describing the app, the translation layer and the source.
The repository never contains libhoudini, libndk, or any extracted proprietary
binary. See [patches/README.md](patches/README.md).

The installer is where ARM support is set up: the user explicitly opts in, the
installer shows the third-party license, downloads the layer from official
sources, verifies a pinned SHA-256, and records a manifest. See
[installer/README.md](installer/README.md).

## Licensing and branding

- Source code authored for EasyDroid: **MIT** (standard MIT text in
  [`LICENSE`](LICENSE)).
- The **EasyDroid name and logo are not licensed as trademarks**; forks must
  be rebranded. See [TRADEMARK.md](TRADEMARK.md).
- QEMU is GPL-2.0-or-later; distributed emulator binaries must comply with the
  GPL, including source availability. ANGLE, LineageOS and Tauri keep their own
  licenses. See [NOTICE](NOTICE) and [docs/licensing.md](docs/licensing.md).
- libhoudini/libndk are proprietary and are never redistributed by this
  project.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: see
[SECURITY.md](SECURITY.md). By contributing you agree your code is licensed
under MIT (patches derived from GPL components are published under the
compatible GPL terms described in docs/licensing.md).