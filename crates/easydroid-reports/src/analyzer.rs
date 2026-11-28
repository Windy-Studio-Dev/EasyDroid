// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Logcat/tombstone parsing, report assembly and Markdown rendering.

use std::fmt::Write as _;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use time::OffsetDateTime;

use crate::classify;
use crate::model::*;
use crate::redact;

static THREADTIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d{2})-(\d{2})\s+(\d{2}):(\d{2}):(\d{2})\.(\d{1,3})\s+(\d+)\s+(\d+)\s+([VDIWEF])\s+(.+?):\s?(.*)$")
        .expect("threadtime regex")
});
static BRIEF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([VDIWEF])/([^(]+)\(\s*(\d+)\):\s?(.*)$").expect("brief logcat regex")
});
static FATAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"FATAL EXCEPTION").expect("fatal regex"));
static ANR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bANR in\s+(?P<package>[A-Za-z0-9_.]+)").expect("anr regex"));
static STARS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\*{3}\s+\*{3}\s+\*{3}").expect("tombstone stars regex"));
static FINGERPRINT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*Build fingerprint:").expect("fingerprint regex"));
static BACKTRACE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*backtrace:\s*$").expect("backtrace regex"));
static ABORT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*Abort message:\s*(?P<message>.*)$").expect("abort regex")
});
static REASON: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*Reason:\s*(?P<message>.*)$").expect("reason regex"));
static NATIVE_FATAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)Fatal signal\s+(\d+)\s*\(([^)]+)\)").expect("native fatal regex")
});
static TOMBSTONE_SIGNAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*signal\s+(\d+)(?:\s*\(([^)]+)\))?").expect("tombstone signal regex")
});
static PROCESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*Process:\s*([^\s,]+)").expect("process regex"));
static CMD_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:Cmd line|Cmdline|Command line):\s*([^\s,]+)").expect("cmdline regex")
});
static ANGLE_MARK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r">>>\s*([^\s<]+)\s*<<<").expect("tombstone process marker"));
static TID_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)in tid\s+\d+\s*\(([^)]+)\)").expect("tid name regex"));
static JAVA_EXCEPTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?P<exception>(?:[A-Za-z_$][A-Za-z0-9_$]*\.)+[A-Z][A-Za-z0-9_$]*(?:Exception|Error))(?::\s*(?P<message>.*))?",
    )
    .expect("java exception regex")
});
static NATIVE_FRAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^#\d+\s+\S").expect("native frame regex"));
static THREAD_HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^"[^"]+"\s+prio="#).expect("anr thread header"));

const MAX_STACK_LINES: usize = 60;

#[derive(Debug, Clone)]
struct Line {
    message: String,
    is_logcat: bool,
}

pub struct Analysis {
    pub report: Report,
    pub markdown: String,
}

fn parse_lines(text: &str) -> Vec<Line> {
    text.lines()
        .map(|raw| {
            if let Some(caps) = THREADTIME.captures(raw) {
                return Line {
                    message: caps[11].trim().to_string(),
                    is_logcat: true,
                };
            }
            if let Some(caps) = BRIEF.captures(raw) {
                return Line {
                    message: caps[4].trim().to_string(),
                    is_logcat: true,
                };
            }
            Line {
                message: raw.trim().to_string(),
                is_logcat: false,
            }
        })
        .collect()
}

fn find_index(lines: &[Line], regex: &Regex) -> Option<usize> {
    lines.iter().position(|line| regex.is_match(&line.message))
}

fn find_process(lines: &[Line]) -> Option<String> {
    for regex in [&*PROCESS, &*CMD_LINE, &*ANGLE_MARK, &*ANR, &*TID_NAME] {
        for line in lines {
            if let Some(caps) = regex.captures(&line.message) {
                let process = caps[1].trim().trim_matches('"').to_string();
                if !process.is_empty() {
                    return Some(process);
                }
            }
        }
    }
    None
}

fn package_from_process(process: Option<&str>) -> Option<String> {
    process
        .map(|process| process.split(':').next().unwrap_or(process).to_string())
        .filter(|package| !package.is_empty())
}

fn find_signal(lines: &[Line]) -> Option<String> {
    for line in lines {
        if let Some(caps) = NATIVE_FATAL.captures(&line.message) {
            return Some(format!("{} ({})", &caps[2], &caps[1]));
        }
        if let Some(caps) = TOMBSTONE_SIGNAL.captures(&line.message) {
            let number = caps[1].to_string();
            let name = caps
                .get(2)
                .map(|name| name.as_str().to_string())
                .unwrap_or_else(|| default_signal_name(&number).to_string());
            return Some(format!("{name} ({number})"));
        }
    }
    None
}

