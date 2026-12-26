// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Persistent, user-editable configuration. The frontend reads and writes the
//! same struct, so field names are stable camelCase JSON.

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::keymap::KeyMapConfig;
use crate::paths::AppPaths;

pub const DEFAULT_ADB_PORT: u16 = 5555;

/// Android API level of the system image this build targets.
///
/// **Android 12 (API 31)**, not 15. libhoudini and libndk — the ARM translation
/// layers this project relies on for ARM-only apps — target Android 11/12 and
/// are not reliable on 15. The guest also stays on dynamic-partition semantics
/// that the shipped image set actually satisfies at this level.
///
/// Changing this requires a fresh image download and a rebuilt AVD.
pub const DEFAULT_ANDROID_API: u32 = 31;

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

/// Bounds enforced by [`Resolution::validate`].
///
/// The crosvm launch spec clamps to the same bounds because it can also be
/// called directly (and in tests) with a config snapshot that has not been
/// through the command layer's validation. Keeping one set of constants stops
/// validation and launch-spec clamping from drifting apart.
pub const RESOLUTION_MIN_WIDTH: u32 = 320;
pub const RESOLUTION_MAX_WIDTH: u32 = 3840;
pub const RESOLUTION_MIN_HEIGHT: u32 = 320;
pub const RESOLUTION_MAX_HEIGHT: u32 = 2160;
pub const RESOLUTION_MIN_DPI: u32 = 120;
pub const RESOLUTION_MAX_DPI: u32 = 640;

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
        if !(RESOLUTION_MIN_WIDTH..=RESOLUTION_MAX_WIDTH).contains(&self.width) {
            return Err(CoreError::InvalidConfig(format!(
                "resolution width must be between {RESOLUTION_MIN_WIDTH} and {RESOLUTION_MAX_WIDTH}"
            )));
        }
        if !(RESOLUTION_MIN_HEIGHT..=RESOLUTION_MAX_HEIGHT).contains(&self.height) {
            return Err(CoreError::InvalidConfig(format!(
                "resolution height must be between {RESOLUTION_MIN_HEIGHT} and {RESOLUTION_MAX_HEIGHT}"
            )));
        }
        if !(RESOLUTION_MIN_DPI..=RESOLUTION_MAX_DPI).contains(&self.dpi) {
            return Err(CoreError::InvalidConfig(format!(
                "resolution dpi must be between {RESOLUTION_MIN_DPI} and {RESOLUTION_MAX_DPI}"
            )));
        }
        Ok(())
    }

    /// Clamp width, height and dpi into the range accepted by [`Self::validate`].
    ///
    /// The crosvm backend uses this so the host window, the multi-touch range
    /// and the guest HWC display mode always receive the same valid numbers.
    pub fn clamped(&self) -> Self {
        Self {
            width: self.width.clamp(RESOLUTION_MIN_WIDTH, RESOLUTION_MAX_WIDTH),
            height: self
                .height
                .clamp(RESOLUTION_MIN_HEIGHT, RESOLUTION_MAX_HEIGHT),
            dpi: self.dpi.clamp(RESOLUTION_MIN_DPI, RESOLUTION_MAX_DPI),
        }
    }
}

/// Guest RAM presets (MiB) offered by the crosvm backend, lightest first.
///
/// crosvm's guest memory is host-backed, so on a 16 GB Windows host a 4 GB
/// guest leaves little headroom once gfxstream/GPU buffers and the desktop app
/// are accounted for. The UI should offer exactly these values; the existing
/// `ramMb` setting stays the single stored value so old config files still
/// load. Values between [`CROSVM_MIN_MEMORY_MB`] and the lightest preset
/// (currently 1024 and 1536) are still accepted by the launch spec for
/// experiments, but are deliberately not offered in the UI until validated.
///
/// Measured 2026-12-25 at 2048 MiB (hardware-Vulkan run, warm userdata): the
/// guest reached Lawnchair focus and still had 1262 MiB available with
/// swap_in = swap_out = 0, and no lmkd kill or kernel OOM was logged (see
/// `D:\crosvm-exp\memtest-lowmem\REPORT-lowmem.md`). The RenderThread SEGVs in
/// that run also occur at 4096: they are the guest-Vulkan ASG-ring bug, not
/// memory pressure. 2048 has not been re-measured with the current default
/// renderer (guest GLES + host ANGLE, `EASYDROID_POST_MODE=blit`), which does
/// not use that ASG path.
///
/// Do not add zram as a low-memory safety net: enabling it panics the 5.10
/// guest kernel in `do_swap_page` under crosvm (`docs/graphics-stack.md`), and
/// the shared vendor init.rc already has `swapon_all` removed. For host-side
/// relief, the experimental `EASYDROID_CROSVM_INIT_MEM_MB` balloon switch in
/// `emulator.rs` boots with less usable RAM while keeping `-m` as the ceiling.
pub const CROSVM_MEMORY_PRESETS_MB: [u32; 3] = [2048, 3072, 4096];

