// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Install a prebuilt LineageOS image set into the EasyDroid data directory.
//!
//! EasyDroid does not build LineageOS itself. Images are built elsewhere and
//! shipped as an archive; this crate verifies the archive hash, extracts only
//! the known image files, and swaps them into `<data>/images` with a manifest.
//!
//! AOSP/LineageOS images are Apache-2.0 (with per-project exceptions). This
//! crate only moves bytes; it does not relicense them.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

mod catalog;

pub use catalog::{
    load_manifest, manifest_candidates, CatalogError, CatalogResult, ComponentKind, Manifest,
    ManifestEntry,
};

use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use time::OffsetDateTime;
use zip::ZipArchive;

/// Individual image files can be large (system/vendor/userdata).
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 16 * 1024 * 1024 * 1024;

/// Files the desktop launcher understands. `system.img` is required; the rest
/// are attached when present.
pub const REQUIRED_IMAGE: &str = "system.img";

const OPTIONAL_IMAGES: &[&str] = &[
    "vendor.img",
    "userdata.img",
    "super.img",
    "boot.img",
    "vendor_boot.img",
    "kernel",
    "kernel-ranchu",
    "initrd.img",
    "ramdisk.img",
    "encryptionkey.img",
    "advancedFeatures.ini",
];

#[derive(Debug, Error)]
pub enum ImageError {
    #[error("could not access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("invalid archive: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("SHA-256 must be exactly 64 hexadecimal characters")]
    InvalidHash,
    #[error("SHA-256 mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
    #[error("the archive does not contain {0}")]
    MissingRequired(&'static str),
    #[error("archive entry is unsafe or unsupported: {0}")]
    UnsafeEntry(String),
    #[error("archive contains a duplicate file: {0}")]
    DuplicateEntry(String),
    #[error("archive expands beyond the {0} GiB safety limit")]
    TooLarge(u64),
    #[error("could not replace the existing images: {0}")]
    Replace(String),
}

impl ImageError {
    fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

pub type ImageResult<T> = Result<T, ImageError>;

#[derive(Debug, Clone, Serialize)]
pub struct InstalledImage {
    pub path: String,
    pub sha256: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImageInstallOutcome {
    pub directory: PathBuf,
    pub manifest_path: PathBuf,
    pub images: Vec<InstalledImage>,
    pub archive_sha256: String,
}

pub fn sha256_file(path: &Path) -> ImageResult<String> {
    let mut file = File::open(path).map_err(|error| ImageError::io(path, error))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| ImageError::io(path, error))?;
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

fn validate_sha256(value: &str) -> ImageResult<String> {
    let value = value.trim().to_ascii_lowercase();
    if value.len() != 64 || !value.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ImageError::InvalidHash);
    }
    Ok(value)
}

fn normalize_entry(name: &str) -> ImageResult<String> {
    let normalised = name.replace('\\', "/");
    let trimmed = normalised.trim_start_matches("./").trim_start_matches('/');
    if trimmed.is_empty() {
        return Err(ImageError::UnsafeEntry(name.to_string()));
    }
    let mut path = trimmed.to_string();
    for prefix in ["images/", "out/target/product/", "system_root/"] {
        if let Some(rest) = path.strip_prefix(prefix) {
            path = rest.to_string();
            break;
        }
    }
    let leaf = Path::new(&path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_string();
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(ImageError::UnsafeEntry(name.to_string()));
    }
    if leaf.contains('\0') {
        return Err(ImageError::UnsafeEntry(name.to_string()));
    }
    Ok(leaf)
}

fn is_known_image(leaf: &str) -> bool {
    leaf == REQUIRED_IMAGE || OPTIONAL_IMAGES.contains(&leaf)
}

/// Map an archive leaf to the file name the launcher expects.
///
/// AOSP emulator images ship `ramdisk.img` (the ramdisk) and, for older
/// releases, a separate kernel. The launcher looks for `initrd.img`, so the
/// ramdisk is stored under that name; a real `initrd.img` in the archive wins.
fn target_name(leaf: &str) -> &str {
    match leaf {
        "ramdisk.img" => "initrd.img",
        other => other,
    }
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

/// Verify `archive_path`, extract the known image files into `target_root`, and
/// write `manifest.json` next to them. The previous image set is replaced
/// atomically.
pub fn install_archive(
    archive_path: &Path,
    expected_sha256: &str,
    target_root: &Path,
) -> ImageResult<ImageInstallOutcome> {
    let expected = validate_sha256(expected_sha256)?;
    let actual = sha256_file(archive_path)?;
    if actual != expected {
        return Err(ImageError::HashMismatch { expected, actual });
    }

    let file = File::open(archive_path).map_err(|error| ImageError::io(archive_path, error))?;
    let mut zip = ZipArchive::new(file)?;

    fs::create_dir_all(target_root).map_err(|error| ImageError::io(target_root, error))?;
    let stage = target_root.with_file_name(format!(
        "{}.stage-{}",
        target_root
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("images"),
        nonce()
    ));
    if stage.exists() {
        fs::remove_dir_all(&stage).map_err(|error| ImageError::io(&stage, error))?;
    }
    fs::create_dir_all(&stage).map_err(|error| ImageError::io(&stage, error))?;

    let mut seen: Vec<String> = Vec::new();
    let mut installed: Vec<InstalledImage> = Vec::new();
    let mut total: u64 = 0;

    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        let leaf = normalize_entry(entry.name())?;
        if !is_known_image(&leaf) {
            continue;
        }
        if seen.contains(&leaf) {
            let _ = fs::remove_dir_all(&stage);
            return Err(ImageError::DuplicateEntry(leaf));
        }
        let size = entry.size();
        if size > MAX_FILE_BYTES {
            let _ = fs::remove_dir_all(&stage);
            return Err(ImageError::TooLarge(MAX_FILE_BYTES / (1024 * 1024 * 1024)));
        }
        total = total.saturating_add(size);
        if total > MAX_TOTAL_BYTES {
            let _ = fs::remove_dir_all(&stage);
            return Err(ImageError::TooLarge(MAX_TOTAL_BYTES / (1024 * 1024 * 1024)));
        }

        let stored = target_name(&leaf).to_string();
        let destination = stage.join(&stored);
        let mut output =
            File::create(&destination).map_err(|error| ImageError::io(&destination, error))?;
        io::copy(&mut entry, &mut output).map_err(|error| ImageError::io(&destination, error))?;
        drop(output);

        let sha256 = sha256_file(&destination)?;
        installed.push(InstalledImage {
            path: stored.clone(),
            sha256,
            size_bytes: size,
        });
        seen.push(stored);
    }

    if !seen.iter().any(|leaf| leaf == REQUIRED_IMAGE) {
        let _ = fs::remove_dir_all(&stage);
        return Err(ImageError::MissingRequired(REQUIRED_IMAGE));
    }

    installed.sort_by(|a, b| a.path.cmp(&b.path));
    write_manifest(&stage, &actual, &installed)?;

    let backup = target_root.with_file_name(format!(
        "{}.backup-{}",
        target_root
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("images"),
        nonce()
    ));
    swap_into_place(&stage, target_root, &backup)?;

    Ok(ImageInstallOutcome {
        directory: target_root.to_path_buf(),
        manifest_path: target_root.join("manifest.json"),
        images: installed,
        archive_sha256: actual,
    })
}

fn write_manifest(
    stage: &Path,
    archive_sha256: &str,
    images: &[InstalledImage],
) -> ImageResult<PathBuf> {
    let manifest = serde_json::json!({
        "schema_version": 1,
        "installed_at_utc": installed_at(),
        "kind": "lineageos",
        "archive_sha256": archive_sha256,
        "notice": "LineageOS/AOSP images keep their own licenses and notices.",
        "images": images,
    });
    let path = stage.join("manifest.json");
    let bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| ImageError::Replace(format!("could not serialize manifest: {error}")))?;
    fs::write(&path, bytes).map_err(|error| ImageError::io(&path, error))?;
    Ok(path)
}

