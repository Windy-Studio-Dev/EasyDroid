// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Plugin discovery, enable/disable persistence and staged installation.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{PluginError, PluginResult};
use crate::manifest::PluginManifest;

pub const MAX_PLUGIN_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_PLUGIN_FILES: usize = 4096;
const MAX_DEPTH: usize = 8;
const STATE_FILE: &str = "state.json";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugin {
    pub manifest: PluginManifest,
    pub dir: PathBuf,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrokenPlugin {
    pub dir: PathBuf,
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCatalog {
    pub plugins: Vec<InstalledPlugin>,
    pub broken: Vec<BrokenPlugin>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StateFile {
    version: u32,
    enabled: Vec<String>,
}

impl Default for StateFile {
    fn default() -> Self {
        Self {
            version: 1,
            enabled: Vec::new(),
        }
    }
}

/// Owns the plugin directory and its enable/disable state file.
#[derive(Debug, Clone)]
pub struct PluginStore {
    root: PathBuf,
}

impl PluginStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn state_path(&self) -> PathBuf {
        self.root.join(STATE_FILE)
    }

    /// Scans the plugin directory. Broken plugins are reported instead of
    /// being silently ignored, so the UI can explain what went wrong.
    pub fn catalog(&self) -> PluginResult<PluginCatalog> {
        std::fs::create_dir_all(&self.root).map_err(|e| PluginError::io(&self.root, e))?;

        let mut catalog = PluginCatalog::default();
        let state = match self.read_state() {
            Ok(state) => state,
            Err(error) => {
                catalog.warnings.push(format!(
                    "plugin state could not be read ({error}); all plugins are shown as disabled"
                ));
                StateFile::default()
            }
        };
        let enabled: BTreeSet<&str> = state.enabled.iter().map(String::as_str).collect();

        let mut dirs = Vec::new();
        for entry in std::fs::read_dir(&self.root).map_err(|e| PluginError::io(&self.root, e))? {
            let entry = entry.map_err(|e| PluginError::io(&self.root, e))?;
            let file_type = entry
                .file_type()
                .map_err(|e| PluginError::io(entry.path(), e))?;
            if file_type.is_symlink() {
                catalog.broken.push(BrokenPlugin {
                    dir: entry.path(),
                    error: "symlinked plugin directories are not supported".into(),
                });
                continue;
            }
            if file_type.is_dir() {
                dirs.push(entry.path());
            }
        }
        dirs.sort();

        let mut seen_ids = BTreeSet::new();
        for dir in dirs {
            match PluginManifest::load(&dir).and_then(|manifest| {
                manifest.validate_for_dir(&dir)?;
                Ok(manifest)
            }) {
                Ok(manifest) => {
                    if !seen_ids.insert(manifest.id.clone()) {
                        catalog.broken.push(BrokenPlugin {
                            dir,
                            error: format!("duplicate plugin id {:?}", manifest.id),
                        });
                        continue;
                    }
                    catalog.plugins.push(InstalledPlugin {
                        enabled: enabled.contains(manifest.id.as_str()),
                        manifest,
                        dir,
                    });
                }
                Err(error) => catalog.broken.push(BrokenPlugin {
                    dir,
                    error: error.to_string(),
                }),
            }
        }

        catalog
            .plugins
            .sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        Ok(catalog)
    }

    /// Persists the enabled flag. The plugin must already exist on disk.
    pub fn set_enabled(&self, id: &str, enabled: bool) -> PluginResult<()> {
        let dir = self.root.join(id);
        if !dir.is_dir() {
            return Err(PluginError::NotFound(id.to_string()));
        }
        let mut state = self.read_state().unwrap_or_default();
        state.enabled.retain(|entry| entry != id);
        if enabled {
            state.enabled.push(id.to_string());
        }
        state.enabled.sort();
        state.enabled.dedup();
        self.write_state(&state)
    }

    /// Copies a plugin folder into the store using a staging directory, then
    /// atomically swaps it in. The source is never modified.
    pub fn install(&self, source: &Path, overwrite: bool) -> PluginResult<InstalledPlugin> {
        if !source.is_dir() {
            return Err(PluginError::Invalid(format!(
                "{} is not a directory",
                source.display()
            )));
        }
        std::fs::create_dir_all(&self.root).map_err(|e| PluginError::io(&self.root, e))?;
        let canonical_source =
            std::fs::canonicalize(source).map_err(|e| PluginError::io(source, e))?;
        let canonical_root =
            std::fs::canonicalize(&self.root).map_err(|e| PluginError::io(&self.root, e))?;
        if canonical_source.starts_with(&canonical_root) {
            return Err(PluginError::Invalid(
                "install the plugin from outside the EasyDroid plugin directory".into(),
            ));
        }

        let manifest = PluginManifest::load(&canonical_source)?;
        manifest.validate_for_dir(&canonical_source)?;

        let staging = self.root.join(format!(
            ".install-{}-{}-{}",
            std::process::id(),
            monotonic_nonce(),
            manifest.id
        ));
        let dest = self.root.join(&manifest.id);

        let result = (|| -> PluginResult<()> {
            let mut budget = CopyBudget::default();
            copy_tree(&canonical_source, &staging, 0, &mut budget)?;
            let copied = PluginManifest::load(&staging)?;
            copied.validate_for_dir(&staging)?;
            if copied.id != manifest.id {
                return Err(PluginError::Invalid(
                    "manifest changed while installing".into(),
                ));
            }
            swap_into_place(&staging, &dest, overwrite)?;
            Ok(())
        })();

        if let Err(error) = result {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error);
        }

        let installed_manifest = PluginManifest::load(&dest)?;
        let mut state = self.read_state().unwrap_or_default();
        if !state
            .enabled
            .iter()
            .any(|entry| entry == &installed_manifest.id)
        {
            state.enabled.push(installed_manifest.id.clone());
        }
        state.enabled.sort();
        state.enabled.dedup();
        self.write_state(&state)?;

        Ok(InstalledPlugin {
            manifest: installed_manifest,
            dir: dest,
            enabled: true,
        })
    }

    fn read_state(&self) -> PluginResult<StateFile> {
        let path = self.state_path();
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|source| PluginError::Parse {
                path: path.clone(),
                source,
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(StateFile::default()),
            Err(error) => Err(PluginError::io(&path, error)),
        }
    }

    fn write_state(&self, state: &StateFile) -> PluginResult<()> {
        std::fs::create_dir_all(&self.root).map_err(|e| PluginError::io(&self.root, e))?;
        let path = self.state_path();
        let temp = self.root.join(format!(
            ".state-{}-{}.tmp",
            std::process::id(),
            monotonic_nonce()
        ));
        let bytes = serde_json::to_vec_pretty(state)
            .map_err(|e| PluginError::Invalid(format!("could not serialize plugin state: {e}")))?;
        std::fs::write(&temp, bytes).map_err(|e| PluginError::io(&temp, e))?;
        // Windows cannot rename over an existing file, so remove first. The
        // window is tiny and the state is recreatable, so this is acceptable.
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| PluginError::io(&path, e))?;
        }
        std::fs::rename(&temp, &path).map_err(|e| PluginError::io(&path, e))?;
        Ok(())
    }
}

