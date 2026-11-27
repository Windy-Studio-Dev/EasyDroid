// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

//! Core layer shared by the Tauri frontend and tests: application paths,
//! persistent configuration, QEMU launch specification and process control,
//! and the bridge to the Python report analyzer.

mod config;
mod emulator;
mod error;
mod paths;
mod reports;

pub use config::{
    AccelKind, AppConfig, RendererKind, Resolution, TranslationLayer, DEFAULT_ADB_PORT,
};
pub use emulator::{build_launch_spec, EmulatorProcess, EmulatorStatus, LaunchSpec, BOOT_CMDLINE};
pub use error::{CoreError, CoreResult};
pub use paths::AppPaths;
pub use reports::{analyze_report, find_python, ReportOutcome, ReportRequest};
