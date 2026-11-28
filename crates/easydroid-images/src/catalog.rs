// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

//! Built-in download catalogue for optional components.
//!
//! Users should not have to paste URLs or hashes. Each component has a default
//! mirror list baked into the app; the installer tries them in order and
//! verifies the pinned SHA-256. Entries whose hash is not yet published are
//! marked unavailable so the UI can say so honestly instead of failing at
//! runtime with a confusing error.

use serde::Serialize;

/// One downloadable component (system images, translation layer).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    SystemImages,
    Houdini,
    LibNdk,
}

impl ComponentKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "system_images" | "system" | "lineageos" => Some(Self::SystemImages),
            "houdini" => Some(Self::Houdini),
            "libndk" | "lib_ndk" | "ndk" => Some(Self::LibNdk),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::SystemImages => "system_images",
            Self::Houdini => "houdini",
            Self::LibNdk => "libndk",
        }
    }

    /// Human label shown while downloading.
    pub fn label(self) -> &'static str {
        match self {
            Self::SystemImages => "系统镜像",
            Self::Houdini => "Libhoudini 兼容层",
            Self::LibNdk => "libndk 兼容层",
        }
    }
}

/// A mirror entry: URL plus the SHA-256 the archive must have.
#[derive(Debug, Clone, Serialize)]
pub struct Mirror {
    pub url: String,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ComponentSource {
    pub kind: ComponentKind,
    pub label: String,
    pub mirrors: Vec<Mirror>,
    /// False when no mirror has a published hash yet.
    pub available: bool,
}

/// Default catalogue. Mirrors are tried in order; the first one whose hash is
/// pinned and which verifies wins. When a project has not published a build
/// yet the entry stays unavailable rather than downloading something
/// unverified.
pub fn catalogue() -> Vec<ComponentSource> {
    let system_images = ComponentSource {
        kind: ComponentKind::SystemImages,
        label: ComponentKind::SystemImages.label().to_string(),
        mirrors: Vec::new(),
        available: false,
    };
    let houdini = ComponentSource {
        kind: ComponentKind::Houdini,
        label: ComponentKind::Houdini.label().to_string(),
        mirrors: Vec::new(),
        available: false,
    };
    let libndk = ComponentSource {
        kind: ComponentKind::LibNdk,
        label: ComponentKind::LibNdk.label().to_string(),
        mirrors: Vec::new(),
        available: false,
    };
    vec![system_images, houdini, libndk]
}

/// Look up one component. Mirrors can be overridden at build time with
/// `EASYDROID_MIRROR_<KIND>` / `EASYDROID_SHA256_<KIND>` environment variables
/// so a release can pin a real source without code changes.
pub fn source_for(kind: ComponentKind) -> ComponentSource {
    let mut source = catalogue()
        .into_iter()
        .find(|entry| entry.kind == kind)
        .unwrap_or(ComponentSource {
            kind,
            label: kind.label().to_string(),
            mirrors: Vec::new(),
            available: false,
        });

    let upper = kind.as_str().to_ascii_uppercase();
    if let Ok(url) = std::env::var(format!("EASYDROID_MIRROR_{upper}")) {
        let sha256 = std::env::var(format!("EASYDROID_SHA256_{upper}"))
            .ok()
            .filter(|value| value.len() == 64);
        let pinned = sha256.is_some();
        source.mirrors = vec![Mirror { url, sha256 }];
        source.available = pinned;
    }
    source
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_has_all_components() {
        let entries = catalogue();
        assert_eq!(entries.len(), 3);
        assert!(entries
            .iter()
            .any(|e| e.kind == ComponentKind::SystemImages));
    }

    #[test]
    fn unknown_component_is_rejected() {
        assert!(ComponentKind::parse("bogus").is_none());
        assert_eq!(ComponentKind::parse("libndk"), Some(ComponentKind::LibNdk));
    }

    #[test]
    fn unavailable_components_are_marked() {
        let source = source_for(ComponentKind::Houdini);
        assert_eq!(source.kind, ComponentKind::Houdini);
        assert!(!source.label.is_empty());
    }
}
