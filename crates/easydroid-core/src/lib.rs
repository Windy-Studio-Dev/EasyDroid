// SPDX-License-Identifier: GPL-3.0-or-later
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
mod userdata;

pub use config::{
    crosvm_default_memory_mb, crosvm_memory_limit_mb, host_physical_memory_mb, AccelKind,
    AppConfig, ArmTranslation, RendererKind, Resolution, StorageConfig, CROSVM_DEFAULT_MEMORY_MB,
    CROSVM_MAX_MEMORY_MB, CROSVM_MEMORY_PRESETS_MB, CROSVM_MEMORY_STEP_MB, CROSVM_MIN_MEMORY_MB,
    DEFAULT_ADB_PORT,
};
pub use cpu::{detect_cpu_vendor, CpuVendor};
pub use emulator::{
    adb_serial, build_crosvm_launch_spec, build_launch_spec, crosvm_binary, crosvm_images_dir,
    DisplayCaps, DisplayDevice, EmulatorProcess, EmulatorStatus, LaunchSpec, BOOT_CMDLINE,
    CROSVM_INIT_MEM_ENV, EMULATOR_CONSOLE_PORT,
};
pub use error::{CoreError, CoreResult};
pub use input::{
    adb_query, device_online, resolve_adb, validate_keycode, AdbInput, InputSink, QmpInput,
    SurfacePoint,
};
pub use keymap::{
    validate_text, CastMode, DirectionMode, DpadControl, FourKeys, InputDevice, KeyBinding, KeyKind,
    KeyMapConfig, KeyMapScheme, SwipeDirection, TriggerMode, TwoKeys,
};
pub use paths::AppPaths;
pub use userdata::{
    crosvm_userdata_action, e2fsprogs_dirs, ext4_info, grow_crosvm_userdata, Ext4Info,
    UserdataAction, UserdataGrowth, CROSVM_USERDATA_FILE,
};
