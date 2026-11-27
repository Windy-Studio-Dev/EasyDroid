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
| Python 3.9+ | report analyzer (development); packaged builds use a sidecar |
| WebView2 Evergreen Runtime | Tauri UI on Windows |
| WHPX enabled | emulator acceleration (Windows feature + firmware virtualization) |
| MSYS2 (QEMU only) | build QEMU for Windows |
| depot_tools + GN/Ninja (ANGLE only) | build ANGLE |
| Inno Setup 6 (optional) | alternate installer packaging |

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

## Python analyzer

```powershell
cd python
python -m unittest discover -s tests -v
pip install -e ".[test]"               # optional: console script + jsonschema
python -m easydroid_reports analyze --log tests/fixtures/logcat_fatal.txt --meta tests/fixtures/meta.json --json-out report.json --md-out report.md
```

The app locates the dev package automatically (walks up for
`python/easydroid_reports/__init__.py`). Override with `EASYDROID_REPORTS_ROOT`
or set the interpreter in **Settings**. A PyInstaller sidecar is planned for
release packaging.

## QEMU + WHPX

QEMU is GPL-2.0-or-later and built outside the Cargo workspace. See
[`qemu/README.md`](../qemu/README.md). In short: install MSYS2 with the
`mingw-w64-x86_64` toolchain, apply `qemu/patches/`, configure with
`--enable-whpx --enable-sdl --enable-opengl --with-gles=es`, and point the
compiler/linker at ANGLE's EGL/GLES import libraries and headers. Copy
`qemu-system-x86_64.exe` plus its DLLs next to the app or into
`%LOCALAPPDATA%\EasyDroid\qemu`.

Keep the QEMU source corresponding to any distributed binary available, as the
GPL requires.

## ANGLE

See [`angle/README.md`](../angle/README.md). Build `libEGL.dll` and
`libGLESv2.dll` for x64 with the D3D11 backend (`angle_enable_d3d11 = true`),
then link QEMU against them. Keep the ANGLE license and third-party notices
with distributions.

## LineageOS images

See [`system/README.md`](../system/README.md). The guest target and device tree
are not upstreamed yet; the expected outputs are `system.img`, `vendor.img`,
optionally `userdata.img`, `kernel`, and `initrd.img` in the images directory.
Images are build artifacts and are never committed.

## Installer

The primary artifact is Tauri's NSIS installer. The Inno Setup path and the
optional translation-layer download are documented in
[`installer/README.md`](../installer/README.md).

## CI

- `.github/workflows/ci.yml` – frontend build, Rust fmt/clippy/test, Python
  tests, contract/schema validation.
- `.github/workflows/release.yml` – tagged Windows NSIS release via
  `tauri-action`; no proprietary binaries.
- `.github/workflows/qemu.yml` – manual, heavy QEMU build (experimental).
- `.github/workflows/lineageos.yml` – manual LineageOS build; requires a
  device tree that is not in the repo yet, and fails with a clear message.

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
- Reports fail – set the Python path in Settings and confirm `python -c
  "import easydroid_reports"` works with that interpreter.

SPDX-License-Identifier: MIT