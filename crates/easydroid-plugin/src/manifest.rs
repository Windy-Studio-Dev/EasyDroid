// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Manifest format and validation. See `schemas/plugin.schema.json` for the
//! language-neutral schema and docs/plugins.md for the plugin API.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{PluginError, PluginResult};

/// Bump only for breaking plugin-API changes.
pub const SUPPORTED_API_VERSION: u32 = 1;

/// Files a plugin may load through the asset bridge (text only in v1).
pub const ALLOWED_ASSET_EXTENSIONS: &[&str] = &[
    "js", "mjs", "cjs", "css", "html", "json", "svg", "txt", "md",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Start/stop the emulator and change runtime configuration.
    EmulatorControl,
    /// Read the QEMU and serial logs.
    EmulatorLogs,
    /// Create error reports through the native Rust analyzer.
    ReportsCreate,
    /// Read text assets inside the plugin's own directory.
    StorageRead,
    /// Reserved for future network-backed plugins; not granted by default.
    NetworkAccess,
}

impl Permission {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EmulatorControl => "emulator_control",
            Self::EmulatorLogs => "emulator_logs",
            Self::ReportsCreate => "reports_create",
            Self::StorageRead => "storage_read",
            Self::NetworkAccess => "network_access",
        }
    }

    pub fn all() -> &'static [Permission] {
        &[
            Self::EmulatorControl,
            Self::EmulatorLogs,
            Self::ReportsCreate,
            Self::StorageRead,
            Self::NetworkAccess,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    /// Reverse-DNS identifier, lowercase, at least two segments, e.g.
    /// `dev.example.perf-overlay`.
    pub id: String,
    pub name: String,
    /// SemVer of the plugin itself.
    pub version: String,
    /// Plugin API version this plugin targets.
    pub api_version: u32,
    /// JavaScript entry point relative to the plugin root, e.g. `ui/main.js`.
    pub entry: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    /// Unknown keys are preserved so newer plugins do not lose data on a
    /// round trip; the schema documents the supported ones.
    #[serde(flatten, default)]
    pub extra: BTreeMap<String, Value>,
}

