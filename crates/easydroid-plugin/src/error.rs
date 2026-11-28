// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("could not access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{path} is not valid JSON: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("invalid plugin manifest: {0}")]
    Invalid(String),

    #[error("plugin requires API version {found}, but this app supports {supported}")]
    UnsupportedApiVersion { found: u32, supported: u32 },

    #[error("plugin entry point is missing: {0}")]
    MissingEntry(PathBuf),

    #[error("unsafe plugin path: {0}")]
    UnsafePath(String),

    #[error("plugin is not installed: {0}")]
    NotFound(String),

    #[error("plugin is already installed at {0}")]
    AlreadyInstalled(PathBuf),
}

impl PluginError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

pub type PluginResult<T> = Result<T, PluginError>;