fn default_signal_name(number: &str) -> &'static str {
    match number {
        "4" => "SIGILL",
        "6" => "SIGABRT",
        "7" => "SIGBUS",
        "8" => "SIGFPE",
        "11" => "SIGSEGV",
        "13" => "SIGPIPE",
        _ => "SIG",
    }
}

fn find_exception(lines: &[Line], start: usize) -> Option<String> {
    for line in lines.iter().skip(start).take(80) {
        let message = line.message.trim();
        if message.starts_with("at ") {
            continue;
        }
        if let Some(caps) = JAVA_EXCEPTION.captures(message) {
            return Some(caps[0].trim().to_string());
        }
    }
    None
}

fn find_abort(lines: &[Line]) -> Option<String> {
    for line in lines {
        if let Some(caps) = ABORT.captures(&line.message) {
            let message = caps
                .name("message")
                .map(|m| m.as_str().trim().trim_matches('\'').trim().to_string())
                .unwrap_or_default();
            if !message.is_empty() {
                return Some(message);
            }
        }
    }
    None
}

fn find_reason(lines: &[Line]) -> Option<String> {
    for line in lines {
        if let Some(caps) = REASON.captures(&line.message) {
            let message = caps
                .name("message")
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default();
            if !message.is_empty() {
                return Some(message);
            }
        }
    }
    None
}

fn is_stack_candidate(message: &str) -> bool {
    message.starts_with("at ")
        || message.starts_with("Caused by:")
        || message.starts_with("Suppressed:")
        || message.starts_with("... ")
        || JAVA_EXCEPTION.is_match(message)
}

fn truncate_stack(mut stack: Vec<String>) -> (Vec<String>, bool) {
    let truncated = stack.len() > MAX_STACK_LINES;
    stack.truncate(MAX_STACK_LINES);
    (stack, truncated)
}

fn collect_java_stack(lines: &[Line], start: usize) -> (Vec<String>, bool) {
    let mut stack = Vec::new();
    let mut started = false;
    for line in lines.iter().skip(start) {
        let message = line.message.trim();
        if message.is_empty() {
            continue;
        }
        if is_stack_candidate(message) {
            stack.push(message.to_string());
            started = true;
        } else if started {
            break;
        }
    }
    truncate_stack(stack)
}

fn collect_anr_stack(lines: &[Line], start: usize) -> (Vec<String>, bool) {
    let mut stack: Vec<String> = lines
        .iter()
        .skip(start)
        .filter_map(|line| {
            let message = line.message.trim();
            if message.starts_with("at ")
                || message.starts_with("Caused by:")
                || THREAD_HEADER.is_match(message)
            {
                Some(message.to_string())
            } else {
                None
            }
        })
        .collect();
    let truncated = stack.len() > MAX_STACK_LINES;
    stack.truncate(MAX_STACK_LINES);
    (stack, truncated)
}

fn collect_native_stack(lines: &[Line], start: usize) -> (Vec<String>, bool) {
    let mut stack: Vec<String> = lines
        .iter()
        .skip(start)
        .filter_map(|line| {
            let message = line.message.trim();
            if NATIVE_FRAME.is_match(message) || BACKTRACE.is_match(message) {
                Some(message.to_string())
            } else {
                None
            }
        })
        .collect();
    let truncated = stack.len() > MAX_STACK_LINES;
    stack.truncate(MAX_STACK_LINES);
    (stack, truncated)
}

fn text_has_tombstone_body(lines: &[Line]) -> bool {
    lines.iter().any(|line| {
        BACKTRACE.is_match(&line.message)
            || NATIVE_FATAL.is_match(&line.message)
            || TOMBSTONE_SIGNAL.is_match(&line.message)
            || ABORT.is_match(&line.message)
    })
}

fn detect_source(lines: &[Line], text: &str, is_tombstone: bool, crash: &CrashInfo) -> SourceKind {
    let has_logcat =
        lines.iter().any(|line| line.is_logcat) || text.contains("--------- beginning of");
    if is_tombstone && has_logcat {
        SourceKind::Mixed
    } else if is_tombstone {
        SourceKind::Tombstone
    } else if has_logcat || crash.kind != CrashKind::NoCrash {
        SourceKind::Logcat
    } else {
        SourceKind::Unknown
    }
}