fn swap_into_place(stage: &Path, target: &Path, backup: &Path) -> ImageResult<()> {
    let had_target = target.exists();
    if had_target {
        fs::rename(target, backup)
            .map_err(|error| ImageError::Replace(format!("{}: {error}", target.display())))?;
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
            Err(ImageError::Replace(format!(
                "{}: {error}",
                target.display()
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("easydroid-images-{tag}-{}", nonce()));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn make_archive(path: &Path, files: &[(&str, &[u8])]) {
        let file = File::create(path).expect("archive");
        let mut zip = zip::ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        for (name, contents) in files {
            zip.start_file(*name, options).expect("start file");
            zip.write_all(contents).expect("write");
        }
        zip.finish().expect("finish");
    }

    #[test]
    fn installs_known_images_and_writes_manifest() {
        let root = temp_dir("install");
        let archive = root.join("images.zip");
        make_archive(
            &archive,
            &[
                ("images/system.img", b"system"),
                ("images/vendor.img", b"vendor"),
                ("images/README.txt", b"ignored"),
            ],
        );
        let hash = sha256_file(&archive).expect("hash");
        let target = root.join("target");
        let outcome = install_archive(&archive, &hash, &target).expect("install");

        assert!(target.join("system.img").is_file());
        assert!(target.join("vendor.img").is_file());
        assert!(!target.join("README.txt").exists());
        assert!(outcome.manifest_path.is_file());
        assert_eq!(outcome.images.len(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_hash_mismatch() {
        let root = temp_dir("hash");
        let archive = root.join("images.zip");
        make_archive(&archive, &[("system.img", b"system")]);
        let wrong = "0".repeat(64);
        let error = install_archive(&archive, &wrong, &root.join("target")).expect_err("mismatch");
        assert!(matches!(error, ImageError::HashMismatch { .. }));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_archive_without_system_image() {
        let root = temp_dir("missing");
        let archive = root.join("images.zip");
        make_archive(&archive, &[("vendor.img", b"vendor")]);
        let hash = sha256_file(&archive).expect("hash");
        let error =
            install_archive(&archive, &hash, &root.join("target")).expect_err("missing system");
        assert!(matches!(error, ImageError::MissingRequired(_)));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn replaces_previous_image_set() {
        let root = temp_dir("replace");
        let archive = root.join("images.zip");
        let target = root.join("target");
        fs::create_dir_all(&target).expect("target");
        fs::write(target.join("stale.img"), b"old").expect("stale");

        make_archive(&archive, &[("system.img", b"system")]);
        let hash = sha256_file(&archive).expect("hash");
        install_archive(&archive, &hash, &target).expect("install");

        assert!(target.join("system.img").is_file());
        assert!(!target.join("stale.img").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
