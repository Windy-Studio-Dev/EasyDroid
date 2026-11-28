// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

//! Persistent, user-editable configuration. The frontend reads and writes the
//! same struct, so field names are stable camelCase JSON.

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::paths::AppPaths;

pub const DEFAULT_ADB_PORT: u16 = 5555;

/// Default key bindings for the emulator window: the Android navigation keys
/// plus a few convenience shortcuts. Keys are host keyboard names; values are
/// Android keycodes understood by `adb shell input keyevent`.
fn default_key_map() -> Vec<KeyBinding> {
    let defaults = [
        ("Escape", "KEYCODE_BACK"),
        ("F2", "KEYCODE_HOME"),
        ("F3", "KEYCODE_APP_SWITCH"),
        ("F4", "KEYCODE_MENU"),
        ("F5", "KEYCODE_POWER"),
        ("F6", "KEYCODE_VOLUME_UP"),
        ("F7", "KEYCODE_VOLUME_DOWN"),
        ("F8", "KEYCODE_WAKEUP"),
    ];
    defaults
        .into_iter()
        .enumerate()
        .map(|(index, (key, keycode))| KeyBinding {
            key: key.to_string(),
            keycode: keycode.to_string(),
            // Lay the default buttons out along the right edge.
            x: 92.0,
            y: 20.0 + index as f32 * 8.0,
        })
        .collect()
}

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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeyBinding {
    /// Keyboard key that triggers the action, e.g. `W`, `Space`, `F1`.
    pub key: String,
    /// Android key event name, e.g. `KEYCODE_BACK`.
    pub keycode: String,
    /// Where the button sits over the emulator window, in percent of width and
    /// height (0-100). The UI places it there while the emulator runs.
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
}

impl KeyBinding {
    pub fn validate(&self) -> CoreResult<()> {
        let key = self.key.trim();
        if key.is_empty() || key.len() > 32 || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(CoreError::InvalidConfig(
                "key bindings need a short alphanumeric key name".into(),
            ));
        }
        let keycode = self.keycode.trim();
        if !keycode.starts_with("KEYCODE_")
            || keycode.len() > 48
            || !keycode
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            return Err(CoreError::InvalidConfig(
                "key bindings need an Android KEYCODE_* name".into(),
            ));
        }
        if !(0.0..=100.0).contains(&self.x) || !(0.0..=100.0).contains(&self.y) {
            return Err(CoreError::InvalidConfig(
                "key overlay positions must be between 0 and 100 percent".into(),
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
    /// Host-key → Android keycode mappings sent through adb while running.
    pub key_map: Vec<KeyBinding>,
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
            key_map: default_key_map(),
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
        if self.key_map.len() > 64 {
            return Err(CoreError::InvalidConfig(
                "at most 64 key bindings are supported".into(),
            ));
        }
        let mut seen = std::collections::HashSet::new();
        for binding in &self.key_map {
            binding.validate()?;
            if !seen.insert(binding.key.to_ascii_lowercase()) {
                return Err(CoreError::InvalidConfig(format!(
                    "duplicate key binding for {}",
                    binding.key
                )));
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
