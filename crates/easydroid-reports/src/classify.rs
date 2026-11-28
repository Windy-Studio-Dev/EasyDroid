// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Ordered heuristic classification with explicit evidence.

use crate::model::{Category, Classification, Severity, Signal};

pub(crate) struct Classified {
    pub classification: Classification,
    pub suggestions: Vec<String>,
}

struct Rule {
    category: Category,
    severity: Severity,
    confidence: f64,
    summary: &'static str,
    suggestions: &'static [&'static str],
    specs: &'static [(&'static str, &'static str, &'static str)],
}

const UNKNOWN_SUGGESTIONS: &[&str] = &[
    "Attach the full logcat and the QEMU log tail to the issue.",
    "Include the system image build, translation layer version, and app package.",
    "Use Reports in the app to generate a redacted report with device metadata.",
];

static RULES: &[Rule] = &[
    Rule {
        category: Category::AbiMismatch,
        severity: Severity::Blocker,
        confidence: 0.92,
        summary: "The application failed because no matching native ABI/library could be loaded.",
        suggestions: &[
            "Install an x86_64 build of the app when available.",
            "Check the APK ABIs with aapt/apkanalyzer before installing.",
            "For ARM-only apps, install and enable libhoudini or libndk.",
        ],
        specs: &[
            (
                "abi-no-matching-abis",
                "install_failed_no_matching_abis",
                "The installer rejected the APK because its native ABIs do not match the guest.",
            ),
            (
                "abi-unsatisfied-link",
                "unsatisfiedlinkerror",
                "A native library could not be resolved at runtime.",
            ),
            (
                "abi-32-64",
                "is 32-bit instead of 64-bit",
                "The app tried to load a 32-bit library into a 64-bit process.",
            ),
            (
                "abi-generic",
                "no matching abi",
                "The input mentions a missing matching ABI.",
            ),
        ],
    },
    Rule {
        category: Category::TranslationLayer,
        severity: Severity::High,
        confidence: 0.72,
        summary: "An ARM translation-layer signature was detected; check the installed layer and native bridge.",
        suggestions: &[
            "Verify libhoudini/libndk is installed and selected in Settings.",
            "Check ro.dalvik.vm.native.bridge inside the guest.",
            "Search patches/ for the app and translation-layer version.",
        ],
        specs: &[
            (
                "translation-houdini",
                "libhoudini",
                "The log names Intel Houdini, the optional ARM translation layer.",
            ),
            (
                "translation-ndk",
                "libndk",
                "The log names Google libndk translation.",
            ),
            (
                "translation-nativebridge",
                "nativebridge",
                "Android's native bridge is involved in loading ARM code.",
            ),
            (
                "translation-native-bridge",
                "native bridge",
                "Android's native bridge is involved in loading ARM code.",
            ),
        ],
    },
    Rule {
        category: Category::AngleRenderer,
        severity: Severity::High,
        confidence: 0.70,
        summary: "An ANGLE/EGL rendering signature was detected; the renderer or a graphics resource is a plausible cause.",
        suggestions: &[
            "Keep the x64 ANGLE DLLs next to qemu-system-x86_64.exe.",
            "Try a lower resolution or the software renderer to isolate GPU issues.",
            "Attach the QEMU log and device GPU details to the issue.",
        ],
        specs: &[
            (
                "angle-token",
                "angle",
                "The log names ANGLE, the renderer backend used by EasyDroid.",
            ),
            (
                "angle-libegl",
                "libegl",
                "The EGL library was active while the failure occurred.",
            ),
            (
                "angle-egl-bad",
                "egl_bad_",
                "An EGL_BAD_* error indicates a renderer or surface-resource failure.",
            ),
            (
                "angle-egl-call",
                "eglcreate",
                "An EGL context creation call failed.",
            ),
            (
                "angle-egl-swap",
                "eglswap",
                "An EGL buffer swap failed.",
            ),
        ],
    },
    Rule {
        category: Category::QemuWhpx,
        severity: Severity::Blocker,
        confidence: 0.82,
        summary: "A WHPX/hypervisor signature was detected; Windows acceleration may be unavailable or misconfigured.",
        suggestions: &[
            "Enable Windows Hypervisor Platform in Windows features and reboot.",
            "Enable virtualization in firmware.",
            "Close software that conflicts with Hyper-V/WHPX.",
        ],
        specs: &[
            (
                "whpx-token",
                "whpx",
                "Windows Hypervisor Platform is the accelerator used by EasyDroid.",
            ),
            (
                "whpx-hyperv",
                "hyper-v",
                "Hyper-V/WHPX state is relevant to the failure.",
            ),
            (
                "whpx-library",
                "winhvplatform",
                "The WinHvPlatform API library is part of the WHPX path.",
            ),
        ],
    },
    Rule {
        category: Category::SystemImage,
        severity: Severity::Medium,
        confidence: 0.62,
        summary: "A system-image or AVB/fingerprint signature was detected; the guest image may not match the target.",
        suggestions: &[
            "Verify the image was built for this device and Android API.",
            "Re-download or rebuild the image and check the fingerprint.",
            "Keep vendor and system images from the same build.",
        ],
        specs: &[
            (
                "image-fingerprint",
                "build fingerprint",
                "The build fingerprint identifies the guest image.",
            ),
            (
                "image-system-image",
                "system image",
                "The input mentions the system image.",
            ),
            (
                "image-avb",
                "avb",
                "Android Verified Boot state is relevant to boot failures.",
            ),
        ],
    },
    Rule {
        category: Category::Storage,
        severity: Severity::High,
        confidence: 0.88,
        summary: "A storage-exhaustion signature was detected.",
        suggestions: &[
            "Free space on the data drive.",
            "Use a smaller userdata image or increase its size.",
        ],
        specs: &[
            (
                "storage-no-space",
                "no space left",
                "The guest or host ran out of disk space.",
            ),
            (
                "storage-enospc",
                "enospc",
                "The filesystem reported ENOSPC.",
            ),
        ],
    },
    Rule {
        category: Category::Permission,
        severity: Severity::Medium,
        confidence: 0.75,
        summary: "A permission or SELinux denial signature was detected.",
        suggestions: &[
            "Grant the runtime permission or check the app's manifest.",
            "Verify SELinux labels for injected files.",
        ],
        specs: &[
            (
                "permission-security",
                "securityexception",
                "Android raised a SecurityException.",
            ),
            (
                "permission-denial",
                "permission denial",
                "A permission denial was logged.",
            ),
            (
                "permission-eacces",
                "eacces",
                "A file access was denied.",
            ),
        ],
    },
    Rule {
        category: Category::Network,
        severity: Severity::Medium,
        confidence: 0.70,
        summary: "A host or network resolution failure was detected.",
        suggestions: &[
            "Check the host network, proxy, DNS, and firewall.",
            "Verify the guest can reach the required endpoint.",
        ],
        specs: &[
            (
                "network-unknown-host",
                "unknownhostexception",
                "DNS resolution failed inside the guest.",
            ),
            (
                "network-resolve",
                "unable to resolve host",
                "The guest could not resolve a hostname.",
            ),
            (
                "network-refused",
                "connection refused",
                "A network connection was refused.",
            ),
        ],
    },
    Rule {
        category: Category::Memory,
        severity: Severity::High,
        confidence: 0.82,
        summary: "A memory-pressure or OOM signature was detected.",
        suggestions: &[
            "Increase emulator RAM in Settings.",
            "Close other host applications and retry.",
            "Check the app's memory usage and leaks.",
        ],
        specs: &[
            (
                "memory-oom",
                "outofmemoryerror",
                "Java ran out of heap memory.",
            ),
            (
                "memory-out-of-memory",
                "out of memory",
                "A component reported memory exhaustion.",
            ),
            (
                "memory-lowmemorykiller",
                "lowmemorykiller",
                "Android's low-memory killer was active.",
            ),
        ],
    },
    Rule {
        category: Category::GraphicsOther,
        severity: Severity::Medium,
        confidence: 0.45,
        summary: "A graphics subsystem signature was detected that is not specific enough to attribute to ANGLE.",
        suggestions: &[
            "Check the host GPU driver.",
            "Try the software renderer to isolate the graphics path.",
        ],
        specs: &[
            (
                "graphics-gralloc",
                "gralloc",
                "Android's graphics allocator was involved.",
            ),
            (
                "graphics-surfaceflinger",
                "surfaceflinger",
                "SurfaceFlinger reported the failure.",
            ),
            (
                "graphics-egl",
                "egl",
                "A generic EGL path was active.",
            ),
        ],
    },
];

