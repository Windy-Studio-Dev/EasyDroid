# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors

"""Markdown rendering for a report dictionary."""

from typing import Any, Dict, List, Mapping, Optional

_DEVICE_LABELS = (
    ("app_version", "App version"),
    ("qemu_version", "QEMU"),
    ("angle_version", "ANGLE"),
    ("model", "Model"),
    ("api_level", "API level"),
    ("abi", "ABI"),
    ("system_image", "System image"),
    ("translation_layer", "Translation layer"),
    ("renderer", "Renderer"),
)


def _text(value: Any) -> str:
    if value is None:
        return ""
    return " ".join(str(value).split())


def _table_cell(value: Any) -> str:
    return _text(value).replace("|", "\\|")


def _stack_block(stack: List[str]) -> str:
    if not stack:
        return "_No stack frames were extracted._"
    return "\n".join("    " + _text(line) for line in stack if _text(line))


def render_markdown(report: Mapping[str, Any]) -> str:
    """Render the report as a concise GitHub-friendly Markdown document."""

    classification = report.get("classification", {})
    source = report.get("source", {})
    crash = report.get("crash", {})
    redactions = report.get("redactions", {})
    device = report.get("device")
    lines: List[str] = []

    title = "# EasyDroid Error Report"
    lines.append(title)
    lines.append("")
    package = crash.get("package") or source.get("package")
    if package:
        lines.append("**Package:** `{}`".format(package))
        lines.append("")
    lines.append(
        "**Severity:** `{}` &nbsp;|&nbsp; **Confidence:** {:.0f}% &nbsp;|&nbsp; "
        "**Category:** `{}`".format(
            str(classification.get("severity", "info")).upper(),
            float(classification.get("confidence", 0.0)) * 100,
            classification.get("category", "unknown"),
        )
    )
    lines.append("")
    summary = _text(classification.get("summary", ""))
    if summary:
        lines.append(summary)
        lines.append("")

    signals = classification.get("signals", [])
    if signals:
        lines.append("### Signals")
        lines.append("")
        for signal in signals:
            evidence = _text(signal.get("evidence", ""))
            lines.append(
                "- `{}` — {}".format(signal.get("id", "signal"), _text(signal.get("detail", "")))
            )
            if evidence:
                lines.append("  > {}".format(evidence))
        lines.append("")

    lines.append("## Device")
    lines.append("")
    if isinstance(device, dict) and device:
        lines.append("| Field | Value |")
        lines.append("| --- | --- |")
        for key, label in _DEVICE_LABELS:
            if key in device and device[key] is not None:
                lines.append(
                    "| {} | {} |".format(label, _table_cell(device[key]))
                )
        lines.append("")
    else:
        lines.append("_No device metadata was supplied._")
        lines.append("")

    lines.append("## Crash")
    lines.append("")
    lines.append("| Field | Value |")
    lines.append("| --- | --- |")
    lines.append("| Kind | `{}` |".format(crash.get("kind", "none")))
    for key, label in (
        ("package", "Package"),
        ("process", "Process"),
        ("exception", "Exception"),
        ("signal", "Signal"),
    ):
        if crash.get(key):
            lines.append("| {} | {} |".format(label, _table_cell(crash[key])))
    lines.append("")
    lines.append("**Stack**")
    lines.append("")
    lines.append(_stack_block(crash.get("stack", [])))
    lines.append("")

    lines.append("## Findings")
    lines.append("")
    findings = report.get("findings", [])
    if not findings:
        lines.append("_No findings._")
    for finding in findings:
        lines.append(
            "- **{}** (`{}`): {}".format(
                _text(finding.get("title", "Finding")),
                finding.get("id", "finding"),
                _text(finding.get("detail", "")),
            )
        )
        evidence = _text(finding.get("evidence", ""))
        if evidence:
            lines.append("  > {}".format(evidence))
    lines.append("")

    lines.append("## Suggestions")
    lines.append("")
    suggestions = report.get("suggestions", [])
    if not suggestions:
        lines.append("_No suggestions._")
    for index, suggestion in enumerate(suggestions, 1):
        lines.append("{}. {}".format(index, _text(suggestion)))
    lines.append("")

    lines.append("## Privacy")
    lines.append("")
    count = int(redactions.get("count", 0))
    kinds = redactions.get("kinds", [])
    if redactions.get("enabled", True):
        if count:
            lines.append(
                "Redaction enabled: **{}** value(s) removed ({}).".format(
                    count,
                    ", ".join("`{}`".format(kind) for kind in kinds) or "no kinds",
                )
            )
        else:
            lines.append(
                "Redaction enabled; no matching personal or device-identifying "
                "values were detected."
            )
    else:
        lines.append(
            "**Redaction disabled** with `--no-redact`; this report may contain "
            "personal or device-identifying data."
        )
    lines.append("")

    notes = report.get("notes", [])
    if notes:
        lines.append("## Notes")
        lines.append("")
        for note in notes:
            lines.append("- {}".format(_text(note)))
        lines.append("")

    lines.append("---")
    lines.append("")
    lines.append(
        "Generated by easydroid-reports (v{}) at {}".format(
            report.get("tool", {}).get("version", "unknown"),
            report.get("generated_at", "unknown time"),
        )
    )
    lines.append("")
    return "\n".join(lines)