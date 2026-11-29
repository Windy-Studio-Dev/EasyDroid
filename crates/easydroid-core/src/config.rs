// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Persistent, user-editable configuration. The frontend reads and writes the
//! same struct, so field names are stable camelCase JSON.

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::keymap::KeyMapConfig;
use crate::paths::AppPaths;

pub const DEFAULT_ADB_PORT: u16 = 5555;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RendererKind {
    /// ANGLE: OpenGL ES over Direct3D 11, handed to QEMU through EGL/GLES.
    #[default]
    Angle,
    /// ANGLE with the Vulkan backend instead of D3D11.
    Vulkan,
    /// Plain QEMU software rendering, useful as a fallback and for debugging.
    Software,
}

impl RendererKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Angle => "angle",
            Self::Vulkan => "vulkan",
            Self::Software => "software",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Angle => "DirectX (ANGLE / D3D11)",
            Self::Vulkan => "Vulkan (ANGLE)",
            Self::Software => "软件渲染",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AccelKind {
    /// Windows Hypervisor Platform. The only supported production accelerator.
    #[default]
    Whpx,
    /// No acceleration; extremely slow and only for diagnosing host issues.
    Tcg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TranslationLayer {
    #[default]
    #[serde(alias = "none")]
    None,
    Houdini,
    #[serde(rename = "libndk", alias = "lib_ndk", alias = "ndk")]
    LibNdk,
}

impl TranslationLayer {
    /// Directory name used under `<data>/translation/`.
    pub fn directory_name(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Houdini => Some("houdini"),
            Self::LibNdk => Some("libndk"),
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Houdini => "libhoudini (Intel)",
            Self::LibNdk => "libndk (Google)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
}

impl Default for Resolution {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            dpi: 320,
        }
    }
}