fn monotonic_nonce() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default()
}

#[derive(Debug, Default)]
struct CopyBudget {
    files: usize,
    bytes: u64,
}

fn copy_tree(
    source: &Path,
    destination: &Path,
    depth: usize,
    budget: &mut CopyBudget,
) -> PluginResult<()> {
    if depth > MAX_DEPTH {
        return Err(PluginError::Invalid(format!(
            "plugin directory is nested too deeply (limit {MAX_DEPTH})"
        )));
    }
    std::fs::create_dir_all(destination).map_err(|e| PluginError::io(destination, e))?;
    for entry in std::fs::read_dir(source).map_err(|e| PluginError::io(source, e))? {
        let entry = entry.map_err(|e| PluginError::io(source, e))?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|e| PluginError::io(&path, e))?;
        if file_type.is_symlink() {
            return Err(PluginError::UnsafePath(format!(
                "plugin contains a symlink: {}",
                path.display()
            )));
        }
        let target = destination.join(entry.file_name());
        if file_type.is_dir() {
            copy_tree(&path, &target, depth + 1, budget)?;
        } else if file_type.is_file() {
            budget.files += 1;
            let metadata = entry.metadata().map_err(|e| PluginError::io(&path, e))?;
            budget.bytes = budget.bytes.saturating_add(metadata.len());
            if budget.files > MAX_PLUGIN_FILES {
                return Err(PluginError::Invalid(format!(
                    "plugin contains more than {MAX_PLUGIN_FILES} files"
                )));
            }
            if budget.bytes > MAX_PLUGIN_BYTES {
                return Err(PluginError::Invalid(format!(
                    "plugin is larger than {} MiB",
                    MAX_PLUGIN_BYTES / 1024 / 1024
                )));
            }
            std::fs::copy(&path, &target).map_err(|e| PluginError::io(&target, e))?;
        }
    }
    Ok(())
}

