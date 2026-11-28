// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! EasyDroid plugin host: a plugin is a directory with `plugin.json` and a
//! JavaScript entry point. This crate validates manifests, discovers and
//! installs plugins, persists enable/disable state, and resolves files safely
//! inside a plugin directory.
//!
//! Capability tokens are issued by the desktop app, not here: the manifest
//! only declares which permissions a plugin needs.

mod discovery;
mod error;
mod manifest;

/// Name of the manifest inside every plugin directory.
pub const MANIFEST_FILE: &str = "plugin.json";

pub use discovery::{
    BrokenPlugin, InstalledPlugin, PluginCatalog, PluginStore, MAX_PLUGIN_BYTES, MAX_PLUGIN_FILES,
};
pub use error::{PluginError, PluginResult};
pub use manifest::{
    resolve_asset, Permission, PluginManifest, ALLOWED_ASSET_EXTENSIONS, SUPPORTED_API_VERSION,
};
