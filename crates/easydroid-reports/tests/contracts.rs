// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Repository contract checks for schemas, examples, and patch hashes.

use std::path::PathBuf;

use easydroid_plugin::PluginManifest;
use sha2::{Digest, Sha256};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn example_patch_hash_matches_metadata() {
    let root = repo_root();
    let dir = root.join("patches/examples/native-bridge-props-houdini");
    let metadata: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("patch.json")).expect("patch metadata"))
            .expect("patch json");
    let diff =
        std::fs::read(dir.join(metadata["patch"]["file"].as_str().expect("file"))).expect("diff");
    assert_eq!(
        metadata["patch"]["sha256"].as_str().expect("sha256"),
        sha256_hex(&diff)
    );
    assert_eq!(metadata["license"], "GPL-3.0-or-later");
}

#[test]
fn example_plugin_manifest_is_valid() {
    let dir = repo_root().join("examples/plugins/hello-world");
    let manifest = PluginManifest::load(&dir).expect("manifest");
    manifest.validate_for_dir(&dir).expect("plugin files");
    assert_eq!(manifest.id, "dev.easydroid.hello");
}

#[test]
fn report_schema_is_present() {
    let schema: serde_json::Value = serde_json::from_slice(
        &std::fs::read(repo_root().join("schemas/report.schema.json")).expect("schema"),
    )
    .expect("schema json");
    assert_eq!(schema["properties"]["report_version"]["const"], "1.0");
    assert!(schema["properties"]["classification"].is_object());
}
