// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Install an official libhoudini/libndk archive into the EasyDroid data
//! directory. The proprietary binaries are supplied by the user/installer;
//! this crate only verifies hashes, extracts an allow-listed subset, and swaps
//! the result into place with a manifest.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use time::OffsetDateTime;
use zip::ZipArchive;

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum TranslationError {
    #[error("could not access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("invalid archive: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("unsupported translation layer kind: {0}")]
    UnsupportedKind(String),
    #[error("SHA-256 must be exactly 64 hexadecimal characters")]
    InvalidHash,
    #[error("SHA-256 mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
    #[error("the archive contains none of the known {0} files")]
    NoAllowedFiles(&'static str),
    #[error("the archive does not contain the expected main library for {0}")]
    MissingMainLibrary(&'static str),
    #[error("archive entry is unsafe or unsupported: {0}")]
    UnsafeEntry(String),
    #[error("archive contains a duplicate file: {0}")]
    DuplicateEntry(String),
    #[error("archive expands beyond the {0} MiB safety limit")]
    TooLarge(u64),
    #[error("could not replace the existing translation layer: {0}")]
    Replace(String),
}

impl TranslationError {
    fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

pub type TranslationResult<T> = Result<T, TranslationError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslationKind {
    Houdini,
    #[serde(rename = "libndk", alias = "lib_ndk", alias = "ndk")]
    LibNdk,
}

impl TranslationKind {
    pub fn parse(value: &str) -> TranslationResult<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "houdini" => Ok(Self::Houdini),
            "libndk" | "lib_ndk" | "ndk" => Ok(Self::LibNdk),
            other => Err(TranslationError::UnsupportedKind(other.to_string())),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Houdini => "houdini",
            Self::LibNdk => "libndk",
        }
    }

    fn allowed_paths(self) -> &'static [&'static str] {
        match self {
            Self::Houdini => &[
                "libhoudini.so",
                "libhoudini64.so",
                "houdini",
                "houdini64",
                "houdini.rc",
                "lib/libhoudini.so",
                "lib64/libhoudini.so",
                "lib/libhoudini64.so",
                "lib64/libhoudini64.so",
                "lib/arm/libhoudini.so",
                "lib64/arm64/libhoudini.so",
                "bin/houdini",
                "bin/houdini64",
                "etc/houdini.rc",
                "etc/init/houdini.rc",
            ],
            Self::LibNdk => &[
                "libndk_translation.so",
                "libndk_translation64.so",
                "libndk_translation_arm64.so",
                "ndk_translation",
                "ndk_translation64",
                "ndk_translation.rc",
                "lib/libndk_translation.so",
                "lib64/libndk_translation.so",
                "lib/libndk_translation64.so",
                "lib64/libndk_translation64.so",
                "lib/libndk_translation_arm64.so",
                "lib64/libndk_translation_arm64.so",
                "lib/arm/libndk_translation.so",
                "lib64/arm64/libndk_translation.so",
                "bin/ndk_translation",
                "bin/ndk_translation64",
                "etc/ndk_translation.rc",
                "etc/init/ndk_translation.rc",
            ],
        }
    }

    fn has_main_library(self, paths: &[String]) -> bool {
        paths.iter().any(|path| {
            let leaf = Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            match self {
                Self::Houdini => leaf == "libhoudini.so" || leaf == "houdini",
                Self::LibNdk => leaf.starts_with("libndk_translation") && leaf.ends_with(".so"),
            }
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct InstalledFile {
    pub path: String,
    pub sha256: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallOutcome {
    pub kind: TranslationKind,
    pub directory: PathBuf,
    pub manifest_path: PathBuf,
    pub files: Vec<String>,
    pub archive_sha256: String,
}

pub fn sha256_file(path: &Path) -> TranslationResult<String> {
    let mut file = File::open(path).map_err(|error| TranslationError::io(path, error))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| TranslationError::io(path, error))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn normalize_entry(name: &str) -> TranslationResult<String> {
    let normalised = name.replace('\\', "/");
    let trimmed = normalised.trim_start_matches("./").trim_start_matches('/');
    if trimmed.is_empty() {
        return Err(TranslationError::UnsafeEntry(name.to_string()));
    }
    let mut path = trimmed.to_string();

    // Archives exported from AOSP device trees (for example the
    // supremegamers houdini/libndk prebuilts used by waydroid_script) wrap
    // everything in a "<repo>-<commit>/" directory. Drop that wrapper so the
    // allow-list matches the real layout below it.
    if let Some(rest) = strip_export_wrapper(&path) {
        path = rest;
    }

    // AOSP prebuilt export: everything lives under prebuilts/ which maps to
    // the on-device root for these libraries.
    for prefix in ["prebuilts/", "system_root/", "system/", "root/"] {
        if let Some(rest) = path.strip_prefix(prefix) {
            path = rest.to_string();
            break;
        }
    }
    if path.starts_with("system/") {
        path = path.trim_start_matches("system/").to_string();
    }
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(TranslationError::UnsafeEntry(name.to_string()));
    }
    if path.contains('\0') {
        return Err(TranslationError::UnsafeEntry(name.to_string()));
    }
    Ok(path)
}

/// Strip a leading `<name>-<40-hex>/` directory produced by a git archive.
fn strip_export_wrapper(path: &str) -> Option<String> {
    let (first, rest) = path.split_once('/')?;
    let (_, commit) = first.rsplit_once('-')?;
    if commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(rest.to_string());
    }
    None
}

fn nonce() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default()
}

fn installed_at() -> String {
    let now = OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

fn write_manifest(
    stage: &Path,
    kind: TranslationKind,
    archive_sha256: &str,
    artifacts: &[InstalledFile],
) -> TranslationResult<PathBuf> {
    let manifest = serde_json::json!({
        "schema_version": 1,
        "installed_at_utc": installed_at(),
        "kind": kind.as_str(),
        "archive_sha256": archive_sha256,
        "notice": "Proprietary third-party translation binaries; not part of EasyDroid. Their own licenses apply.",
        "artifacts": artifacts,
    });
    let path = stage.join("manifest.json");
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|error| {
        TranslationError::Replace(format!("could not serialize manifest: {error}"))
    })?;
    fs::write(&path, bytes).map_err(|error| TranslationError::io(&path, error))?;
    Ok(path)
}

fn swap_into_place(stage: &Path, target: &Path, backup: &Path) -> TranslationResult<()> {
    let had_target = target.exists();
    if had_target {
        fs::rename(target, backup)
            .map_err(|error| TranslationError::Replace(format!("{}: {error}", target.display())))?;
    }
    match fs::rename(stage, target) {
        Ok(()) => {
            if had_target {
                let _ = fs::remove_dir_all(backup);
            }
            Ok(())
        }
        Err(error) => {
            if had_target && backup.exists() {
                let _ = fs::rename(backup, target);
            }
            Err(TranslationError::Replace(format!(
                "{}: {error}",
                target.display()
            )))
        }
    }
}

/// Verify and install an archive into `<target_root>/<kind>/`.
///
/// Only known translation-layer file names are extracted. Path traversal,
/// duplicates, symlinks (not representable via the allow-list), oversized
/// entries, and hash mismatches are rejected.
pub fn install_archive(
    kind: TranslationKind,
    archive_path: &Path,
    expected_sha256: &str,
    target_root: &Path,
) -> TranslationResult<InstallOutcome> {
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(TranslationError::InvalidHash);
    }
    if !archive_path.is_file() {
        return Err(TranslationError::io(
            archive_path,
            io::Error::new(io::ErrorKind::NotFound, "archive does not exist"),
        ));
    }
    let actual = sha256_file(archive_path)?;
    if actual != expected {
        return Err(TranslationError::HashMismatch { expected, actual });
    }

    fs::create_dir_all(target_root).map_err(|error| TranslationError::io(target_root, error))?;
    let stage_root = target_root.join(format!(".staging-{}-{}", std::process::id(), nonce()));
    let stage_dir = stage_root.join(kind.as_str());
    fs::create_dir_all(&stage_dir).map_err(|error| TranslationError::io(&stage_dir, error))?;

    let result = (|| -> TranslationResult<(Vec<InstalledFile>, PathBuf)> {
        let file =
            File::open(archive_path).map_err(|error| TranslationError::io(archive_path, error))?;
        let mut archive = ZipArchive::new(file)?;
        let allowed = kind.allowed_paths();
        let mut seen = std::collections::BTreeSet::new();
        let mut artifacts = Vec::new();
        let mut total_bytes = 0u64;

        for index in 0..archive.len() {
            let mut entry = archive.by_index(index)?;
            if entry.is_dir() {
                continue;
            }
            let raw_name = entry.name().to_string();
            let relative = normalize_entry(&raw_name)?;
            if !allowed.contains(&relative.as_str()) {
                continue;
            }
            if !seen.insert(relative.clone()) {
                return Err(TranslationError::DuplicateEntry(relative));
            }
            if entry.size() > MAX_FILE_BYTES {
                return Err(TranslationError::TooLarge(MAX_FILE_BYTES / 1024 / 1024));
            }
            total_bytes = total_bytes.saturating_add(entry.size());
            if total_bytes > MAX_TOTAL_BYTES {
                return Err(TranslationError::TooLarge(MAX_TOTAL_BYTES / 1024 / 1024));
            }

            let output_path = stage_dir.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
            if let Some(parent) = output_path.parent() {
                fs::create_dir_all(parent).map_err(|error| TranslationError::io(parent, error))?;
            }
            let mut output = File::create(&output_path)
                .map_err(|error| TranslationError::io(&output_path, error))?;
            let mut hasher = Sha256::new();
            let mut buffer = [0u8; 64 * 1024];
            let mut written = 0u64;
            loop {
                let read = entry
                    .read(&mut buffer)
                    .map_err(|error| TranslationError::io(archive_path, error))?;
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
                output
                    .write_all(&buffer[..read])
                    .map_err(|error| TranslationError::io(&output_path, error))?;
                written += read as u64;
            }
            output
                .flush()
                .map_err(|error| TranslationError::io(&output_path, error))?;
            artifacts.push(InstalledFile {
                path: relative,
                sha256: hasher
                    .finalize()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect(),
                size_bytes: written,
            });
        }

        if artifacts.is_empty() {
            return Err(TranslationError::NoAllowedFiles(kind.as_str()));
        }
        let paths: Vec<String> = artifacts.iter().map(|file| file.path.clone()).collect();
        if !kind.has_main_library(&paths) {
            return Err(TranslationError::MissingMainLibrary(kind.as_str()));
        }

        let manifest = write_manifest(&stage_dir, kind, &actual, &artifacts)?;
        Ok((artifacts, manifest))
    })();

    let (artifacts, staged_manifest) = match result {
        Ok(value) => value,
        Err(error) => {
            let _ = fs::remove_dir_all(&stage_root);
            return Err(error);
        }
    };

    let target = target_root.join(kind.as_str());
    let backup = target_root.join(format!(".backup-{}", nonce()));
    if let Err(error) = swap_into_place(&stage_dir, &target, &backup) {
        let _ = fs::remove_dir_all(&stage_root);
        return Err(error);
    }
    let _ = fs::remove_dir_all(&stage_root);

    Ok(InstallOutcome {
        kind,
        directory: target.clone(),
        manifest_path: target.join(
            staged_manifest
                .file_name()
                .unwrap_or_else(|| std::ffi::OsStr::new("manifest.json")),
        ),
        files: artifacts.into_iter().map(|file| file.path).collect(),
        archive_sha256: actual,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    struct Temp {
        path: PathBuf,
    }

    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "easydroid-translation-test-{}-{}",
                std::process::id(),
                nonce()
            ));
            fs::create_dir_all(&path).expect("temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).expect("zip file");
        let mut writer = zip::ZipWriter::new(file);
        for (name, bytes) in entries {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .expect("start zip entry");
            writer.write_all(bytes).expect("write zip entry");
        }
        writer.finish().expect("finish zip");
    }

    fn archive_hash(path: &Path) -> String {
        sha256_file(path).expect("hash")
    }

    #[test]
    fn installs_allowlisted_files_and_writes_manifest() {
        let temp = Temp::new();
        let zip_path = temp.path().join("houdini.zip");
        make_zip(
            &zip_path,
            &[
                ("system/lib64/libhoudini.so", b"houdini"),
                ("system/etc/houdini.rc", b"rc"),
                ("system/readme.txt", b"ignore me"),
            ],
        );
        let hash = archive_hash(&zip_path);
        let target = temp.path().join("translation");
        let outcome =
            install_archive(TranslationKind::Houdini, &zip_path, &hash, &target).expect("install");

        assert_eq!(outcome.kind, TranslationKind::Houdini);
        assert!(outcome.files.contains(&"lib64/libhoudini.so".to_string()));
        assert!(target.join("houdini/lib64/libhoudini.so").is_file());
        assert!(!target.join("houdini/readme.txt").exists());
        let manifest: serde_json::Value = serde_json::from_slice(
            &fs::read(target.join("houdini/manifest.json")).expect("manifest"),
        )
        .expect("manifest json");
        assert_eq!(manifest["kind"], "houdini");
        assert_eq!(manifest["archive_sha256"], hash);
    }

    #[test]
    fn rejects_wrong_hash() {
        let temp = Temp::new();
        let zip_path = temp.path().join("layer.zip");
        make_zip(&zip_path, &[("libhoudini.so", b"x")]);
        let error = install_archive(
            TranslationKind::Houdini,
            &zip_path,
            &"0".repeat(64),
            &temp.path().join("translation"),
        )
        .unwrap_err();
        assert!(matches!(error, TranslationError::HashMismatch { .. }));
    }

    #[test]
    fn rejects_missing_main_library() {
        let temp = Temp::new();
        let zip_path = temp.path().join("layer.zip");
        make_zip(&zip_path, &[("libhoudini64.so", b"x")]);
        let hash = archive_hash(&zip_path);
        let error = install_archive(
            TranslationKind::Houdini,
            &zip_path,
            &hash,
            &temp.path().join("translation"),
        )
        .unwrap_err();
        assert!(matches!(
            error,
            TranslationError::MissingMainLibrary("houdini")
        ));
    }

    #[test]
    fn rejects_path_traversal() {
        let temp = Temp::new();
        let zip_path = temp.path().join("layer.zip");
        make_zip(
            &zip_path,
            &[("../../evil.so", b"x"), ("libndk_translation.so", b"x")],
        );
        let hash = archive_hash(&zip_path);
        let error = install_archive(
            TranslationKind::LibNdk,
            &zip_path,
            &hash,
            &temp.path().join("translation"),
        )
        .unwrap_err();
        assert!(matches!(error, TranslationError::UnsafeEntry(_)));
    }

    #[test]
    fn rejects_invalid_hash_format() {
        let temp = Temp::new();
        let zip_path = temp.path().join("layer.zip");
        make_zip(&zip_path, &[("libndk_translation.so", b"x")]);
        let error = install_archive(
            TranslationKind::LibNdk,
            &zip_path,
            "not-a-hash",
            &temp.path().join("translation"),
        )
        .unwrap_err();
        assert!(matches!(error, TranslationError::InvalidHash));
    }
}