/// Smallest and largest guest RAM (MiB) the crosvm launch spec will pass.
pub const CROSVM_MIN_MEMORY_MB: u32 = 1024;
pub const CROSVM_MAX_MEMORY_MB: u32 = CROSVM_MEMORY_PRESETS_MB[CROSVM_MEMORY_PRESETS_MB.len() - 1];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct AppConfig {
    pub ram_mb: u32,
    pub cpu_cores: u32,
    pub resolution: Resolution,
    pub renderer: RendererKind,
    pub accel: AccelKind,
    pub adb_port: u16,
    /// Whether the adb development channel is on. When off, no `adb` server is
    /// started and no host port is forwarded; the screen and the key overlay
    /// still work because both are QEMU-native.
    pub adb_enabled: bool,
    pub headless: bool,
    /// Overrides the bundled `qemu-system-x86_64.exe` location.
    pub qemu_path: Option<String>,
    /// Overrides `<data>/images` (useful when images live on a large disk).
    pub image_dir: Option<String>,
    pub extra_qemu_args: Vec<String>,
    /// On-screen key mapping: schemes, overlay visibility and sensitivity.
    pub key_map: KeyMapConfig,
    /// Disk partition sizing for the AVD.
    pub storage: StorageConfig,
    /// Android API level of the installed system image.
    pub android_api: u32,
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageConfig {
    /// `userdata` partition size in MiB, or 0 for automatic.
    pub user_data_mb: u32,
    /// `cache` partition size in MiB, or 0 for automatic.
    pub cache_mb: u32,
}

impl StorageConfig {
    /// Smallest userdata the emulator launcher will honour.
    ///
    /// Writing a smaller value is pointless: the launcher rewrites
    /// `disk.dataPartition.size` to its own 6 GiB default. Measured on emulator
    /// 37.4.2.0 by setting `2047M` and observing it become `6442450944`.
    pub const MIN_USER_DATA_MB: u32 = 6144;
    /// Upper bound we allow; the launcher accepts any value above the minimum.
    pub const MAX_USER_DATA_MB: u32 = 65536;
    /// Fallback when neither the user nor the heuristic picks a size.
    pub const DEFAULT_USER_DATA_MB: u32 = 6144;
    pub const DEFAULT_CACHE_MB: u32 = 66;

    /// Resolve the userdata size for this AVD, in MiB.
    ///
    /// "Automatic" means the launcher's own 6 GiB floor, not a size scaled to the
    /// host disk: scaling up silently created a 64 GiB sparse image on a roomy
    /// drive, which is neither what a user expects from "automatic" nor free on
    /// filesystems that do not support sparse files. Bigger values are an
    /// explicit choice.
    pub fn resolved_user_data_mb(&self, free_mb: Option<u64>) -> u32 {
        if self.user_data_mb >= Self::MIN_USER_DATA_MB {
            return self.user_data_mb.min(Self::MAX_USER_DATA_MB);
        }
        // Automatic: the launcher default, unless the disk cannot hold it.
        match free_mb {
            Some(free) if free < u64::from(Self::MIN_USER_DATA_MB) => Self::MIN_USER_DATA_MB,
            _ => Self::DEFAULT_USER_DATA_MB,
        }
    }

    /// The userdata size the launcher expects, in **bytes**.
    ///
    /// `config.ini` is written in bytes because `"2047M"` is silently ignored
    /// and replaced by the default.
    pub fn user_data_bytes(&self, free_mb: Option<u64>) -> u64 {
        u64::from(self.resolved_user_data_mb(free_mb)) * 1024 * 1024
    }

    pub fn resolved_cache_mb(&self) -> u32 {
        if self.cache_mb > 0 {
            self.cache_mb.min(512)
        } else {
            Self::DEFAULT_CACHE_MB
        }
    }

    pub fn validate(&self) -> CoreResult<()> {
        if self.user_data_mb != 0
            && !(Self::MIN_USER_DATA_MB..=Self::MAX_USER_DATA_MB).contains(&self.user_data_mb)
        {
            return Err(CoreError::InvalidConfig(format!(
                "userdata partition must be 0 (automatic) or between {} and {} MiB; \
                 the emulator clamps smaller values to its own {} MiB default",
                Self::MIN_USER_DATA_MB,
                Self::MAX_USER_DATA_MB,
                Self::DEFAULT_USER_DATA_MB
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
            // 3072 MiB is the lowest value verified end-to-end on a VM so far
            // (2026-12-26, hardware Vulkan at the time: Launcher focus OK, 0
            // RenderThread SEGV; 4096 showed 8 SEGV_ACCERR in that setup).
            // 2048 also reached Launcher but has not been re-run with the
            // current default renderer (guest GLES + host ANGLE), so the
            // default stays at 3072 until that low-memory run lands.
            ram_mb: 3072,
            cpu_cores: 4,
            resolution: Resolution::default(),
            renderer: RendererKind::default(),
            accel: AccelKind::default(),
            adb_port: DEFAULT_ADB_PORT,
            adb_enabled: true,
            headless: false,
            qemu_path: None,
            image_dir: None,
            extra_qemu_args: Vec::new(),
            key_map: KeyMapConfig::default(),
            storage: StorageConfig::default(),
            android_api: DEFAULT_ANDROID_API,
        }
    }
}

impl AppConfig {
    /// Guest RAM (MiB) to pass to crosvm as `-m`.
    ///
    /// The crosvm backend supports 1024..4096 MiB; values outside it (the
    /// shared config still accepts up to 64 GiB for QEMU) are clamped instead
    /// of rejected, matching the previous behaviour for values above 4096.
    /// The settings UI offers [`CROSVM_MEMORY_PRESETS_MB`] (2048/3072/4096).
    pub fn crosvm_memory_mb(&self) -> u32 {
        self.ram_mb
            .clamp(CROSVM_MIN_MEMORY_MB, CROSVM_MAX_MEMORY_MB)
    }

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
        if !(21..=35).contains(&self.android_api) {
            return Err(CoreError::InvalidConfig(
                "androidApi must be between 21 and 35".into(),
            ));
        }
        // translationLayer is retained only for reading older config files; the
        // ARM bridge is now baked into the system image at build time, so there
        // is no runtime compatibility check left to do here.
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
        // Automatic takes the launcher's 6 GiB floor when there is room.
        assert_eq!(
            storage.resolved_user_data_mb(Some(500_000)),
            StorageConfig::DEFAULT_USER_DATA_MB
        );
        // On a tight drive it must not shrink below the launcher's minimum.
        assert_eq!(
            storage.resolved_user_data_mb(Some(6000)),
            StorageConfig::MIN_USER_DATA_MB
        );
        assert_eq!(
            storage.resolved_user_data_mb(Some(100)),
            StorageConfig::MIN_USER_DATA_MB
        );
        assert_eq!(storage.resolved_cache_mb(), 66);
    }

    #[test]
    fn storage_grows_with_free_space_above_the_floor() {
        let storage = StorageConfig::default();
        // Automatic stays at the launcher default no matter how much room there
        // is: it must not silently create a 64 GiB image on a big drive.
        assert_eq!(
            storage.resolved_user_data_mb(Some(100 * 1024)),
            StorageConfig::DEFAULT_USER_DATA_MB
        );
        assert_eq!(
            storage.user_data_bytes(Some(100 * 1024)),
            u64::from(StorageConfig::DEFAULT_USER_DATA_MB) * 1024 * 1024
        );
        // An explicit larger size is honoured.
        let bigger = StorageConfig {
            user_data_mb: 16_384,
            cache_mb: 0,
        };
        bigger.validate().expect("valid");
        assert_eq!(bigger.resolved_user_data_mb(Some(500_000)), 16_384);
    }

    #[test]
    fn storage_explicit_size_is_respected_and_capped() {
        let storage = StorageConfig {
            user_data_mb: 8192,
            cache_mb: 128,
        };
        storage.validate().expect("valid");
        assert_eq!(storage.resolved_user_data_mb(Some(500_000)), 8192);
        assert_eq!(storage.resolved_cache_mb(), 128);

        // Above our ceiling is rejected outright rather than silently capped:
        // a setting that does not take effect should not look accepted.
        let huge = StorageConfig {
            user_data_mb: 200_000,
            cache_mb: 0,
        };
        assert!(huge.validate().is_err());
    }

    #[test]
    fn storage_rejects_invalid_sizes() {
        // Below the emulator's floor: it would be silently clamped to 6 GiB, so
        // reject it instead of pretending it took effect.
        assert!(StorageConfig {
            user_data_mb: 1024,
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
    }

    #[test]
    fn json_uses_camel_case_and_round_trips() {
        let config = AppConfig::default();
        let json = serde_json::to_string(&config).expect("serialize");
        assert!(json.contains("\"ramMb\""));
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
    fn crosvm_memory_is_clamped_to_the_preset_range() {
        assert_eq!(CROSVM_MEMORY_PRESETS_MB, [2048, 3072, 4096]);
        assert_eq!(CROSVM_MIN_MEMORY_MB, 1024);
        assert_eq!(CROSVM_MAX_MEMORY_MB, 4096);
        let mut config = AppConfig::default();
        for (requested, expected) in [
            (256, 1024),
            (1024, 1024),
            (2048, 2048),
            (3072, 3072),
            (4096, 4096),
            (6144, 4096),
            (16384, 4096),
        ] {
            config.ram_mb = requested;
            assert_eq!(
                config.crosvm_memory_mb(),
                expected,
                "requested {requested} MiB"
            );
        }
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
    fn resolution_clamp_uses_the_same_bounds_as_validation() {
        for ((width, height, dpi), (want_w, want_h, want_dpi)) in [
            ((0, 0, 0), (320, 320, 120)),
            ((100, 250, 119), (320, 320, 120)),
            ((320, 320, 120), (320, 320, 120)),
            ((1280, 720, 320), (1280, 720, 320)),
            ((3840, 2160, 640), (3840, 2160, 640)),
            ((3841, 2161, 641), (3840, 2160, 640)),
            ((9999, 9999, 9999), (3840, 2160, 640)),
        ] {
            let raw = Resolution { width, height, dpi };
            let clamped = raw.clamped();
            assert_eq!(
                (clamped.width, clamped.height, clamped.dpi),
                (want_w, want_h, want_dpi),
                "raw {raw:?}"
            );
            clamped.validate().expect("a clamped resolution is valid");
        }
    }

    #[test]
    fn resolution_validation_rejects_each_boundary_value() {
        for resolution in [
            Resolution {
                width: RESOLUTION_MIN_WIDTH - 1,
                ..Default::default()
            },
            Resolution {
                width: RESOLUTION_MAX_WIDTH + 1,
                ..Default::default()
            },
            Resolution {
                height: RESOLUTION_MIN_HEIGHT - 1,
                ..Default::default()
            },
            Resolution {
                height: RESOLUTION_MAX_HEIGHT + 1,
                ..Default::default()
            },
            Resolution {
                dpi: RESOLUTION_MIN_DPI - 1,
                ..Default::default()
            },
            Resolution {
                dpi: RESOLUTION_MAX_DPI + 1,
                ..Default::default()
            },
        ] {
            assert!(resolution.validate().is_err(), "{resolution:?}");
            resolution.clamped().validate().expect("clamped is valid");
        }
    }
}
