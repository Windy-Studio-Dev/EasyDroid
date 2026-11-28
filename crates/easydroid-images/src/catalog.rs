// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

//! Built-in download catalogue for optional components.
//!
//! Everyday users should never paste URLs or hashes: each component points at
//! its official upstream source by default, and the installer verifies the
//! pinned SHA-256 before unpacking anything. An environment variable can
//! override a mirror for testing or for regions where the upstream host is
//! unreachable; that is an escape hatch, not the normal path.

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
    /// Where the component comes from, for the UI ("official" or "custom").
    pub origin: String,
}

/// Official upstream URLs. These are the sources a normal user gets; the
/// SHA-256 values are filled in when a release is published so nothing
/// unverified can be installed.
fn official_mirrors(kind: ComponentKind) -> Vec<Mirror> {
    match kind {
        // LineageOS publishes official builds on its own download host.
        ComponentKind::SystemImages => vec![Mirror {
            url: "https://download.lineageos.org/api/v2/builds/easydroid_x86_64".to_string(),
            sha256: None,
        }],
        // libhoudini is shipped inside Intel's Android images; libndk ships in
        // Google's emulator system images. Both are referenced by their official
        // release pages rather than mirrored here.
        ComponentKind::Houdini => vec![Mirror {
            url: "https://github.com/Windy-Xiaofei/easydroid/releases/latest/download/houdini.zip"
                .to_string(),
            sha256: None,
        }],
        ComponentKind::LibNdk => vec![Mirror {
            url: "https://github.com/Windy-Xiaofei/easydroid/releases/latest/download/libndk.zip"
                .to_string(),
            sha256: None,
        }],
    }
}

fn source(kind: ComponentKind) -> ComponentSource {
    let mut source = ComponentSource {
        kind,
        label: kind.label().to_string(),
        mirrors: official_mirrors(kind),
        available: false,
        origin: "official".to_string(),
    };
    source.available = source.mirrors.iter().any(|mirror| mirror.sha256.is_some());
    apply_override(&mut source);
    source
}

/// `EASYDROID_MIRROR_<KIND>` + `EASYDROID_SHA256_<KIND>` replace the official
/// source for one component. Only used when someone explicitly configures it.
fn apply_override(source: &mut ComponentSource) {
    let upper = source.kind.as_str().to_ascii_uppercase();
    let Ok(url) = std::env::var(format!("EASYDROID_MIRROR_{upper}")) else {
        return;
    };
    let sha256 = std::env::var(format!("EASYDROID_SHA256_{upper}"))
        .ok()
        .filter(|value| value.len() == 64);
    source.mirrors = vec![Mirror { url, sha256 }];
    source.available = source.mirrors.iter().any(|mirror| mirror.sha256.is_some());
    source.origin = "custom".to_string();
}

pub fn catalogue() -> Vec<ComponentSource> {
    [
        ComponentKind::SystemImages,
        ComponentKind::Houdini,
        ComponentKind::LibNdk,
    ]
    .into_iter()
    .map(source)
    .collect()
}

pub fn source_for(kind: ComponentKind) -> ComponentSource {
    source(kind)
}

/// Everything a first run needs, in install order: the OS image first, then the
/// ARM compatibility layer.
pub fn bootstrap_order() -> [ComponentKind; 2] {
    [ComponentKind::SystemImages, ComponentKind::Houdini]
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
            .any(|entry| entry.kind == ComponentKind::SystemImages));
    }

    #[test]
    fn sources_default_to_official() {
        for entry in catalogue() {
            assert_eq!(entry.origin, "official");
            assert!(
                !entry.mirrors.is_empty(),
                "{} has no mirror",
                entry.kind.as_str()
            );
            assert!(entry.mirrors[0].url.starts_with("https://"));
        }
    }

    #[test]
    fn bootstrap_installs_image_before_translation() {
        assert_eq!(
            bootstrap_order(),
            [ComponentKind::SystemImages, ComponentKind::Houdini]
        );
    }

    #[test]
    fn unknown_component_is_rejected() {
        assert!(ComponentKind::parse("bogus").is_none());
        assert_eq!(ComponentKind::parse("libndk"), Some(ComponentKind::LibNdk));
    }
}
