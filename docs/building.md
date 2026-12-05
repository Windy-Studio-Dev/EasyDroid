# Building EasyDroid

EasyDroid has several independently built pieces. The desktop shell does not
build QEMU, ANGLE, or the LineageOS images for you.

## Prerequisites

| Tool | Why |
| --- | --- |
| Windows 10/11 x64 | host platform |
| Visual Studio Build Tools (Desktop C++ workload, Windows SDK) | link Rust MSVC binaries and native dependencies |
| Rust 1.82+ (MSVC toolchain) | desktop shell and crates |
| Node.js 20+ and pnpm | TypeScript frontend |
| WebView2 Evergreen Runtime | Tauri UI on Windows |
| WHPX enabled | emulator acceleration (Windows feature + firmware virtualization) |
| MSYS2 (QEMU only) | build QEMU for Windows |
| depot_tools + GN/Ninja (ANGLE only) | build ANGLE |

Without the MSVC linker you can run `cargo fmt` and `cargo metadata`, but not
build or test the Rust workspace locally. CI (`windows-latest`) installs the
toolchain and is the reference build.

## Desktop shell

```powershell
pnpm --dir apps/desktop install
pnpm --dir apps/desktop build          # tsc --noEmit && vite build
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir apps/desktop tauri dev      # dev server + app
pnpm --dir apps/desktop tauri build    # NSIS installer into src-tauri/target
```

The Tauri build embeds the frontend `dist/`, so build the web assets first
(`tauri build` does this via `beforeBuildCommand`). The NSIS target installs
per user and bootstraps WebView2 when missing.

## Native report analyzer

The analyzer is a Rust crate with fixture and contract tests:

```powershell
cargo test -p easydroid-reports
```

It runs in-process. There is no sidecar or interpreter setting.

## QEMU + WHPX

QEMU is GPL-2.0-or-later and built outside the Cargo workspace. See
[`qemu/README.md`](../qemu/README.md). In short: install MSYS2 with the
`mingw-w64-x86_64` toolchain and QEMU dependencies (glib2, pixman, SDL2,
libepoxy, …), apply `qemu/patches/`, configure with
`--enable-whpx --enable-sdl --enable-opengl`, and copy
`qemu-system-x86_64.exe` plus its DLLs next to the app or into
`%LOCALAPPDATA%\EasyDroid\qemu`.

Keep the QEMU source corresponding to any distributed binary available, as
the GPL requires.

## ANGLE

See [`angle/README.md`](../angle/README.md). Build `libEGL.dll` and
`libGLESv2.dll` for x64 with the D3D11 backend (`angle_enable_d3d11 = true`).
ANGLE is currently a separate runtime component; QEMU's stock OpenGL path uses
libepoxy and does not link ANGLE directly. Direct ANGLE/GLES integration needs
QEMU-side work tracked in the roadmap. Keep the ANGLE license and third-party
notices with distributions.

## LineageOS images

EasyDroid does not compile LineageOS. Images are prebuilt elsewhere and
installed from **Settings → Prebuilt system images** as a ZIP whose SHA-256 you
supply. The Rust installer extracts only known files (`system.img` required;
`vendor.img`, `userdata.img`, `super.img`, `boot.img`, `vendor_boot.img`,
`kernel`, `kernel-ranchu`, `initrd.img` optional) into the images directory and
writes a `manifest.json`.

See [`system/README.md`](../system/README.md) for the device tree used by
external builds. Images are artifacts and are never committed.

## AOSP 12 images

The supported way to build the guest from source is
[`aosp12-build.md`](aosp12-build.md): a pinned AOSP 12 tree, EasyDroid's device
tree, an ARM translation layer built in, Lawnchair instead of Launcher3, and
EasyDroid's boot animation and wallpaper.

```bash
./scripts/aosp12-build.sh                     # Linux or WSL2
python3 scripts/ci_validate.py                # fast local checks, no AOSP
```

That build is Linux-only and needs roughly 150 GB of disk and 1.5-4 hours; it
does not run on Windows directly. The document explains the three realistic
options (WSL2, an Oracle Always Free arm64 instance, or a self-hosted CI runner)
and why Cirrus's free containers are not one of them.

## Packaging

The release artifact is Tauri's NSIS installer; optional translation layers and
system images are installed from the app UI by the Rust host. See
[`docs/packaging.md`](packaging.md).

## CI

- `.github/workflows/ci.yml` – frontend build, Rust fmt/clippy/test, including
  report, patch, plugin and image-installer contract tests.
- `.github/workflows/release.yml` – tagged Windows NSIS release via
  `tauri-action`; no proprietary binaries.
- `.github/workflows/native-build.yml` – manual ANGLE + QEMU build on
  `windows-2022`. Useful when you have no local MSVC/MSYS2 toolchain; a full
  QEMU build takes tens of minutes.
- `.github/workflows/lineageos.yml` – manual LineageOS image build. Needs a
  runner with roughly 250 GB free disk, so it is not run on hosted
  `ubuntu-latest`.
- `.cirrus.yml` – AOSP 12 image build. `validate` and `prepare` run on the free
  container tier; `build` needs either a self-hosted worker or paid compute
  (cirrus containers are capped at 8 CPU / 32 GB, a 2-hour timeout and an
  unconfigurable disk). See [`aosp12-build.md`](aosp12-build.md).

## Troubleshooting

- `link.exe not found` – install Visual Studio Build Tools with the Desktop C++
  workload and Windows SDK, or build in CI.
- Emulator refuses to start – check **Dashboard → Environment**: QEMU path,
  `system.img`, WHPX library. Read the QEMU log panel.
- `WHPX` errors – enable *Windows Hypervisor Platform*, reboot, and confirm
  virtualization is on in firmware. Hyper-V and some anti-cheat drivers can
  conflict.
- WebView2 missing – install the Evergreen Runtime; Tauri's NSIS bootstrapper
  can also install it.
- Reports fail – check that the reports directory is writable and attach the
  logcat/tombstone input; analysis is in-process Rust.

SPDX-License-Identifier: GPL-2.0-or-later