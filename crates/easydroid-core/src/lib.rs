// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

//! Core layer shared by the Tauri frontend and tests: application paths,
//! persistent configuration, QEMU launch specification and process control.

mod config;
mod emulator;
mod error;
mod paths;

pub use config::{
    AccelKind, AppConfig, KeyBinding, RendererKind, Resolution, TranslationLayer, DEFAULT_ADB_PORT,
};
pub use emulator::{build_launch_spec, EmulatorProcess, EmulatorStatus, LaunchSpec, BOOT_CMDLINE};
pub use error::{CoreError, CoreResult};
pub use paths::AppPaths;
