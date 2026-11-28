# QEMU backend

EasyDroid uses QEMU as the virtual machine monitor with the Windows Hypervisor
Platform (WHPX) accelerator, and ANGLE as the host OpenGL ES implementation.

QEMU is **GPL-2.0-or-later**. It is built outside this Cargo workspace and is
not vendored. Patches here are published under GPL-2.0-or-later; see
[`docs/licensing.md`](../docs/licensing.md).

## Status

🧪 Experimental. The repository currently provides:

- the desktop launch specification (`crates/easydroid-core/src/emulator.rs`);
- this build/test scaffold and patch directory;
- contract expectations for the LineageOS image layout.

The Android boot protocol (super partition, AVB, gfxstream) is not complete yet.
Track [`docs/roadmap.md`](../docs/roadmap.md).

## Layout

```text
qemu/
  README.md
  patches/              # GPL-compatible patch series applied before configure
```

The build orchestrator is a Rust binary in
`crates/easydroid-qemu-build`; it replaces the former PowerShell script.

Built artifacts are not committed. A portable install expects
`%LOCALAPPDATA%\EasyDroid\qemu\qemu-system-x86_64.exe` (or the configured
override), plus any runtime DLLs next to it.

## Windows build prerequisites

- MSYS2 with the `mingw-w64-x86_64` toolchain (`gcc`, `make`, `ninja`,
  `pkg-config`), installed at `C:\msys64` by default;
- Python 3 for QEMU's build scripts;
- ANGLE built for x64: headers plus `libEGL.dll`, `libGLESv2.dll` and their
  MSVC import libraries (`libEGL.dll.lib`, `libGLESv2.dll.lib`);
- the QEMU source tarball for the pinned version;
- `git` for applying the patch series.

## Build outline

```text
download/extract qemu-<version>.tar.xz
apply qemu/patches/*.patch (git apply)
mkdir build && cd build
../configure \
  --target-list=x86_64-softmmu \
  --enable-whpx --enable-sdl --enable-opengl \
  --disable-werror
ninja qemu-system-x86_64.exe
```

The Rust orchestrator runs the same target and copies the executable together
with its MinGW runtime DLLs into the output directory.

QEMU 9.1 uses libepoxy/OpenGL for its UI path; it does not link ANGLE's EGL/GLES
directly. ANGLE is built as a separate runtime component. Direct ANGLE/GLES
integration requires QEMU-side patches and is still on the roadmap.

ANGLE is staged next to QEMU for SDL's EGL/GLES path. Stock QEMU's
libepoxy/OpenGL UI still uses the desktop GL backend; direct ANGLE/GLES
integration requires QEMU-side patches and is still on the roadmap.

Run the Rust orchestrator:

```powershell
cargo run -p easydroid-qemu-build -- --qemu-version 9.1.3 --angle-root C:\path\to\angle-dist
```

Use `--check-only` to validate MSYS2/git/patch series without building. The
tool downloads QEMU (or accepts `--source-archive`), verifies an optional
`--sha256`, applies `qemu/patches/*.patch`, builds in MSYS2, and copies
`qemu-system-x86_64.exe`; it does not download ANGLE.

## Testing

```powershell
# after placing system.img etc. in the data directory
cargo run -p easydroid-desktop   # then Dashboard → Start
# or inspect the argv without launching:
cargo test -p easydroid-core
```

The app records the full argv in the dashboard and writes QEMU stdout/stderr
plus a serial log under `<data>\logs`. Attach the redacted report and log tail
to issues.

## Patch policy

Keep patches minimal, describe upstream status, and publish them under
GPL-2.0-or-later. Do not add proprietary code or borrowed obfuscated binaries.
See `qemu/patches/README.md`.

SPDX-License-Identifier: GPL-2.0-or-later for original text; QEMU-derived patches are
GPL-2.0-or-later.