fn parse_meta(meta: Option<&Value>) -> (Option<Device>, Vec<String>) {
    let mut device = Device::default();
    let mut notes = Vec::new();
    let Some(object) = meta.and_then(Value::as_object) else {
        return (None, notes);
    };

    if let Some(raw_notes) = object.get("notes") {
        match raw_notes {
            Value::String(note) if !note.trim().is_empty() => notes.push(note.trim().to_string()),
            Value::Array(items) => notes.extend(
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|note| !note.is_empty())
                    .map(str::to_string),
            ),
            _ => {}
        }
    }

    if let Some(raw_device) = object.get("device").and_then(Value::as_object) {
        device.model = string_value(raw_device.get("model"));
        device.abi = string_value(raw_device.get("abi"));
        device.system_image = string_value(raw_device.get("system_image"));
        device.translation_layer = string_value(raw_device.get("translation_layer"));
        device.renderer = string_value(raw_device.get("renderer"));
        device.api_level = raw_device.get("api_level").and_then(|value| {
            value
                .as_u64()
                .map(|number| number as u32)
                .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        });
    }

    device.app_version = string_value(object.get("app_version"));
    device.qemu_version = string_value(object.get("qemu_version"));
    device.angle_version = string_value(object.get("angle_version"));

    let device = if device.is_empty() {
        None
    } else {
        Some(device)
    };
    (device, notes)
}

