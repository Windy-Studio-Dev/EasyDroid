# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors

"""Command-line entry point for easydroid-reports."""

import argparse
import json
import sys
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Dict, List, Optional, Sequence

from . import __version__
from .classify import classify
from .models import (
    CrashInfo,
    Device,
    Finding,
    Redactions,
    Report,
    SourceInfo,
)
from .redact import ordered_kinds, redact_object
from .render import render_markdown
from .sources import InputError, analyze_text, load_metadata, read_text_file

_TOOL_VERSION = __version__


def _utc_now_iso() -> str:
    return (
        datetime.now(timezone.utc)
        .replace(microsecond=0)
        .isoformat()
        .replace("+00:00", "Z")
    )


def _make_findings(analysis: Any, redact_enabled: bool) -> List[Finding]:
    findings: List[Finding] = []
    crash: CrashInfo = analysis.crash
    evidence = analysis.crash_evidence
    package = crash.package or "the app process"

    if crash.kind == "fatal_exception":
        detail = "AndroidRuntime logged a FATAL EXCEPTION for {}.".format(package)
        if crash.exception:
            detail += " The top exception was extracted into the crash block."
        findings.append(
            Finding(
                id="crash-fatal-exception",
                title="Java fatal exception detected",
                detail=detail,
                evidence=evidence or crash.exception,
            )
        )
    elif crash.kind == "anr":
        detail = "The system reported an ANR for {}.".format(package)
        if analysis.anr_reason:
            detail += " Reason: {}".format(analysis.anr_reason)
        findings.append(
            Finding(
                id="crash-anr",
                title="Application Not Responding (ANR)",
                detail=detail,
                evidence=evidence,
            )
        )
    elif crash.kind == "native_crash":
        detail = "A native Android crash was detected."
        if crash.signal:
            detail += " Signal: {}.".format(crash.signal)
        findings.append(
            Finding(
                id="crash-native",
                title="Native crash detected",
                detail=detail,
                evidence=evidence,
            )
        )
    elif crash.kind == "tombstone":
        detail = "A tombstone was detected."
        if crash.signal:
            detail += " Signal: {}.".format(crash.signal)
        findings.append(
            Finding(
                id="crash-tombstone",
                title="Tombstone detected",
                detail=detail,
                evidence=evidence,
            )
        )
    else:
        findings.append(
            Finding(
                id="crash-none",
                title="No crash signature detected",
                detail=(
                    "The input did not contain a recognized FATAL EXCEPTION, "
                    "ANR, native crash, or tombstone marker."
                ),
            )
        )

    if analysis.abort_message and crash.kind in ("native_crash", "tombstone"):
        findings.append(
            Finding(
                id="native-abort-message",
                title="Native abort message present",
                detail=(
                    "The tombstone/native crash included an abort message. It may "
                    "describe the triggering library assertion or renderer error."
                ),
                evidence=analysis.abort_message,
            )
        )

    if not redact_enabled:
        findings.append(
            Finding(
                id="redaction-disabled",
                title="Redaction disabled",
                detail=(
                    "The report was generated with --no-redact and may contain "
                    "personal or device-identifying data. Review it before sharing."
                ),
            )
        )
    return findings


def _make_notes(analysis: Any, meta_notes: Sequence[str], redact_enabled: bool) -> List[str]:
    notes: List[str] = list(meta_notes)
    notes.extend(analysis.notes)
    notes.append(
        "Classification is heuristic: listed signals are evidence, not a confirmed root cause."
    )
    if redact_enabled:
        notes.append(
            "Redaction is a best-effort pattern pass; review the report before sharing it publicly."
        )
    else:
        notes.append("Redaction was disabled for this run.")
    return notes