impl Resolution {
    pub fn validate(&self) -> CoreResult<()> {
        if !(320..=3840).contains(&self.width) {
            return Err(CoreError::InvalidConfig(
                "resolution width must be between 320 and 3840".into(),
            ));
        }
        if !(320..=2160).contains(&self.height) {
            return Err(CoreError::InvalidConfig(
                "resolution height must be between 320 and 2160".into(),
            ));
        }
        if !(120..=640).contains(&self.dpi) {
            return Err(CoreError::InvalidConfig(
                "resolution dpi must be between 120 and 640".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct AppConfig {
    pub ram_mb: u32,
    pub cpu_cores: u32,
    pub resolution: Resolution,
    pub renderer: RendererKind,
    pub accel: AccelKind,
    pub translation_layer: TranslationLayer,
    pub adb_port: u16,
    pub headless: bool,
    /// Overrides the bundled `qemu-system-x86_64.exe` location.
    pub qemu_path: Option<String>,
    /// Overrides `<data>/images` (useful when images live on a large disk).
    pub image_dir: Option<String>,
    pub extra_qemu_args: Vec<String>,
    /// On-screen key mapping: schemes, overlay visibility and sensitivity.
    pub key_map: KeyMapConfig,
    /// Explicit scrcpy executable; `None` means "auto-detect".
    pub scrcpy_path: Option<String>,
    /// Launch the display through scrcpy instead of QEMU's own SDL window.
    pub use_scrcpy: bool,
    /// Disk partition sizing for the AVD.
    pub storage: StorageConfig,
}

/// How the AVD's disk partitions are sized.
///
/// Android's `userdata` partition is the one users actually run out of (installed
/// apps, their data, and the emulator's own scratch space). The launcher creates
/// it on first boot from a template, so its size has to be decided before that
/// happens; changing it later requires a resize, which is why it is a visible
/// setting rather than a constant.
///
/// Values are in MiB. `0` means "decide automatically".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageConfig {
    /// `userdata` partition size in MiB, or 0 for automatic.
    pub user_data_mb: u32,
    /// `cache` partition size in MiB, or 0 for automatic.
    pub cache_mb: u32,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            user_data_mb: 0,
            cache_mb: 0,
        }
    }
}

impl StorageConfig {
    /// Smallest userdata the emulator launcher accepts on the command line.
    pub const MIN_USER_DATA_MB: u32 = 512;
    /// Largest a single AVD partition can be without `-partition-size`.
    pub const MAX_USER_DATA_MB: u32 = 2047;
    /// Fallback when neither the user nor the heuristic picks a size.
    pub const DEFAULT_USER_DATA_MB: u32 = 2047;
    pub const DEFAULT_CACHE_MB: u32 = 66;

    /// Resolve the userdata size for this AVD.
    ///
    /// Automatic sizing keeps the emulator inside its own limit (2047 MiB) and
    /// never asks for more than the host disk can spare: a fixed 6 GiB request
    /// is what made the launcher abort on a nearly full drive.
    pub fn resolved_user_data_mb(&self, free_mb: Option<u64>) -> u32 {
        if self.user_data_mb >= Self::MIN_USER_DATA_MB {
            return self.user_data_mb.min(Self::MAX_USER_DATA_MB);
        }
        let cap = free_mb
            .map(|free| {
                // Leave room for the system and vendor partitions plus the
                // system drive itself.
                let usable = free.saturating_sub(4096);
                (usable as u32).clamp(Self::MIN_USER_DATA_MB, Self::MAX_USER_DATA_MB)
            })
            .unwrap_or(Self::DEFAULT_USER_DATA_MB);
        cap
    }

    pub fn resolved_cache_mb(&self) -> u32 {
        if self.cache_mb > 0 {
            self.cache_mb.min(512)
        } else {
            Self::DEFAULT_CACHE_MB
        }
    }

    pub fn validate(&self) -> CoreResult<()> {
        if self.user_data_mb != 0 && !(Self::MIN_USER_DATA_MB..=65536).contains(&self.user_data_mb)
        {
            return Err(CoreError::InvalidConfig(format!(
                "userdata partition must be 0 (automatic) or between {} and 65536 MiB",
                Self::MIN_USER_DATA_MB
            )));
        }
        if self.cache_mb != 0 && !(16..=2048).contains(&self.cache_mb) {
            return Err(CoreError::InvalidConfig(
                "cache partition must be 0 (automatic) or between 16 and 2048 MiB".into(),
            ));
        }
        Ok(())
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            ram_mb: 4096,
            cpu_cores: 4,
            resolution: Resolution::default(),
            renderer: RendererKind::default(),
            accel: AccelKind::default(),
            translation_layer: TranslationLayer::default(),
            adb_port: DEFAULT_ADB_PORT,
            headless: false,
            qemu_path: None,
            image_dir: None,
            extra_qemu_args: Vec::new(),
            key_map: KeyMapConfig::default(),
            scrcpy_path: None,
            use_scrcpy: true,
            storage: StorageConfig::default(),
        }
    }
}

impl AppConfig {
    pub fn validate(&self) -> CoreResult<()> {
        if !(1024..=65536).contains(&self.ram_mb) {
            return Err(CoreError::InvalidConfig(
                "RAM must be between 1024 and 65536 MB".into(),
            ));
        }
        if !(1..=64).contains(&self.cpu_cores) {
            return Err(CoreError::InvalidConfig(
                "CPU cores must be between 1 and 64".into(),
            ));
        }
        if self.adb_port < 1024 {
            return Err(CoreError::InvalidConfig(
                "ADB port must be 1024 or higher (privileged ports are rejected)".into(),
            ));
        }
        self.resolution.validate()?;
        for (field, value) in [("qemuPath", &self.qemu_path), ("imageDir", &self.image_dir)] {
            if let Some(value) = value {
                if value.trim().is_empty() || value.len() > 1024 || value.contains('\0') {
                    return Err(CoreError::InvalidConfig(format!(
                        "{field} must be a non-empty path without NUL bytes"
                    )));
                }
            }
        }
        for arg in &self.extra_qemu_args {
            if arg.trim().is_empty() || arg.len() > 1024 || arg.contains('\0') {
                return Err(CoreError::InvalidConfig(
                    "extra QEMU arguments must be non-empty, under 1024 characters and free of NUL bytes".into(),
                ));
            }
        }
        if self.key_map.schemes.len() > 32 {
            return Err(CoreError::InvalidConfig(
                "at most 32 key-map schemes are supported".into(),
            ));
        }
        self.key_map.validate()?;
        self.storage.validate()?;
        if let Some(value) = &self.scrcpy_path {
            if value.trim().is_empty() || value.len() > 1024 || value.contains('\0') {
                return Err(CoreError::InvalidConfig(
                    "scrcpyPath must be a non-empty path without NUL bytes".into(),
                ));
            }
        }
        Ok(())
    }

