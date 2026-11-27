# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors

"""Dataclasses for the EasyDroid error report JSON document.

The model deliberately mirrors ``schema/report.schema.json``.  Optional
fields are omitted from :meth:`Report.to_dict` instead of being serialised as
``null`` so the JSON document stays friendly to downstream Rust structs.
"""

from dataclasses import dataclass, field
from typing import Any, Dict, List, Optional

from . import __version__

REPORT_VERSION = "1.0"
TOOL_NAME = "easydroid-reports"
TOOL_VERSION = __version__


def _without_none(values: Dict[str, Any]) -> Dict[str, Any]:
    return {key: value for key, value in values.items() if value is not None}


@dataclass
class SourceInfo:
    """Description of the parsed input."""

    kind: str
    line_count: int
    package: Optional[str] = None

    def to_dict(self) -> Dict[str, Any]:
        return _without_none(
            {"kind": self.kind, "line_count": self.line_count, "package": self.package}
        )


@dataclass
class Device:
    """Optional device and emulator metadata supplied through ``--meta``."""

    model: Optional[str] = None
    api_level: Optional[int] = None
    abi: Optional[str] = None
    system_image: Optional[str] = None
    translation_layer: Optional[str] = None
    renderer: Optional[str] = None
    app_version: Optional[str] = None
    qemu_version: Optional[str] = None
    angle_version: Optional[str] = None

    def is_empty(self) -> bool:
        return not any(
            value is not None
            for value in (
                self.model,
                self.api_level,
                self.abi,
                self.system_image,
                self.translation_layer,
                self.renderer,
                self.app_version,
                self.qemu_version,
                self.angle_version,
            )
        )

    def to_dict(self) -> Dict[str, Any]:
        return _without_none(
            {
                "model": self.model,
                "api_level": self.api_level,
                "abi": self.abi,
                "system_image": self.system_image,
                "translation_layer": self.translation_layer,
                "renderer": self.renderer,
                "app_version": self.app_version,
                "qemu_version": self.qemu_version,
                "angle_version": self.angle_version,
            }
        )


@dataclass
class Signal:
    """A concrete signature that contributed to a classification."""

    id: str
    evidence: str
    detail: str

    def to_dict(self) -> Dict[str, Any]:
        return {"id": self.id, "evidence": self.evidence, "detail": self.detail}


@dataclass
class Classification:
    """Heuristic category with confidence and supporting signals."""

    category: str
    severity: str
    confidence: float
    summary: str
    signals: List[Signal] = field(default_factory=list)
    # Human-actionable advice belongs at the top level of the report, not in
    # the classification object that is serialised.
    suggestions: List[str] = field(default_factory=list)

    def to_dict(self) -> Dict[str, Any]:
        return {
            "category": self.category,
            "severity": self.severity,
            "confidence": self.confidence,
            "summary": self.summary,
            "signals": [signal.to_dict() for signal in self.signals],
        }


@dataclass
class CrashInfo:
    """Crash data extracted from logcat, a tombstone, or mixed input."""

    kind: str
    package: Optional[str] = None
    process: Optional[str] = None
    exception: Optional[str] = None
    signal: Optional[str] = None
    stack: List[str] = field(default_factory=list)

    def to_dict(self) -> Dict[str, Any]:
        return _without_none(
            {
                "kind": self.kind,
                "package": self.package,
                "process": self.process,
                "exception": self.exception,
                "signal": self.signal,
                "stack": list(self.stack),
            }
        )


@dataclass
class Finding:
    """A human-readable observation discovered while parsing."""

    id: str
    title: str
    detail: str
    evidence: Optional[str] = None

    def to_dict(self) -> Dict[str, Any]:
        return _without_none(
            {
                "id": self.id,
                "title": self.title,
                "detail": self.detail,
                "evidence": self.evidence,
            }
        )


@dataclass
class Redactions:
    """Summary of the redaction pass."""

    enabled: bool
    count: int = 0
    kinds: List[str] = field(default_factory=list)

    def to_dict(self) -> Dict[str, Any]:
        return {
            "enabled": self.enabled,
            "count": self.count,
            "kinds": list(self.kinds),
        }


@dataclass
class Report:
    """The complete report document."""

    source: SourceInfo
    classification: Classification
    crash: CrashInfo
    findings: List[Finding]
    suggestions: List[str]
    redactions: Redactions
    notes: List[str]
    generated_at: str
    device: Optional[Device] = None
    report_version: str = REPORT_VERSION

    def to_dict(self) -> Dict[str, Any]:
        document: Dict[str, Any] = {
            "report_version": self.report_version,
            "tool": {"name": TOOL_NAME, "version": TOOL_VERSION},
            "generated_at": self.generated_at,
            "source": self.source.to_dict(),
        }
        if self.device is not None:
            document["device"] = self.device.to_dict()
        document.update(
            {
                "classification": self.classification.to_dict(),
                "crash": self.crash.to_dict(),
                "findings": [finding.to_dict() for finding in self.findings],
                "suggestions": list(self.suggestions),
                "redactions": self.redactions.to_dict(),
                "notes": list(self.notes),
            }
        )
        return document