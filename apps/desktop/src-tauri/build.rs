// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Build script.
//!
//! Only Tauri's codegen runs here.
//!
//! Earlier versions copied the emulator package's DLLs next to the built
//! executable, on the theory that Windows could not find them. That was wrong:
//! those DLLs are loaded by `emulator.exe`, which resolves them relative to its
//! own directory, and copying them beside the app's exe does nothing for the
//! child process — while also risking a version clash with the package's own
//! `lib64` copies.
//!
//! The real fix lives in `easydroid-core`:
//!
//! - the app runs `emulator.exe` from `<data>/sdk/emulator`, never the raw QEMU;
//! - `<data>/sdk` is laid out the way the launcher expects
//!   (`platform-tools/`, `system-images/...`), so it accepts it as an SDK root;
//! - `ANDROID_SDK_ROOT` / `ANDROID_HOME` / `ANDROID_AVD_HOME` are set on the
//!   child, and its working directory is the program's own directory.
//!
//! Because the launcher owns DLL resolution, nothing needs staging at build
//! time.

fn main() {
    tauri_build::build();
}
