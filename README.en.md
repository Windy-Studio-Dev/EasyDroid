<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="EasyDroid icon" width="180" height="180">
</p>

# EasyDroid

[![CI](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Windy-Xiaofei/EasyDroid/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Platform: Windows x86_64](https://img.shields.io/badge/platform-Windows%20x86__64-4B5563.svg)](#)

An open-source Android emulator powered by **crosvm** (WHPX on Windows), ANGLE
for OpenGL ES rendering, AOSP 12 as the guest, the device shown directly in the
emulator's **own window**, and a MuMu-style key-mapping overlay.

[中文](README.md) · [Docs](docs/README.md) · [Roadmap](docs/roadmap.md) · [Contributing](CONTRIBUTING.md)

> **Status (2026-12-27): crosvm + WHPX boots to the AOSP 12 desktop and shows
> real frames in a window.** On Dec 26 we fixed the guest `RenderThread` SEGV
> (glyph atlas overrun) and the SystemUI `AssistManager` crash (missing 12L
> patch), then removed the boot stutter (stop rild, disable KFENCE sampling,
> quieten hwcomposer logs → 389% idle on 4 cores), added virtio-snd (sound
> works, latency is still high), made userdata 6 GiB with automatic
> grow-on-next-start, made RAM 1–16 GiB configurable, and moved key input to
> adb with Esc→Back by default.
> **Still open**: Cromite crashes crosvm (0xC0000409), some games show a white
> screen, portrait rotation does not follow, audio latency; the Material 3
> settings rework and the installer downloader are unfinished. See the
> [roadmap](docs/roadmap.md) and the
> [installer design](docs/installer-design-20261227.md).

## Quick start

```powershell
git clone https://github.com/Windy-Xiaofei/EasyDroid.git
cd easydroid
pnpm --dir apps/desktop install
pnpm --dir apps/desktop tauri dev
```

Requires Windows 10/11 x64, WebView2, and the *Windows Hypervisor Platform*
feature enabled with firmware virtualization.

The crosvm runtime is not in git: stage it in `bin/crosvm/` (see the README
there); an installed build finds it at `$INSTDIR\crosvm\`. Put the AOSP 12
crosvm images in `<data dir>\images\` (`system.img`, `vendor.img`,
`userdata.img`, `kernel-ranchu`, `product.img`, `system_ext.img`, …) and
`mini-init-ramfs.img` in the data root; `EASYDROID_CROSVM_IMAGES` overrides the
images directory.

Build only, without running:

```powershell
cargo test --workspace
pnpm --dir apps/desktop build
```

## Getting the images

The AOSP 12 guest images (with ARM translation layers) are built from the
WindyAOSP device tree and published at:

Images are built and packaged by
[WindyAOSP](https://github.com/Windy-Studio-Dev/WindyAOSP) (the standalone AOSP
device-tree repository) and published on its
[releases page](https://github.com/Windy-Studio-Dev/WindyAOSP/releases).
A crosvm image set is about 8.17 GB in ten files: `kernel-ranchu`,
`system.img`, `system_ext.img`, `product.img`, `vendor.img`, `userdata.img`
(6 GiB template), `ramdisk.img`, `vbmeta.img`, `vendor_boot.img`, plus
`mini-init-ramfs.img` in the data root.

The installer downloads and verifies them automatically from the windyaosp
`manifest.json` (size + sha256 per file); see the
[installer design](docs/installer-design-20261227.md). The EasyDroid repository
itself carries no image binaries.

## Features

| Area | Implementation |
| --- | --- |
| Virtualization | crosvm + WHPX; the crosvm window can be embedded in a dedicated emulator Tauri window |
| Rendering | gfxstream + ANGLE; GuestComposer / blit presentation verified (hardware Vulkan wsi=vk still unstable) |
| Display | configurable resolution; dedicated emulator window + boot progress screen |
| Key mapping | global hooks; injected with `adb shell input` when adb is on (auto `adb connect`); Esc→Back, F1→Home, F2→Recents by default |
| Memory / storage | RAM 1024–16384 MiB (default 4096); userdata 6 GiB default, grows on next start when set larger (data kept) |
| Audio | virtio-snd + Audio HAL (48 kHz / 44.1 kHz images); sounds, latency still high |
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
  overlay is fully click-through and never blocks play;
- the default scheme ships **Esc→Back, F1→Home, F2→Recents**; the emulator
  window toolbar also has 返回 / 主页 / 多任务 buttons, so you can get out
  without a keyboard.

## Layout

```text
apps/desktop/src/        TypeScript UI (i18n, theme, key-mapping editor)
apps/desktop/src-tauri/  Tauri 2 Rust shell
crates/                  host core, plugin runtime, reports, component installer
crosvm/ angle/ system/   crosvm, ANGLE, LineageOS build scaffolding
docs/                    architecture, build, plugins, licensing
```

The AOSP device tree and image build artifacts live in the separate
[WindyAOSP](https://github.com/Windy-Studio-Dev/WindyAOSP) repository. The
crosvm backend is the default virtualization backend (see the
[roadmap](docs/roadmap.md)).

## Data directory

Defaults to `%LOCALAPPDATA%\EasyDroid`. Images are large, so
**Settings → Storage → Move data folder** can relocate everything to another
disk, leaving only a small pointer file behind. `EASYDROID_DATA_DIR` overrides
it as well.

The userdata partition defaults to 6 GiB; raising it in **Settings → Storage**
grows the filesystem in place on the next start (`e2fsck + resize2fs`), keeping
the data (it never shrinks automatically).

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

- **[crosvm](https://crosvm.dev/)** — the BSD-3-Clause virtualization backend
  (WHPX on Windows).
- **[QEMU](https://www.qemu.org/)** — the previous virtualization backend;
  its patches remain available for historical reference under GPL-2.0-or-later.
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
