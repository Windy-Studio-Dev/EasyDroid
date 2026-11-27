// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

//! Filesystem layout for the app. Everything mutable lives under one data
//! directory, which the UI exposes in Settings.

use std::path::{Path, PathBuf};

use crate::error::{CoreError, CoreResult};

const APP_DIR_NAME: &str = "EasyDroid";
const DATA_DIR_ENV: &str = "EASYDROID_DATA_DIR";

/// Resolved application directories. The struct is cheap to clone and does
/// not create anything until [`AppPaths::ensure_layout`] is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    root: PathBuf,
}

impl AppPaths {
    /// `EASYDROID_DATA_DIR` overrides the platform location (used by tests and
    /// portable installs). Otherwise uses `%LOCALAPPDATA%` on Windows and
    /// `XDG_DATA_HOME`/`~/.local/share` elsewhere.
    pub fn discover() -> CoreResult<Self> {
        if let Some(root) = std::env::var_os(DATA_DIR_ENV).filter(|v| !v.is_empty()) {
            return Ok(Self::from_root(PathBuf::from(root)));
        }

        let base = platform_data_dir()?;
        Ok(Self::from_root(base.join(APP_DIR_NAME)))
    }

    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.json")
    }

    pub fn plugins_dir(&self) -> PathBuf {
        self.root.join("plugins")
    }

    pub fn plugin_state_file(&self) -> PathBuf {
        self.plugins_dir().join("state.json")
    }

    pub fn images_dir(&self) -> PathBuf {
        self.root.join("images")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn reports_dir(&self) -> PathBuf {
        self.root.join("reports")
    }

    pub fn translation_dir(&self) -> PathBuf {
        self.root.join("translation")
    }

    /// Where the QEMU build is expected to be placed for a portable install.
    pub fn qemu_binary(&self) -> PathBuf {
        if cfg!(windows) {
            self.root.join("qemu").join("qemu-system-x86_64.exe")
        } else {
            self.root.join("qemu").join("qemu-system-x86_64")
        }
    }

    pub fn create_dir(&self, path: &Path) -> CoreResult<()> {
        std::fs::create_dir_all(path).map_err(|e| CoreError::io(path, e))
    }

    /// Creates the directories the app expects. Safe to call repeatedly.
    pub fn ensure_layout(&self) -> CoreResult<()> {
        for dir in [
            self.root.clone(),
            self.plugins_dir(),
            self.images_dir(),
            self.logs_dir(),
            self.reports_dir(),
            self.translation_dir(),
        ] {
            self.create_dir(&dir)?;
        }
        Ok(())
    }
}

#[cfg(windows)]
fn platform_data_dir() -> CoreResult<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or(CoreError::DataDirUnavailable)
}

#[cfg(not(windows))]
fn platform_data_dir() -> CoreResult<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(xdg));
    }
    let home = std::env::var_os("HOME").filter(|v| !v.is_empty()) else {
        return Err(CoreError::DataDirUnavailable);
    };
    Ok(PathBuf::from(home).join(".local").join("share"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_under_root() {
        let root = PathBuf::from("data").join("EasyDroid");
        let paths = AppPaths::from_root(root.clone());
        assert_eq!(paths.config_file(), root.join("config.json"));
        assert_eq!(paths.plugins_dir(), root.join("plugins"));
        assert_eq!(paths.images_dir(), root.join("images"));
    }

    #[test]
    fn ensure_layout_creates_directories() {
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_root(temp.path().join("EasyDroid"));
        paths.ensure_layout().expect("layout");
        for dir in [
            paths.root(),
            &paths.plugins_dir(),
            &paths.images_dir(),
            &paths.logs_dir(),
            &paths.reports_dir(),
            &paths.translation_dir(),
        ] {
            assert!(dir.is_dir(), "{} should exist", dir.display());
        }
    }

    #[test]
    fn explicit_root_is_used_verbatim() {
        let paths = AppPaths::from_root("relative-root");
        assert_eq!(paths.root(), Path::new("relative-root"));
        assert_eq!(
            paths.qemu_binary(),
            PathBuf::from(if cfg!(windows) {
                "relative-root/qemu/qemu-system-x86_64.exe"
            } else {
                "relative-root/qemu/qemu-system-x86_64"
            })
        );
    }
}