fn string_value(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn make_findings(
    crash: &CrashInfo,
    abort: Option<&str>,
    evidence: Option<&str>,
    redact: bool,
) -> Vec<Finding> {
    let package = crash.package.as_deref().unwrap_or("the app process");
    let mut findings = Vec::new();

    let (id, title, detail) = match crash.kind {
        CrashKind::FatalException => (
            "crash-fatal-exception",
            "Java fatal exception detected",
            format!("AndroidRuntime logged a FATAL EXCEPTION for {package}."),
        ),
        CrashKind::Anr => (
            "crash-anr",
            "Application Not Responding (ANR)",
            format!("The system reported an ANR for {package}."),
        ),
        CrashKind::NativeCrash => (
            "crash-native",
            "Native crash detected",
            format!(
                "A native Android crash was detected{}.",
                crash
                    .signal
                    .as_deref()
                    .map(|signal| format!(" with signal {signal}"))
                    .unwrap_or_default()
            ),
        ),
        CrashKind::Tombstone => (
            "crash-tombstone",
            "Tombstone detected",
            format!(
                "A tombstone was detected{}.",
                crash
                    .signal
                    .as_deref()
                    .map(|signal| format!(" with signal {signal}"))
                    .unwrap_or_default()
            ),
        ),
        CrashKind::NoCrash => (
            "crash-none",
            "No crash signature detected",
            "The input did not contain a recognized FATAL EXCEPTION, ANR, native crash, or tombstone marker."
                .to_string(),
        ),
    };

    findings.push(Finding {
        id: id.to_string(),
        title: title.to_string(),
        detail,
        evidence: evidence.map(str::to_string),
    });

    if let Some(abort) = abort {
        if matches!(crash.kind, CrashKind::NativeCrash | CrashKind::Tombstone) {
            findings.push(Finding {
                id: "native-abort-message".to_string(),
                title: "Native abort message present".to_string(),
                detail: "The crash included an abort message that may describe the triggering assertion or renderer error."
                    .to_string(),
                evidence: Some(abort.to_string()),
            });
        }
    }

    if !redact {
        findings.push(Finding {
            id: "redaction-disabled".to_string(),
            title: "Redaction disabled".to_string(),
            detail: "The report was generated without redaction and may contain personal or device-identifying data."
                .to_string(),
            evidence: None,
        });
    }

    findings
}

fn make_notes(meta_notes: Vec<String>, stack_notes: &[String], redact: bool) -> Vec<String> {
    let mut notes = meta_notes;
    notes.extend(stack_notes.iter().cloned());
    notes.push(
        "Classification is heuristic: listed signals are evidence, not a confirmed root cause."
            .to_string(),
    );
    if redact {
        notes.push(
            "Redaction is a best-effort pattern pass; review the report before sharing it publicly."
                .to_string(),
        );
    } else {
        notes.push("Redaction was disabled for this run.".to_string());
    }
    notes
}

fn utc_now() -> String {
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

fn table_cell(value: &str) -> String {
    value.replace('|', "\\|").replace(['\r', '\n'], " ")
}

fn render_markdown(report: &Report) -> String {
    let mut out = String::new();
    out.push_str("# EasyDroid Error Report\n\n");

    if let Some(package) = report
        .crash
        .package
        .as_deref()
        .or(report.source.package.as_deref())
    {
        let _ = writeln!(out, "**Package:** `{package}`\n");
    }

    let classification = &report.classification;
    let _ = writeln!(
        out,
        "**Severity:** `{}` &nbsp;|&nbsp; **Confidence:** {:.0}% &nbsp;|&nbsp; **Category:** `{}`\n",
        classification.severity.as_str().to_uppercase(),
        classification.confidence * 100.0,
        classification.category.as_str()
    );
    let _ = writeln!(out, "{}\n", classification.summary);

    out.push_str("### Signals\n\n");
    for signal in &classification.signals {
        let _ = writeln!(out, "- `{}` — {}", signal.id, signal.detail);
        if !signal.evidence.is_empty() {
            let _ = writeln!(out, "  > {}", signal.evidence);
        }
    }
    out.push('\n');

    out.push_str("## Device\n\n");
    match &report.device {
        Some(device) => {
            out.push_str("| Field | Value |\n| --- | --- |\n");
            for (label, value) in device_rows(device) {
                let _ = writeln!(out, "| {label} | {} |", table_cell(&value));
            }
            out.push('\n');
        }
        None => out.push_str("_No device metadata was supplied._\n\n"),
    }

    out.push_str("## Crash\n\n");
    out.push_str("| Field | Value |\n| --- | --- |\n");
    let _ = writeln!(out, "| Kind | `{}` |", report.crash.kind.as_str());
    for (label, value) in [
        ("Package", report.crash.package.as_deref()),
        ("Process", report.crash.process.as_deref()),
        ("Exception", report.crash.exception.as_deref()),
        ("Signal", report.crash.signal.as_deref()),
    ] {
        if let Some(value) = value {
            let _ = writeln!(out, "| {label} | {} |", table_cell(value));
        }
    }
    out.push_str("\n**Stack**\n\n```text\n");
    out.push_str(&report.crash.stack.join("\n"));
    out.push_str("\n```\n\n");

    out.push_str("## Findings\n\n");
    for finding in &report.findings {
        let _ = write!(out, "- **{}**: {}", finding.title, finding.detail);
        if let Some(evidence) = &finding.evidence {
            let _ = write!(out, "\n  > {}", evidence);
        }
        out.push('\n');
    }
    out.push('\n');

    out.push_str("## Suggestions\n\n");
    for suggestion in &report.suggestions {
        let _ = writeln!(out, "- {suggestion}");
    }
    out.push('\n');

    out.push_str("## Redactions\n\n");
    if report.redactions.enabled {
        let kinds = report
            .redactions
            .kinds
            .iter()
            .map(|kind| kind.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "Enabled: {} value(s) redacted ({}).\n",
            report.redactions.count,
            if kinds.is_empty() {
                "none"
            } else {
                kinds.as_str()
            }
        );
    } else {
        out.push_str("Disabled for this run.\n\n");
    }

    out.push_str("## Notes\n\n");
    for note in &report.notes {
        let _ = writeln!(out, "- {note}");
    }
    out.push_str(
        "\n_Generated locally by easydroid-reports (native Rust); nothing was uploaded._\n",
    );
    out
}

fn device_rows(device: &Device) -> Vec<(&'static str, String)> {
    let mut rows = Vec::new();
    if let Some(value) = &device.model {
        rows.push(("Model", value.clone()));
    }
    if let Some(value) = device.api_level {
        rows.push(("API level", value.to_string()));
    }
    if let Some(value) = &device.abi {
        rows.push(("ABI", value.clone()));
    }
    if let Some(value) = &device.system_image {
        rows.push(("System image", value.clone()));
    }
    if let Some(value) = &device.translation_layer {
        rows.push(("Translation layer", value.clone()));
    }
    if let Some(value) = &device.renderer {
        rows.push(("Renderer", value.clone()));
    }
    if let Some(value) = &device.app_version {
        rows.push(("App version", value.clone()));
    }
    if let Some(value) = &device.qemu_version {
        rows.push(("QEMU version", value.clone()));
    }
    if let Some(value) = &device.angle_version {
        rows.push(("ANGLE version", value.clone()));
    }
    rows
}

pub fn analyze(text: &str, meta: Option<&Value>, redact_enabled: bool) -> Analysis {
    let lines = parse_lines(text);
    let line_count = text.lines().count();
    let process = find_process(&lines);
    let package = package_from_process(process.as_deref());

    let fatal_index = find_index(&lines, &FATAL);
    let anr_index = find_index(&lines, &ANR);
    let native_index = find_index(&lines, &NATIVE_FATAL);
    let has_stars = lines.iter().any(|line| STARS.is_match(&line.message));
    let has_fingerprint = lines.iter().any(|line| FINGERPRINT.is_match(&line.message));
    let is_tombstone = has_stars || (has_fingerprint && text_has_tombstone_body(&lines));

    let abort_message = find_abort(&lines);
    let anr_reason = find_reason(&lines);
    let signal = find_signal(&lines);
    let mut stack_notes = Vec::new();
    let mut evidence = None;

    let crash = if let Some(index) = fatal_index {
        let exception = find_exception(&lines, index + 1);
        let (stack, truncated) = collect_java_stack(&lines, index + 1);
        if truncated {
            stack_notes.push(format!(
                "The Java stack was truncated to {MAX_STACK_LINES} lines."
            ));
        }
        evidence = Some(lines[index].message.trim().to_string());
        CrashInfo {
            kind: CrashKind::FatalException,
            package: package.clone(),
            process: process.clone(),
            exception,
            signal: None,
            stack,
        }
    } else if let Some(index) = anr_index {
        let package = ANR
            .captures(&lines[index].message)
            .and_then(|caps| caps.name("package"))
            .map(|m| m.as_str().to_string())
            .or_else(|| package.clone());
        let (stack, truncated) = collect_anr_stack(&lines, index + 1);
        if truncated {
            stack_notes.push(format!(
                "The ANR stack was truncated to {MAX_STACK_LINES} lines."
            ));
        }
        evidence = Some(lines[index].message.trim().to_string());
        CrashInfo {
            kind: CrashKind::Anr,
            package,
            process: process.clone().or_else(|| {
                ANR.captures(&lines[index].message)
                    .and_then(|caps| caps.name("package"))
                    .map(|m| m.as_str().to_string())
            }),
            exception: find_exception(&lines, index + 1),
            signal: None,
            stack,
        }
    } else if is_tombstone {
        let (stack, truncated) = collect_native_stack(&lines, 0);
        if truncated {
            stack_notes.push(format!(
                "The native backtrace was truncated to {MAX_STACK_LINES} lines."
            ));
        }
        evidence = signal.clone().or_else(|| abort_message.clone());
        CrashInfo {
            kind: CrashKind::Tombstone,
            package: package.clone(),
            process: process.clone(),
            exception: None,
            signal,
            stack,
        }
    } else if let Some(index) = native_index {
        let (stack, truncated) = collect_native_stack(&lines, index);
        if truncated {
            stack_notes.push(format!(
                "The native backtrace was truncated to {MAX_STACK_LINES} lines."
            ));
        }
        evidence = Some(lines[index].message.trim().to_string());
        CrashInfo {
            kind: CrashKind::NativeCrash,
            package: package.clone(),
            process: process.clone(),
            exception: None,
            signal,
            stack,
        }
    } else {
        CrashInfo::none()
    };

    let source_kind = detect_source(&lines, text, is_tombstone, &crash);
    let classified = classify::classify(text);
    let findings = make_findings(
        &crash,
        abort_message.as_deref(),
        evidence.as_deref(),
        redact_enabled,
    );
    let (device, meta_notes) = parse_meta(meta);
    let mut notes = make_notes(meta_notes, &stack_notes, redact_enabled);
    if let Some(reason) = &anr_reason {
        notes.insert(0, format!("ANR reason: {reason}"));
    }

    let mut report = Report {
        report_version: REPORT_VERSION.to_string(),
        tool: Tool {
            name: TOOL_NAME.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        },
        generated_at: utc_now(),
        source: SourceInfo {
            kind: source_kind,
            line_count,
            package: crash.package.clone(),
        },
        device,
        classification: classified.classification,
        crash,
        findings,
        suggestions: classified.suggestions,
        redactions: Redactions {
            enabled: redact_enabled,
            count: 0,
            kinds: Vec::new(),
        },
        notes,
    };

    if redact_enabled {
        let mut value = serde_json::to_value(&report).expect("report serializes");
        let (count, kinds) = redact::redact_json(&mut value);
        value["redactions"] = serde_json::json!({
            "enabled": true,
            "count": count,
            "kinds": kinds,
        });
        report = serde_json::from_value(value).expect("redacted report deserializes");
    }

    let markdown = render_markdown(&report);
    Analysis { report, markdown }
}