fn evidence_for(text: &str, needle: &str) -> String {
    let lower_needle = needle.to_lowercase();
    text.lines()
        .find(|line| line.to_lowercase().contains(&lower_needle))
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .unwrap_or_else(|| needle.to_string())
}

fn signals_for(text: &str, specs: &[(&str, &str, &str)]) -> Vec<Signal> {
    let lower = text.to_lowercase();
    specs
        .iter()
        .filter(|(_, needle, _)| lower.contains(needle))
        .take(4)
        .map(|(id, needle, detail)| Signal {
            id: (*id).to_string(),
            evidence: evidence_for(text, needle),
            detail: (*detail).to_string(),
        })
        .collect()
}

pub(crate) fn classify(text: &str) -> Classified {
    for rule in RULES {
        let signals = signals_for(text, rule.specs);
        if !signals.is_empty() {
            return Classified {
                classification: Classification {
                    category: rule.category,
                    severity: rule.severity,
                    confidence: rule.confidence,
                    summary: rule.summary.to_string(),
                    signals,
                },
                suggestions: rule.suggestions.iter().map(|s| (*s).to_string()).collect(),
            };
        }
    }

    let evidence = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("no input lines")
        .to_string();
    Classified {
        classification: Classification {
            category: Category::Unknown,
            severity: Severity::Info,
            confidence: 0.0,
            summary:
                "No known crash signature matched; the report contains raw context for manual triage."
                    .to_string(),
            signals: vec![Signal {
                id: "classification-no-signature".to_string(),
                evidence,
                detail: "No rule in the classification table matched this input.".to_string(),
            }],
        },
        suggestions: UNKNOWN_SUGGESTIONS.iter().map(|s| (*s).to_string()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_categories_in_priority_order() {
        let abi = classify("INSTALL_FAILED_NO_MATCHING_ABIS with EGL_BAD_ALLOC");
        assert_eq!(abi.classification.category, Category::AbiMismatch);

        let translation = classify("EGL_BAD_ALLOC and libhoudini failed");
        assert_eq!(
            translation.classification.category,
            Category::TranslationLayer
        );

        let angle = classify("libEGL: eglCreateContext failed with EGL_BAD_ALLOC");
        assert_eq!(angle.classification.category, Category::AngleRenderer);
    }

    #[test]
    fn unknown_has_evidence_and_suggestions() {
        let result = classify("Everything is fine.");
        assert_eq!(result.classification.category, Category::Unknown);
        assert_eq!(result.classification.severity, Severity::Info);
        assert_eq!(result.classification.confidence, 0.0);
        assert!(!result.classification.signals.is_empty());
        assert!(!result.suggestions.is_empty());
    }
}