def build_report_from_text(
    text: str,
    device: Optional[Device] = None,
    meta_notes: Optional[Sequence[str]] = None,
    redact: bool = True,
    generated_at: Optional[str] = None,
) -> Dict[str, Any]:
    """Build the final report dictionary from already-loaded input."""

    analysis = analyze_text(text)
    classification = classify(text, analysis.crash, device)
    findings = _make_findings(analysis, redact)
    notes = _make_notes(analysis, meta_notes or (), redact)
    report = Report(
        source=analysis.source,
        device=device,
        classification=classification,
        crash=analysis.crash,
        findings=findings,
        suggestions=list(classification.suggestions),
        redactions=Redactions(enabled=redact),
        notes=notes,
        generated_at=generated_at or _utc_now_iso(),
    )
    document = report.to_dict()
    if redact:
        redacted, counts = redact_object(document)
        total = sum(counts.values())
        redacted["redactions"] = {
            "enabled": True,
            "count": total,
            "kinds": ordered_kinds(counts),
        }
        return redacted
    document["redactions"] = {"enabled": False, "count": 0, "kinds": []}
    return document


def build_report(
    log_path: str,
    meta_path: Optional[str] = None,
    redact: bool = True,
    generated_at: Optional[str] = None,
) -> Dict[str, Any]:
    """Read input files and return a report dictionary."""

    text = read_text_file(log_path)
    device: Optional[Device] = None
    meta_notes: List[str] = []
    if meta_path:
        device, meta_notes = load_metadata(meta_path)
    return build_report_from_text(
        text,
        device=device,
        meta_notes=meta_notes,
        redact=redact,
        generated_at=generated_at,
    )


def _ensure_parent(path: Path) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)


def _write_json(path: Path, document: Dict[str, Any]) -> None:
    _ensure_parent(path)
    path.write_text(
        json.dumps(document, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )


def _write_markdown(path: Path, document: Dict[str, Any]) -> None:
    _ensure_parent(path)
    path.write_text(render_markdown(document), encoding="utf-8")


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="easydroid-reports",
        description=(
            "Convert EasyDroid logcat/tombstone text into a redacted, "
            "classified JSON or Markdown error report."
        ),
    )
    parser.add_argument(
        "--version",
        action="version",
        version="%(prog)s {}".format(_TOOL_VERSION),
    )
    subparsers = parser.add_subparsers(dest="command", required=True)
    analyze = subparsers.add_parser(
        "analyze",
        help="analyze a logcat/tombstone file",
        description="Analyze logcat text, a tombstone, or mixed input.",
    )
    analyze.add_argument(
        "--version",
        action="version",
        version="easydroid-reports {}".format(_TOOL_VERSION),
    )
    analyze.add_argument(
        "--log",
        required=True,
        metavar="PATH",
        help="logcat text, tombstone text, or mixed input",
    )
    analyze.add_argument(
        "--meta",
        metavar="PATH",
        help="optional JSON metadata (app/QEMU/ANGLE versions and device details)",
    )
    analyze.add_argument(
        "--json-out",
        metavar="PATH",
        help="write the JSON report to PATH instead of stdout",
    )
    analyze.add_argument(
        "--md-out",
        metavar="PATH",
        help="also write a Markdown report to PATH",
    )
    analyze.add_argument(
        "--no-redact",
        action="store_true",
        help="disable redaction and record a warning finding",
    )
    return parser


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(list(argv) if argv is not None else None)

    try:
        text = read_text_file(args.log)
        device: Optional[Device] = None
        meta_notes: List[str] = []
        if args.meta:
            device, meta_notes = load_metadata(args.meta)
    except InputError as exc:
        print("easydroid-reports: error: {}".format(exc), file=sys.stderr)
        return 2

    try:
        document = build_report_from_text(
            text,
            device=device,
            meta_notes=meta_notes,
            redact=not args.no_redact,
        )
        if args.json_out:
            _write_json(Path(args.json_out), document)
        else:
            sys.stdout.write(
                json.dumps(document, indent=2, ensure_ascii=False) + "\n"
            )
            sys.stdout.flush()
        if args.md_out:
            _write_markdown(Path(args.md_out), document)
    except Exception as exc:  # noqa: BLE001 - CLI boundary maps failures to exit 1
        print(
            "easydroid-reports: unexpected failure: {}: {}".format(
                type(exc).__name__, exc
            ),
            file=sys.stderr,
        )
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())