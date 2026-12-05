// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Core layer shared by the Tauri frontend and tests: application paths,
//! persistent configuration, the key-mapping model, input injection, QEMU
//! launch specification and process control.

mod config;
mod cpu;
mod emulator;
mod error;
mod input;
mod keymap;
mod paths;
mod scrcpy;

pub use config::{
    AccelKind, AppConfig, RendererKind, Resolution, StorageConfig, DEFAULT_ADB_PORT,
};
pub use cpu::{detect_cpu_vendor, CpuVendor};
pub use emulator::{
    adb_serial, build_launch_spec, DisplayCaps, DisplayDevice, EmulatorProcess, EmulatorStatus,
    LaunchSpec, BOOT_CMDLINE, EMULATOR_CONSOLE_PORT,
};
pub use error::{CoreError, CoreResult};
pub use input::{adb_query, device_online, resolve_adb, validate_keycode, AdbInput, SurfacePoint};
pub use keymap::{
    CastMode, DirectionMode, DpadControl, FourKeys, InputDevice, KeyBinding, KeyKind, KeyMapConfig,
    KeyMapScheme, SwipeDirection, TriggerMode, TwoKeys,
};
pub use paths::AppPaths;
pub use scrcpy::{
    build_scrcpy_args, install_scrcpy, probe_scrcpy, resolve_scrcpy, ScrcpyInfo, ScrcpyProcess,
    SCRCPY_SHA256, SCRCPY_URL, SCRCPY_VERSION,
};
