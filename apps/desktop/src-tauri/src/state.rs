// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

//! Process-wide state shared by Tauri commands. Locks are deliberately small:
//! configuration and the emulator child are the only mutable pieces.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use easydroid_core::{AppConfig, AppPaths, EmulatorProcess, EmulatorStatus};
use easydroid_plugin::{Permission, PluginManifest, PluginStore};

use rand::distributions::Alphanumeric;
use rand::Rng;

#[derive(Debug, Clone)]
pub struct Grant {
    pub plugin_id: String,
    pub permissions: Vec<Permission>,
}

pub struct AppState {
    pub paths: AppPaths,
    pub plugins: PluginStore,
    pub startup_warnings: Vec<String>,
    pub reports_root: Option<PathBuf>,
    config: Mutex<AppConfig>,
    emulator: Mutex<EmulatorProcess>,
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
            paths,
            startup_warnings: warnings,
            reports_root: find_reports_root(),
            config: Mutex::new(config),
            emulator: Mutex::new(EmulatorProcess::new()),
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

/// Locates the development checkout of the Python analyzer so `cargo tauri
/// dev` works without installing the wheel. Packaged builds set
/// `EASYDROID_REPORTS_ROOT` or bundle an installed/sidecar interpreter.
pub fn find_reports_root() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("EASYDROID_REPORTS_ROOT") {
        let candidate = PathBuf::from(value);
        if candidate
            .join("easydroid_reports")
            .join("__init__.py")
            .is_file()
        {
            return Some(candidate);
        }
    }

    let mut starts = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            starts.push(parent.to_path_buf());
        }
    }
    for start in starts {
        for ancestor in start.ancestors().take(9) {
            let candidate = ancestor.join("python");
            if candidate
                .join("easydroid_reports")
                .join("__init__.py")
                .is_file()
            {
                return Some(candidate);
            }
        }
    }
    None
}