    /// Merge strings typed by the user into a safe argv tail. Each entry is
    /// passed as exactly one argument; no shell parsing happens anywhere.
    pub fn extra_args(&self) -> impl Iterator<Item = &str> {
        self.extra_qemu_args.iter().map(String::as_str)
    }

    pub fn resolved_qemu_path(&self, paths: &AppPaths) -> std::path::PathBuf {
        self.qemu_path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| paths.qemu_binary())
    }

    pub fn resolved_images_dir(&self, paths: &AppPaths) -> std::path::PathBuf {
        self.image_dir
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| paths.images_dir())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_defaults_to_automatic() {
        let storage = StorageConfig::default();
        assert_eq!(storage.user_data_mb, 0);
        assert_eq!(storage.cache_mb, 0);
        storage.validate().expect("automatic is valid");
        // Automatic must stay inside the launcher's limit.
        assert_eq!(storage.resolved_user_data_mb(Some(500_000)), 2047);
        // On a tight drive it must shrink rather than ask for the maximum.
        assert_eq!(storage.resolved_user_data_mb(Some(6000)), 1904);
        // Below the floor it clamps instead of producing an invalid size.
        assert_eq!(
            storage.resolved_user_data_mb(Some(100)),
            StorageConfig::MIN_USER_DATA_MB
        );
        assert_eq!(storage.resolved_cache_mb(), 66);
    }

    #[test]
    fn storage_explicit_size_is_respected_and_capped() {
        let storage = StorageConfig {
            user_data_mb: 1024,
            cache_mb: 128,
        };
        storage.validate().expect("valid");
        assert_eq!(storage.resolved_user_data_mb(Some(500_000)), 1024);
        assert_eq!(storage.resolved_cache_mb(), 128);

        // Asking for more than the launcher accepts is capped, not rejected.
        let huge = StorageConfig {
            user_data_mb: 6000,
            cache_mb: 0,
        };
        huge.validate().expect("valid");
        assert_eq!(
            huge.resolved_user_data_mb(Some(500_000)),
            StorageConfig::MAX_USER_DATA_MB
        );
    }

    #[test]
    fn storage_rejects_invalid_sizes() {
        assert!(StorageConfig {
            user_data_mb: 10,
            cache_mb: 0
        }
        .validate()
        .is_err());
        assert!(StorageConfig {
            user_data_mb: 0,
            cache_mb: 4
        }
        .validate()
        .is_err());
    }

    #[test]
    fn defaults_are_valid() {
        let config = AppConfig::default();
        config.validate().expect("default config");
        assert_eq!(config.adb_port, DEFAULT_ADB_PORT);
        assert_eq!(config.renderer, RendererKind::Angle);
        assert_eq!(config.accel, AccelKind::Whpx);
        assert_eq!(config.translation_layer, TranslationLayer::None);
    }

    #[test]
    fn json_uses_camel_case_and_round_trips() {
        let config = AppConfig::default();
        let json = serde_json::to_string(&config).expect("serialize");
        assert!(json.contains("\"ramMb\""));
        assert!(json.contains("\"translationLayer\""));
        let back: AppConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, config);
    }

    #[test]
    fn partial_config_uses_defaults() {
        let config: AppConfig = serde_json::from_str(r#"{ "ramMb": 2048 }"#).expect("partial");
        assert_eq!(config.ram_mb, 2048);
        assert_eq!(config.cpu_cores, AppConfig::default().cpu_cores);
    }

    #[test]
    fn rejects_out_of_range_values() {
        assert!(AppConfig {
            ram_mb: 128,
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(AppConfig {
            cpu_cores: 0,
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(AppConfig {
            adb_port: 80,
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(AppConfig {
            resolution: Resolution {
                width: 100,
                ..Default::default()
            },
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(AppConfig {
            extra_qemu_args: vec!["   ".into()],
            ..Default::default()
        }
        .validate()
        .is_err());
    }

    #[test]
    fn translation_layer_names_match_installer_layout() {
        assert_eq!(TranslationLayer::Houdini.directory_name(), Some("houdini"));
        assert_eq!(TranslationLayer::LibNdk.directory_name(), Some("libndk"));
        assert_eq!(TranslationLayer::None.directory_name(), None);
        let parsed: TranslationLayer = serde_json::from_str("\"libndk\"").expect("libndk");
        assert_eq!(parsed, TranslationLayer::LibNdk);
    }
}
