// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

use std::path::PathBuf;

use thiserror::Error;

/// Errors produced by the core layer. Messages are written for end users:
/// the frontend shows them verbatim, so include the actionable part.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("could not determine a data directory; set EASYDROID_DATA_DIR")]
    DataDirUnavailable,

    #[error("configuration is invalid: {0}")]
    InvalidConfig(String),

    #[error("could not access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("could not serialize data: {0}")]
    Serialize(#[from] serde_json::Error),

    #[error(
        "QEMU binary not found at {0}; build it with `cargo run -p easydroid-qemu-build` or place it there"
    )]
    QemuNotFound(PathBuf),

    #[error(
        "crosvm binary not found at {0}; set EASYDROID_CROSVM_PATH or place crosvm.exe there"
    )]
    CrosvmNotFound(PathBuf),

    #[error("system image is missing: {0}; see docs/building.md")]
    MissingImage(PathBuf),

    #[error("the emulator is already running (pid {0})")]
    AlreadyRunning(u32),

    #[error("the emulator is not running")]
    NotRunning,

    #[error("failed to start QEMU: {0}")]
    Spawn(#[source] std::io::Error),

    #[error("the QEMU monitor connection failed: {0}")]
    Qmp(String),
}

impl CoreError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

pub type CoreResult<T> = Result<T, CoreError>;