impl PluginManifest {
    pub fn load(dir: &Path) -> PluginResult<Self> {
        let path = dir.join(crate::MANIFEST_FILE);
        let bytes = std::fs::read(&path).map_err(|e| PluginError::io(&path, e))?;
        let manifest: Self =
            serde_json::from_slice(&bytes).map_err(|source| PluginError::Parse {
                path: path.clone(),
                source,
            })?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> PluginResult<()> {
        if !is_valid_plugin_id(&self.id) {
            return Err(PluginError::Invalid(format!(
                "id {:?} must be lowercase reverse-DNS (at least two dot-separated segments, letters/digits/'-'/'_', max 64 characters)",
                self.id
            )));
        }
        if self.name.trim().is_empty() || self.name.len() > 64 {
            return Err(PluginError::Invalid(
                "name must be non-empty and at most 64 characters".into(),
            ));
        }
        if Version::parse(&self.version).is_err() {
            return Err(PluginError::Invalid(format!(
                "version {:?} is not valid SemVer (for example 1.0.0)",
                self.version
            )));
        }
        if self.api_version != SUPPORTED_API_VERSION {
            return Err(PluginError::UnsupportedApiVersion {
                found: self.api_version,
                supported: SUPPORTED_API_VERSION,
            });
        }
        validate_entry_path(&self.entry)?;
        if self.entry.len() > 128 {
            return Err(PluginError::Invalid(
                "entry path must be at most 128 characters".into(),
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for permission in &self.permissions {
            if !seen.insert(*permission) {
                return Err(PluginError::Invalid(format!(
                    "permission {:?} is declared more than once",
                    permission.as_str()
                )));
            }
        }
        Ok(())
    }

    /// `validate` plus checks that require the plugin directory on disk.
    pub fn validate_for_dir(&self, dir: &Path) -> PluginResult<()> {
        self.validate()?;
        let entry = resolve_asset(dir, &self.entry)?;
        if !entry.is_file() {
            return Err(PluginError::MissingEntry(entry));
        }
        Ok(())
    }

    pub fn has_permission(&self, permission: Permission) -> bool {
        self.permissions.contains(&permission)
    }
}

fn is_valid_plugin_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 64 || !id.is_ascii() {
        return false;
    }
    let segments: Vec<&str> = id.split('.').collect();
    if segments.len() < 2 {
        return false;
    }
    segments.iter().all(|segment| {
        !segment.is_empty()
            && segment.len() <= 32
            && segment
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
            && !segment.starts_with('-')
            && !segment.ends_with('-')
    })
}

fn validate_entry_path(entry: &str) -> PluginResult<()> {
    if entry.trim().is_empty() {
        return Err(PluginError::Invalid("entry must not be empty".into()));
    }
    if entry.contains('\0') || entry.contains(':') {
        return Err(PluginError::UnsafePath(format!(
            "entry {entry:?} contains characters that are not allowed"
        )));
    }
    let path = Path::new(entry);
    if path.is_absolute() {
        return Err(PluginError::UnsafePath(format!(
            "entry {entry:?} must be relative"
        )));
    }
    for component in entry.split(['/', '\\']) {
        if component.is_empty() || component == "." || component == ".." {
            return Err(PluginError::UnsafePath(format!(
                "entry {entry:?} contains an empty or traversal component"
            )));
        }
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("js" | "mjs" | "cjs") => Ok(()),
        _ => Err(PluginError::Invalid(
            "entry must point to a .js, .mjs or .cjs file".into(),
        )),
    }
}

/// Resolves a plugin-relative path, refusing absolute paths, traversal and
/// symlinks that escape the plugin root. Only allow-listed text extensions
/// are reachable through the asset bridge.
pub fn resolve_asset(plugin_dir: &Path, relative: &str) -> PluginResult<PathBuf> {
    if relative.trim().is_empty() || relative.contains('\0') {
        return Err(PluginError::UnsafePath("asset path is empty".into()));
    }
    let relative_path = Path::new(relative);
    if relative_path.is_absolute() {
        return Err(PluginError::UnsafePath(format!(
            "asset path {relative:?} must be relative"
        )));
    }
    for component in relative_path.components() {
        match component {
            Component::Normal(_) => {}
            _ => {
                return Err(PluginError::UnsafePath(format!(
                    "asset path {relative:?} contains a traversal or prefix component"
                )));
            }
        }
    }
    let extension = relative_path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase);
    if !extension
        .as_deref()
        .is_some_and(|ext| ALLOWED_ASSET_EXTENSIONS.contains(&ext))
    {
        return Err(PluginError::UnsafePath(format!(
            "asset {relative:?} has a disallowed extension"
        )));
    }

    let canonical_root =
        std::fs::canonicalize(plugin_dir).map_err(|e| PluginError::io(plugin_dir, e))?;
    let candidate = plugin_dir.join(relative_path);
    let canonical_candidate =
        std::fs::canonicalize(&candidate).map_err(|e| PluginError::io(&candidate, e))?;
    if !canonical_candidate.starts_with(&canonical_root) {
        return Err(PluginError::UnsafePath(format!(
            "asset {relative:?} resolves outside the plugin directory"
        )));
    }
    if !canonical_candidate.is_file() {
        return Err(PluginError::MissingEntry(canonical_candidate));
    }
    Ok(canonical_candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> PluginManifest {
        PluginManifest {
            id: "dev.example.hello".into(),
            name: "Hello".into(),
            version: "1.0.0".into(),
            api_version: SUPPORTED_API_VERSION,
            entry: "ui/main.js".into(),
            description: None,
            author: None,
            homepage: None,
            license: Some("GPL-3.0-or-later".into()),
            permissions: vec![Permission::EmulatorLogs],
            extra: BTreeMap::new(),
        }
    }

    #[test]
    fn valid_manifest_passes() {
        base().validate().expect("valid");
    }

    #[test]
    fn rejects_bad_ids() {
        for id in [
            "singlesegment",
            "Upper.case",
            "a..b",
            ".leading",
            "trailing.",
            "a b",
            "a.b/../c",
        ] {
            let mut manifest = base();
            manifest.id = id.into();
            assert!(manifest.validate().is_err(), "{id} should be rejected");
        }
    }

    #[test]
    fn accepts_reasonable_ids() {
        for id in [
            "dev.example.hello",
            "org.easydroid.perf",
            "a.b",
            "io.github.x.y-2",
        ] {
            let mut manifest = base();
            manifest.id = id.into();
            assert!(manifest.validate().is_ok(), "{id} should be accepted");
        }
    }

    #[test]
    fn rejects_bad_versions_and_api_versions() {
        let mut manifest = base();
        manifest.version = "1.0".into();
        assert!(manifest.validate().is_err());

        let mut manifest = base();
        manifest.api_version = 99;
        assert!(matches!(
            manifest.validate(),
            Err(PluginError::UnsupportedApiVersion { .. })
        ));
    }

    #[test]
    fn rejects_traversal_entries() {
        for entry in [
            "../main.js",
            "/abs/main.js",
            "ui/../../x.js",
            "ui\\..\\x.js",
            "C:main.js",
        ] {
            let mut manifest = base();
            manifest.entry = entry.into();
            assert!(manifest.validate().is_err(), "{entry} should be rejected");
        }
    }

    #[test]
    fn rejects_non_javascript_entries() {
        let mut manifest = base();
        manifest.entry = "ui/main.wasm".into();
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn duplicate_permissions_are_rejected() {
        let mut manifest = base();
        manifest.permissions = vec![Permission::EmulatorLogs, Permission::EmulatorLogs];
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn unknown_fields_are_preserved() {
        let json = serde_json::json!({
            "id": "dev.example.hello",
            "name": "Hello",
            "version": "1.0.0",
            "apiVersion": 1,
            "entry": "main.js",
            "futureFlag": true
        });
        let manifest: PluginManifest = serde_json::from_value(json).expect("manifest");
        assert_eq!(manifest.extra.len(), 1);
        assert_eq!(manifest.extra["futureFlag"], Value::Bool(true));
    }

    #[test]
    fn unknown_permission_is_a_parse_error() {
        let json = serde_json::json!({
            "id": "dev.example.hello",
            "name": "Hello",
            "version": "1.0.0",
            "apiVersion": 1,
            "entry": "main.js",
            "permissions": ["root_access"]
        });
        assert!(serde_json::from_value::<PluginManifest>(json).is_err());
    }

    #[test]
    fn asset_resolution_rejects_escape_and_binary_files() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("plugin");
        std::fs::create_dir_all(root.join("ui")).expect("dirs");
        std::fs::write(root.join("ui/main.js"), "export default {}").expect("entry");
        std::fs::write(temp.path().join("secret.js"), "nope").expect("secret");

        assert!(resolve_asset(&root, "ui/main.js").is_ok());
        assert!(resolve_asset(&root, "../secret.js").is_err());
        assert!(resolve_asset(&root, "ui/main.exe").is_err());
    }
}
