<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="EasyDroid icon" width="180" height="180">
</p>

# EasyDroid

[![CI](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Platform: Windows x86_64](https://img.shields.io/badge/platform-Windows%20x86__64-4B5563.svg)](#)

An open-source Android emulator: QEMU for virtualization (crosvm as the planned
successor), ANGLE for OpenGL ES rendering, AOSP 12 as the guest, the device
shown directly in the emulator's **own window**, and a MuMu-style key-mapping
overlay. The adb channel can be switched on or off; with adb off, input is
injected through QEMU's QMP monitor.

[中文](README.md) · [Docs](docs/README.md) · [Roadmap](docs/roadmap.md) · [Contributing](CONTRIBUTING.md)

> **Status: AOSP 12 images released, boot path under bring-up.** The desktop
> app, plugins, crash reports, key mapping and installer work; AOSP 12 system
> images (both libndk and libhoudini translation layers) have been built and
> published — see [Getting the images](#getting-the-images) and the
> [roadmap](docs/roadmap.md).

## Quick start

```powershell
git clone https://github.com/Windy-Xiaofei/EasyDroid.git
cd easydroid
pnpm --dir apps/desktop install
pnpm --dir apps/desktop tauri dev
```

On first launch the app downloads the Android Emulator, the system images and
the ARM translation layer by itself — nothing to configure by hand. Requires
Windows 10/11 x64, WebView2, and the *Windows Hypervisor Platform* feature
enabled with firmware virtualization.

Build only, without running:

```powershell
cargo test --workspace
pnpm --dir apps/desktop build
```

## Getting the images

The AOSP 12 guest images (with ARM translation layers) are built from the
WindyAOSP device tree and published at:

> **WindyAOSP image repository**: <https://github.com/Windy-Studio-Dev/WindyAOSP/releases>

- `EasyDroid-aosp12-libndk.tar.xz` — libndk (Google) translation-layer image;
- `EasyDroid-aosp12-houdini.tar.xz` — libhoudini (Intel) translation-layer image;
- `SHA256SUMS` — hash list to verify alongside the tarballs above.

Images are built and packaged by
[WindyAOSP](https://github.com/Windy-Studio-Dev/WindyAOSP) (the standalone AOSP
device-tree repository); the EasyDroid repository itself carries no system image
binaries. The translation layers (libndk / libhoudini) are proprietary: you
supply an archive when building, see
[`docs/translation-layer.md`](docs/translation-layer.md).

## Features

| Area | Implementation |
| --- | --- |
| Virtualization | QEMU + WHPX (crosvm + WHPX in research) |
| Rendering | ANGLE (OpenGL ES → Direct3D 11) |
| Display | emulator window, resizable |
| Key mapping | global hooks; injected via `adb shell input` when adb is on, via the QEMU QMP monitor when off; the overlay only draws |
| Plugins | local folders + declared permissions, token checked per call |
| Crash reports | log/tombstone parsing, redaction, classification |
| UI | Rust + Tauri 2, TypeScript, light/dark and zh/en |

### Key mapping

Bindings are edited on a floating panel attached to the emulator window, the
same way MuMu does it:

- right-click the overlay for the palette, pick a type, drag to place;
- tap, rapid tap, swipe, d-pad, aim, view move, fire, right-click walk, skill
  cast, scroll, zoom, observe, left/right stick, system key;
- multiple schemes (create, duplicate, rename, delete) with hint opacity and
  sensitivity;
- at runtime global low-level hooks capture keys and inject them, while the
  overlay is fully click-through and never blocks play.

## Layout

```text
apps/desktop/src/        TypeScript UI (i18n, theme, key-mapping editor)
apps/desktop/src-tauri/  Tauri 2 Rust shell
crates/                  host core, plugin runtime, reports, component installer
qemu/ angle/ system/     QEMU, ANGLE, LineageOS build scaffolding
docs/                    architecture, build, plugins, licensing
```

The AOSP device tree and image build artifacts live in the separate
[WindyAOSP](https://github.com/Windy-Studio-Dev/WindyAOSP) repository. The
crosvm backend is currently experimental, outside this repository (see the
[roadmap](docs/roadmap.md)).

## Data directory

Defaults to `%LOCALAPPDATA%\EasyDroid`. Images are large, so
**Settings → Storage → Move data folder** can relocate everything to another
disk, leaving only a small pointer file behind. `EASYDROID_DATA_DIR` overrides
it as well.

## License

- EasyDroid first-party source (app, UI, Rust crates, scripts, docs):
  **GPL-3.0-or-later**, see [`LICENSE`](LICENSE) and
  [`LICENSES/GPL-3.0-or-later.txt`](LICENSES/GPL-3.0-or-later.txt). Releases
  previously published under MIT remain available under their original terms.
- **`qemu/` and its patches stay GPL-2.0-or-later**: QEMU patches are derivative
  works of QEMU and must remain GPL; any build that ships QEMU keeps the
  corresponding-source obligation
  ([`LICENSES/SOURCE-OFFER.txt`](LICENSES/SOURCE-OFFER.txt)).
- **First-party logo and icon artwork** (`easydroid.svg/.png` and the app icons
  derived from them): **CC BY-SA 4.0**, see [`BRAND-ASSETS.md`](BRAND-ASSETS.md)
  and [`LICENSES/CC-BY-SA-4.0.txt`](LICENSES/CC-BY-SA-4.0.txt). CC licenses do
  not grant trademark rights; use of the EasyDroid name/logo as marks is
  covered by [`TRADEMARK.md`](TRADEMARK.md).
- Third-party components (QEMU, crosvm, ANGLE, AOSP, Tauri, …) keep their
  own licenses. See [`LICENSES/THIRD-PARTY-NOTICES.md`](LICENSES/THIRD-PARTY-NOTICES.md)
  and [`docs/licensing.md`](docs/licensing.md).
- libhoudini / libndk are proprietary and never redistributed here.

## Acknowledgements

EasyDroid stands on the shoulders of many open-source projects. Thanks to their
authors and maintainers:

- **[QEMU](https://www.qemu.org/)** — the current virtualization backend; much of
  this project builds on it.
- **[crosvm](https://crosvm.dev/)** — the BSD-3-Clause virtualization backend
  being researched as QEMU's long-term replacement.
- **[Google Android Emulator](https://developer.android.com/studio/run/emulator)** —
  its QEMU fork is currently the only implementation that boots these images
  under WHPX.
- **[QEMU QMP](https://www.qemu.org/docs/master/interop/qemu-qmp-ref.html)** — with
  adb off, keys and touches are injected into the virtual keyboard/tablet via the
  monitor's `input-send-event`.
- **[ANGLE](https://github.com/google/angle)** — translates OpenGL ES to Direct3D.
- **[LineageOS](https://lineageos.org/)** and **[AOSP](https://source.android.com/)** —
  the guest system.
- **[Tauri](https://tauri.app/)** — a Rust desktop app without shipping a browser.
- **[Tailwind CSS](https://tailwindcss.com/)** and **[Lucide](https://lucide.dev/)** —
  styling and icons.
- **[waydroid_script](https://github.com/casualsnek/waydroid_script)** — reference
  for how the ARM translation layers are packaged.
- **[MuMu emulator](https://mumu.163.com/)** — the interaction model the key
  mapping follows.

And to everyone who filed issues, sent crash logs or shared how the app felt in
use.

Development of this project was assisted by **DeepSeek V4.1 Flash**.

SPDX-License-Identifier: GPL-3.0-or-later