fn swap_into_place(staging: &Path, dest: &Path, overwrite: bool) -> PluginResult<()> {
    if dest.exists() {
        if !overwrite {
            return Err(PluginError::AlreadyInstalled(dest.to_path_buf()));
        }
        let name = dest
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "plugin".into());
        let backup = dest
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(format!(".{name}.backup-{}", monotonic_nonce()));
        std::fs::rename(dest, &backup).map_err(|e| PluginError::io(dest, e))?;
        match std::fs::rename(staging, dest) {
            Ok(()) => {
                let _ = std::fs::remove_dir_all(&backup);
            }
            Err(error) => {
                let _ = std::fs::rename(&backup, dest);
                return Err(PluginError::io(dest, error));
            }
        }
    } else {
        std::fs::rename(staging, dest).map_err(|e| PluginError::io(dest, e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_plugin(dir: &Path, id: &str, body: &str) {
        std::fs::create_dir_all(dir).expect("plugin dir");
        let manifest = serde_json::json!({
            "id": id,
            "name": "Test plugin",
            "version": "1.0.0",
            "apiVersion": 1,
            "entry": "ui/main.js",
            "permissions": ["emulator_logs"]
        });
        std::fs::write(
            dir.join(crate::MANIFEST_FILE),
            serde_json::to_vec_pretty(&manifest).expect("manifest json"),
        )
        .expect("manifest");
        std::fs::create_dir_all(dir.join("ui")).expect("ui dir");
        std::fs::write(dir.join("ui/main.js"), body).expect("entry");
    }

    #[test]
    fn catalog_lists_valid_and_broken_plugins() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("plugins");
        let store = PluginStore::new(&root);
        write_plugin(
            &root.join("dev.example.alpha"),
            "dev.example.alpha",
            "export default {}",
        );
        write_plugin(
            &root.join("dev.example.beta"),
            "dev.example.beta",
            "export default {}",
        );
        std::fs::create_dir_all(root.join("broken")).expect("broken dir");
        std::fs::write(root.join("broken").join(crate::MANIFEST_FILE), "{not json")
            .expect("broken");

        let catalog = store.catalog().expect("catalog");
        assert_eq!(catalog.plugins.len(), 2);
        assert_eq!(catalog.plugins[0].manifest.id, "dev.example.alpha");
        assert!(!catalog.plugins[0].enabled);
        assert_eq!(catalog.broken.len(), 1);
    }

    #[test]
    fn enabled_state_persists() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("plugins");
        write_plugin(
            &root.join("dev.example.alpha"),
            "dev.example.alpha",
            "export default {}",
        );
        let store = PluginStore::new(&root);
        store
            .set_enabled("dev.example.alpha", true)
            .expect("enable");

        let reloaded = PluginStore::new(&root);
        let catalog = reloaded.catalog().expect("catalog");
        assert!(catalog.plugins[0].enabled);
        assert!(catalog.warnings.is_empty());

        store
            .set_enabled("dev.example.alpha", false)
            .expect("disable");
        let catalog = store.catalog().expect("catalog");
        assert!(!catalog.plugins[0].enabled);
    }

    #[test]
    fn enabling_unknown_plugin_fails() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = PluginStore::new(temp.path().join("plugins"));
        assert!(matches!(
            store.set_enabled("dev.example.missing", true),
            Err(PluginError::NotFound(_))
        ));
    }

    #[test]
    fn installs_plugin_and_enables_it() {
        let temp = tempfile::tempdir().expect("tempdir");
        let source = temp.path().join("source");
        write_plugin(&source, "dev.example.alpha", "export default {}");
        let store = PluginStore::new(temp.path().join("plugins"));

        let installed = store.install(&source, false).expect("install");
        assert_eq!(installed.manifest.id, "dev.example.alpha");
        assert!(installed.enabled);
        assert!(installed.dir.join("ui/main.js").is_file());

        let catalog = store.catalog().expect("catalog");
        assert_eq!(catalog.plugins.len(), 1);
        assert!(catalog.plugins[0].enabled);
        assert!(catalog.broken.is_empty());
    }

    #[test]
    fn install_refuses_overwrite_and_can_replace() {
        let temp = tempfile::tempdir().expect("tempdir");
        let source = temp.path().join("source");
        write_plugin(&source, "dev.example.alpha", "export const v = 1;");
        let store = PluginStore::new(temp.path().join("plugins"));
        store.install(&source, false).expect("install");

        let error = store.install(&source, false).unwrap_err();
        assert!(matches!(error, PluginError::AlreadyInstalled(_)));

        std::fs::write(source.join("ui/main.js"), "export const v = 2;").expect("new body");
        store.install(&source, true).expect("overwrite");
        let body =
            std::fs::read_to_string(store.root().join("dev.example.alpha").join("ui/main.js"))
                .expect("read");
        assert!(body.contains("v = 2"));
    }

    #[test]
    fn install_rejects_source_inside_plugin_root() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("plugins");
        let source = root.join("dev.example.alpha");
        write_plugin(&source, "dev.example.alpha", "export default {}");
        let store = PluginStore::new(&root);
        assert!(store.install(&source, false).is_err());
    }

    #[test]
    fn duplicate_ids_are_reported() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("plugins");
        write_plugin(&root.join("first"), "dev.example.dupe", "export default {}");
        write_plugin(
            &root.join("second"),
            "dev.example.dupe",
            "export default {}",
        );
        let catalog = PluginStore::new(&root).catalog().expect("catalog");
        assert_eq!(catalog.plugins.len(), 1);
        assert_eq!(catalog.broken.len(), 1);
        assert!(catalog.broken[0].error.contains("duplicate"));
    }
}
