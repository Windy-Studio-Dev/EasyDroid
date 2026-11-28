// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Process-wide state shared by Tauri commands. Locks are deliberately small:
//! configuration, the emulator child and the input injector are the only
//! mutable pieces.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use easydroid_core::{
    AdbInput, AppConfig, AppPaths, EmulatorProcess, EmulatorStatus, ScrcpyProcess,
};
use easydroid_plugin::{Permission, PluginManifest, PluginStore};

use rand::distributions::Alphanumeric;
use rand::Rng;

use crate::hotkeys::HotkeyHandle;
use crate::overlay::OverlayController;

#[derive(Debug, Clone)]
pub struct Grant {
    pub plugin_id: String,
    pub permissions: Vec<Permission>,
}

pub struct AppState {
    pub paths: AppPaths,
    pub plugins: PluginStore,
    pub startup_warnings: Vec<String>,
    /// Always-on-top key overlay window.
    pub overlay: OverlayController,
    /// Global input capture + adb injection.
    pub hotkeys: HotkeyHandle,
    config: Mutex<AppConfig>,
    emulator: Mutex<EmulatorProcess>,
    display: Mutex<ScrcpyProcess>,
    adb: Mutex<AdbInput>,
    grants: Mutex<HashMap<String, Grant>>,
}

impl AppState {
    pub fn initialize() -> Result<Self, easydroid_core::CoreError> {
        let paths = AppPaths::discover()?;
        paths.ensure_layout()?;

        let config_path = paths.config_file();
        let mut warnings = Vec::new();
        let mut config = AppConfig::default();
        let mut config_exists = false;

        match std::fs::read(&config_path) {
            Ok(bytes) => {
                config_exists = true;
                match serde_json::from_slice::<AppConfig>(&bytes) {
                    Ok(parsed) => match parsed.validate() {
                        Ok(()) => config = parsed,
                        Err(error) => warnings.push(format!(
                            "config.json is invalid ({error}); using defaults for this session"
                        )),
                    },
                    Err(error) => warnings.push(format!(
                        "config.json could not be parsed ({error}); using defaults for this session"
                    )),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                config_exists = false;
            }
            Err(error) => warnings.push(format!(
                "config.json could not be read ({error}); using defaults for this session"
            )),
        }

        if !config_exists {
            if let Err(error) = write_config_file(&config_path, &config) {
                warnings.push(format!(
                    "could not create the default configuration: {error}"
                ));
            }
        }

        Ok(Self {
            plugins: PluginStore::new(paths.plugins_dir()),
            overlay: OverlayController::new(),
            hotkeys: HotkeyHandle::new(),
            paths,
            startup_warnings: warnings,
            config: Mutex::new(config),
            emulator: Mutex::new(EmulatorProcess::new()),
            display: Mutex::new(ScrcpyProcess::new()),
            adb: Mutex::new(AdbInput::new()),
            grants: Mutex::new(HashMap::new()),
        })
    }

    pub fn config(&self) -> Result<AppConfig, String> {
        self.config
            .lock()
            .map(|config| config.clone())
            .map_err(|_| lock_error("configuration"))
    }

    pub fn set_config(&self, config: AppConfig) -> Result<AppConfig, String> {
        config.validate().map_err(|error| error.to_string())?;
        write_config_file(&self.paths.config_file(), &config)?;
        let mut slot = self
            .config
            .lock()
            .map_err(|_| lock_error("configuration"))?;
        *slot = config.clone();
        Ok(config)
    }

    pub fn emulator(&self) -> Result<MutexGuard<'_, EmulatorProcess>, String> {
        self.emulator.lock().map_err(|_| lock_error("emulator"))
    }

    pub fn emulator_status(&self) -> Result<EmulatorStatus, String> {
        Ok(self.emulator()?.status())
    }

    pub fn display(&self) -> Result<MutexGuard<'_, ScrcpyProcess>, String> {
        self.display.lock().map_err(|_| lock_error("display"))
    }

    pub fn adb(&self) -> Result<MutexGuard<'_, AdbInput>, String> {
        self.adb.lock().map_err(|_| lock_error("adb"))
    }

    /// The adb serial for the configured backend.
    ///
    /// Google's Android Emulator registers its guest as `emulator-5554`; a
    /// standalone QEMU exposes adb through the `hostfwd` port instead. Getting
    /// this wrong makes scrcpy and key injection silently find nothing.
    pub fn adb_serial(&self) -> Result<String, String> {
        let config = self.config()?;
        let program = config.resolved_qemu_path(&self.paths);
        Ok(easydroid_core::adb_serial(&config, &program))
    }

    /// Issues a fresh capability token for one plugin, invalidating older
    /// tokens of the same plugin. The token is the only thing a plugin knows
    /// about the host; permissions are checked on every call.
    pub fn issue_token(&self, manifest: &PluginManifest) -> Result<String, String> {
        let mut grants = self
            .grants
            .lock()
            .map_err(|_| lock_error("plugin grants"))?;
        grants.retain(|_, grant| grant.plugin_id != manifest.id);
        let token: String = rand::thread_rng()
            .sample_iter(&Alphanumeric)
            .take(48)
            .map(char::from)
            .collect();
        grants.insert(
            token.clone(),
            Grant {
                plugin_id: manifest.id.clone(),
                permissions: manifest.permissions.clone(),
            },
        );
        Ok(token)
    }

    pub fn grant(&self, token: &str) -> Result<Grant, String> {
        let grants = self
            .grants
            .lock()
            .map_err(|_| lock_error("plugin grants"))?;
        grants
            .get(token)
            .cloned()
            .ok_or_else(|| "unknown or expired plugin token; reopen the plugin".to_string())
    }
}

fn lock_error(what: &str) -> String {
    format!("internal {what} lock is poisoned; restart EasyDroid")
}

fn write_config_file(path: &Path, config: &AppConfig) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(config)
        .map_err(|error| format!("could not serialize configuration: {error}"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    let temp = path.with_file_name("config.json.tmp");
    std::fs::write(&temp, bytes)
        .map_err(|error| format!("could not write {}: {error}", temp.display()))?;
    if path.exists() {
        std::fs::remove_file(path)
            .map_err(|error| format!("could not replace {}: {error}", path.display()))?;
    }
    std::fs::rename(&temp, path)
        .map_err(|error| format!("could not save {}: {error}", path.display()))?;
    Ok(())
}
