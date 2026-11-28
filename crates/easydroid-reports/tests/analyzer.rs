// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Fixture-driven analyzer tests.

use easydroid_reports::{
    analyze, Category, CrashKind, RedactionKind, Report, Severity, SourceKind,
};
use serde_json::json;

const FATAL: &str = include_str!("fixtures/logcat_fatal.txt");
const BRIEF: &str = include_str!("fixtures/logcat_brief.txt");
const ANR: &str = include_str!("fixtures/logcat_anr.txt");
const NATIVE: &str = include_str!("fixtures/logcat_native.txt");
const TOMBSTONE: &str = include_str!("fixtures/tombstone.txt");
const META: &str = include_str!("fixtures/meta.json");

fn meta() -> serde_json::Value {
    serde_json::from_str(META).expect("meta json")
}

#[test]
fn fatal_exception_is_parsed_and_classified() {
    let analysis = analyze(FATAL, None, true);
    let report = &analysis.report;
    assert_eq!(report.source.kind, SourceKind::Logcat);
    assert_eq!(report.source.line_count, 14);
    assert_eq!(report.crash.kind, CrashKind::FatalException);
    assert_eq!(
        report.crash.package.as_deref(),
        Some("com.example.easydroid.demo")
    );
    let exception = report.crash.exception.as_deref().unwrap_or_default();
    assert!(exception.starts_with("java.lang.RuntimeException"));
    assert!(report
        .crash
        .stack
        .iter()
        .any(|line| line.contains("MainActivity.onCreate")));
    assert_eq!(report.classification.category, Category::AngleRenderer);
    assert!(analysis.markdown.starts_with("# EasyDroid Error Report"));
    assert!(analysis.markdown.contains("## Findings"));
}

#[test]
fn brief_logcat_format_is_supported() {
    let analysis = analyze(BRIEF, None, true);
    assert_eq!(analysis.report.crash.kind, CrashKind::FatalException);
    assert_eq!(
        analysis.report.crash.exception.as_deref(),
        Some("java.lang.RuntimeException: demo failure")
    );
    assert_eq!(analysis.report.crash.stack.len(), 3);
}

#[test]
fn anr_reason_and_stack_are_captured() {
    let analysis = analyze(ANR, None, true);
    let report = &analysis.report;
    assert_eq!(report.crash.kind, CrashKind::Anr);
    assert_eq!(
        report.crash.package.as_deref(),
        Some("com.example.easydroid.demo")
    );
    assert!(report
        .notes
        .iter()
        .any(|note| note.contains("Input dispatching timed out")));
    assert!(report
        .crash
        .stack
        .iter()
        .any(|line| line.contains("nativeLoop")));
}

#[test]
fn native_crash_signal_and_frames_are_captured() {
    let analysis = analyze(NATIVE, None, true);
    let report = &analysis.report;
    assert_eq!(report.crash.kind, CrashKind::NativeCrash);
    assert_eq!(report.crash.signal.as_deref(), Some("SIGSEGV (11)"));
    assert!(report
        .crash
        .stack
        .iter()
        .any(|line| line.starts_with("#00")));
    assert_eq!(report.classification.category, Category::AngleRenderer);
}

#[test]
fn tombstone_abort_message_is_captured() {
    let analysis = analyze(TOMBSTONE, None, true);
    let report = &analysis.report;
    assert_eq!(report.source.kind, SourceKind::Tombstone);
    assert_eq!(report.crash.kind, CrashKind::Tombstone);
    assert_eq!(report.crash.signal.as_deref(), Some("SIGSEGV (11)"));
    assert!(report
        .findings
        .iter()
        .any(|finding| finding.id == "native-abort-message"
            && finding
                .evidence
                .as_deref()
                .unwrap_or_default()
                .contains("EGL_BAD_ALLOC")));
    assert_eq!(report.classification.category, Category::AngleRenderer);
}

#[test]
fn no_crash_is_still_a_valid_report() {
    let analysis = analyze("Nothing to see here.", None, true);
    assert_eq!(analysis.report.crash.kind, CrashKind::NoCrash);
    assert_eq!(analysis.report.source.kind, SourceKind::Unknown);
    assert_eq!(analysis.report.classification.category, Category::Unknown);
    assert!(!analysis.report.findings.is_empty());
    assert!(!analysis.report.suggestions.is_empty());
}

#[test]
fn metadata_is_embedded_and_redacted() {
    let analysis = analyze(FATAL, Some(&meta()), true);
    let report = &analysis.report;
    let device = report.device.as_ref().expect("device");
    assert_eq!(
        device.model.as_deref(),
        Some("EasyDroid Demo Virtual Device")
    );
    assert_eq!(device.api_level, Some(33));
    assert_eq!(device.translation_layer.as_deref(), Some("libndk"));

    let serialized = serde_json::to_string(report).expect("json");
    assert!(!serialized.contains("demo@example.com"));
    assert!(report.redactions.enabled);
    assert!(report.redactions.count >= 4);
    for kind in [
        RedactionKind::Email,
        RedactionKind::WindowsPath,
        RedactionKind::AndroidSerial,
        RedactionKind::Ipv4,
    ] {
        assert!(
            report.redactions.kinds.contains(&kind),
            "missing {kind:?}: {:?}",
            report.redactions.kinds
        );
    }
}

#[test]
fn redaction_can_be_disabled() {
    let analysis = analyze(FATAL, Some(&meta()), false);
    let report = &analysis.report;
    assert!(!report.redactions.enabled);
    assert_eq!(report.redactions.count, 0);
    assert!(report
        .findings
        .iter()
        .any(|finding| finding.id == "redaction-disabled"));
    let serialized = serde_json::to_string(report).expect("json");
    assert!(serialized.contains("demo@example.com"));
}

#[test]
fn classification_contract_is_consistent() {
    for text in [
        "EGL_BAD_ALLOC",
        "INSTALL_FAILED_NO_MATCHING_ABIS",
        "No space left on device",
        "UnknownHostException",
        "OutOfMemoryError",
        "WHPX: failed to open partition",
        "",
    ] {
        let analysis = analyze(text, None, true);
        let classification = &analysis.report.classification;
        assert!(classification.confidence >= 0.0 && classification.confidence <= 1.0);
        assert!(!classification.summary.is_empty());
        assert!(!classification.signals.is_empty());
        assert!(!analysis.report.suggestions.is_empty());
        assert!(matches!(
            classification.severity,
            Severity::Blocker | Severity::High | Severity::Medium | Severity::Low | Severity::Info
        ));
    }
}

#[test]
fn generated_timestamp_is_utc_iso8601() {
    let report: Report = analyze("no crash", None, true).report;
    assert!(report.generated_at.ends_with('Z'));
    assert_eq!(report.generated_at.len(), 20);
    assert_eq!(report.report_version, "1.0");
    assert_eq!(report.tool.name, "easydroid-reports");
}

#[test]
fn meta_device_matches_expected_fields() {
    let value = json!({
        "app_version": "1.2.3",
        "device": { "model": "Demo", "api_level": "34", "abi": "x86_64", "renderer": "ANGLE" }
    });
    let analysis = analyze(FATAL, Some(&value), true);
    let device = analysis.report.device.expect("device");
    assert_eq!(device.model.as_deref(), Some("Demo"));
    assert_eq!(device.api_level, Some(34));
    assert_eq!(device.app_version.as_deref(), Some("1.2.3"));
}
