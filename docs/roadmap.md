# Roadmap

Status legend: ✅ done · 🚧 in progress · ⏳ planned · 🧪 experimental

> **2026-12-27 现状（以此为准，下方较早的里程碑文字只作历史记录）**：crosvm + WHPX 已能启动到
> AOSP 12 桌面并在窗口中显示真实画面；卡顿（rild/KFENCE/hwcomposer 日志）已处理；声卡能出声但延迟大；
> userdata 默认 6 GiB、设置调大后下次启动自动扩容；内存 1–16 GiB 可调；键位映射改走 adb 注入并带
> Esc→返回 / F1→主页 / F2→多任务。未解决：Cromite 打崩 crosvm（0xC0000409）、部分游戏白屏、竖屏不跟随、
> 音频延迟、设置页 Material 3 重做、安装器下载器（设计见 [installer-design-20261227.md](installer-design-20261227.md)）。

## Milestones

| # | Milestone | Status |
| --- | --- | --- |
| M0 | Repository scaffold: workspace, Tauri shell, plugin runtime, Rust analyzer/installer, patch schemas, CI | ✅ |
| M1 | Boot a LineageOS x86_64 image under QEMU/WHPX with console + ADB | 🚧 |
| M2 | Stable display path: ANGLE/EGL host renderer, virtio-gpu, input, audio | 🚧 |
| M3 | Release installer: NSIS artifact, optional translation download, signing | 🚧 |
| M4 | ARM app support: inject libhoudini/libndk, props/init integration, compatibility patch pipeline | 🚧 |
| M5 | Plugin sandbox, signed bundles, update channel | ⏳ |
| M6 | Public beta: performance, docs, security review, reproducible builds | ⏳ |

## Near-term work (M1/M2)

- Define the guest boot contract: kernel + initrd + super/vendor/userdata
  layout, AVB state, `androidboot` properties, SELinux mode.
- Build QEMU with WHPX + SDL/EGL against ANGLE; validate `gl=es` on D3D11.
- Replace the prototype `-drive` launch with the real Android emulator block
  layout and gfxstream/virtio-gpu negotiation.
- Input (virtio-tablet/keyboard), audio, clipboard, screen capture, and a
  graceful stop path.
- ADB lifecycle: detect device, surface `adb devices`, logcat capture.
- Hardened environment probe (feature detection, not just DLL presence).

## M3 installer

- Finalize the Tauri NSIS release artifact and signing.
- Maintainer workflow for verified translation-source pins (review + hash).
- Optional component UX, clear legal notices, failure isolation.
- Code signing and hash publication; no auto-update until a signed channel is
  ready.
- Harden the in-app translation installer (progress UI, retries, manifest review).

## M4 translation

- Guest-side injection tooling that works on a copy of the image.
- Houdini vs libndk compatibility matrix per Android API and app ABI.
- Patch application pipeline with smoke tests; collect redacted reports.
- Never redistribute the translator; keep the downloader opt-in.

### AOSP 12 image ✅ (released)

A from-source image is buildable and **published** as
[WindyAOSP v0.1.0](https://github.com/Windy-Studio-Dev/WindyAOSP/releases/tag/v0.1.0)
(`EasyDroid-aosp12-libndk.tar.xz`, `EasyDroid-aosp12-houdini.tar.xz`,
`SHA256SUMS`); see [`aosp12-build.md`](aosp12-build.md). Done:

- device tree on the goldfish ARM-on-x86 board, with the native bridge declared
  in the board config and installed to `/system` (where the linker's
  native-bridge search paths are);
- both translators supported (`EASYDROID_NATIVE_BRIDGE=libndk|houdini`), with
  the archive's `/vendor` paths rewritten to `/system` and a matching SELinux
  policy;
- Launcher3QuickStep replaced by Lawnchair, privileged and allowlisted, with the
  framework's recents component patched to match;
- boot animation and default wallpaper generated from the art in `pictures/`;
- remote build + packaging pipeline (tmux, proxy/Rust proxy, xz), tar-level
  SHA-256 published with the release;
- `scripts/ci_validate.py` for the checks that are cheap locally and expensive
  during a multi-hour build.

Remaining:

- a CI host that can finish the build unattended (the free Cirrus container tier
  cannot: see the resource note in the build document);
- boot verification on EasyDroid's own QEMU, which still needs the
  goldfish/virtio-gpu work from M1/M2;
- `armeabi-v7a` support (`EASYDROID_ENABLE_32BIT_ARM`), which builds but is not
  yet validated on a device.

## Backend: QEMU → crosvm (🧪，已作为桌面端后端)

crosvm is BSD-3-Clause and is the planned long-term replacement for QEMU as the
virtualization backend. BSD-3-Clause is compatible with EasyDroid's
GPL-3.0-or-later host code; crosvm itself keeps its own license. Status:

- [x] crosvm local build for Windows debug (WHPX capabilites queried under
  admin); basic `run` flags (`-b`/`-i`/`-m`/`-p`/`-s`, serial, input, window
  display) confirmed via `--help`;
- [x] WHPX boot with the AOSP 12 images reaches `BOOT_COMPLETED`
  (2026-12-19; see [rendering notes](android12-crosvm-rendering-2026-12-19.md));
- [x] crosvm launcher and device wiring are in place in the desktop backend;
- [ ] window presentation path: gfxstream + ASG + Skia `RenderEngine` now
  initialize and submit `presentDisplay`, but normal `DisplayGl::post`
  presentation still crashes host ANGLE. `EASYDROID_SKIP_POST=1` boots
  stably for diagnostics; guest UI content and desktop-level interaction
  remain to be verified.

The remaining QEMU material is historical; if a build still distributes any
QEMU-derived binaries, the GPL source-offer obligations continue to apply (see
[`docs/licensing.md`](licensing.md)).

## M5 plugins

- Move plugin JavaScript into a sandboxed iframe/worker with a postMessage
  bridge; keep tokens and permission checks in Rust.
- Signed `.edp` bundles with manifest hashes and publisher identity.
- Plugin repository format and update consent.
- API v2 planning (version negotiation, typed SDK package).

## M6 release

- CI reproducibility: pinned QEMU/ANGLE versions, checksums, SBOM.
- Performance: CPU/GPU passthrough tuning, memory, disk images.
- Documentation, issue triage, security policy enforcement.
- Windows 11 24H2+ validation and Hyper-V/WHPX conflict guidance.

## Known risks

- **WHPX availability**: Windows edition/features/firmware and third-party
  drivers can block acceleration.
- **Graphics**: ANGLE + virtio-gpu + gfxstream integration is the hardest
  engineering item; software fallback is slow.
- **Boot protocol**: Android images are not generic Linux; partition/AVB work
  can change per LineageOS release.
- **Proprietary layers**: licensing restricts redistribution; users opt in,
  and compatibility varies.
- **MSVC toolchain**: local builds need Visual Studio Build Tools; CI is the
  reference environment.
- **Security**: v1 plugins are trusted code in the app webview; do not claim
  sandboxing until M5.

## How to help

Pick a milestone issue, include a redacted report and exact versions, and keep
proprietary binaries out of the tree. QEMU/ANGLE work is GPL/BSD-compatible;
app and analyzer work is GPL-3.0-or-later.

SPDX-License-Identifier: GPL-3.0-or-later
