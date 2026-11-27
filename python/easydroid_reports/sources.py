# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors

"""Parsing for logcat text, Android tombstones, and optional metadata.

The parser is intentionally tolerant: real reports often mix ``threadtime``
logcat rows, ``brief`` rows, and raw tombstone sections in one file.  It
extracts only the fields required by the report schema and never executes or
evaluates input.
"""

import json
import re
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple, Union

from .models import CrashInfo, Device, SourceInfo

MAX_STACK_LINES = 60

# logcat threadtime: "09-14 10:22:01.123  4321  4321 E AndroidRuntime: msg"
_THREADTIME_RE = re.compile(
    r"^(?:\d{4}-)?\d{2}-\d{2}\s+\d{2}:\d{2}:\d{2}\.\d{3}\s+"
    r"(?P<pid>\d+)\s+(?P<tid>\d+)\s+(?P<level>[VDIWEFA])\s+"
    r"(?P<tag>.+?):\s?(?P<message>.*)$"
)

# logcat brief: "E/AndroidRuntime( 4321): msg"
_BRIEF_RE = re.compile(
    r"^(?P<level>[VDIWEFA])/(?P<tag>[^(]+?)\s*"
    r"\(\s*(?P<pid>\d+)\s*\):\s?(?P<message>.*)$"
)

_FATAL_RE = re.compile(r"FATAL EXCEPTION", re.IGNORECASE)
_ANR_RE = re.compile(r"\bANR in\s+(?P<package>[A-Za-z0-9_.]+)")
_TOMBSTONE_STARS_RE = re.compile(r"^\s*\*\*\*\s+\*\*\*\s+\*\*\*")
_BUILD_FINGERPRINT_RE = re.compile(r"^\s*Build fingerprint:", re.IGNORECASE)
_BACKTRACE_RE = re.compile(r"^\s*backtrace:\s*$", re.IGNORECASE)
_ABORT_RE = re.compile(r"^\s*Abort message:\s*(?P<message>.*)$", re.IGNORECASE)
_REASON_RE = re.compile(r"^\s*Reason:\s*(?P<message>.*)$", re.IGNORECASE)
_NATIVE_FATAL_RE = re.compile(
    r"Fatal signal\s+(?P<number>\d+)\s+\((?P<name>[A-Z0-9_]+)\)",
    re.IGNORECASE,
)
_TOMBSTONE_SIGNAL_RE = re.compile(
    r"^\s*signal\s+(?P<number>\d+)\s+\((?P<name>[^)]+)\)", re.IGNORECASE
)
_NUMBER_ONLY_SIGNAL_RE = re.compile(r"^\s*signal\s+(?P<number>\d+)\b", re.IGNORECASE)
_PROCESS_RE = re.compile(r"^\s*Process:\s*(?P<process>[^\s,]+)", re.IGNORECASE)
_CMD_LINE_RE = re.compile(r"^\s*(?:Cmd line|Cmdline|Command line):\s*(?P<process>[^\s,]+)", re.IGNORECASE)
_NAME_RE = re.compile(r"^\s*name:\s*(?P<process>[^\s,]+)", re.IGNORECASE)
_ANGLE_MARK_RE = re.compile(r">>>\s*(?P<process>[^\s<]+)\s*<<<")
_TID_NAME_RE = re.compile(
    r"in tid\s+\d+\s+\((?P<process>[^)]+)\)", re.IGNORECASE
)
_JAVA_EXCEPTION_RE = re.compile(
    r"^(?:Caused by:\s*)?"
    r"(?P<name>(?:[A-Za-z_$][\w$]*\.)+[A-Za-z_$][\w$]*"
    r"(?:Exception|Error|Throwable))"
    r"(?::\s*(?P<message>.*))?$"
)
_AT_RE = re.compile(r"^at\s+\S")
_CAUSED_RE = re.compile(r"^(?:Caused by|Suppressed):")
_MORE_RE = re.compile(r"^\.\.\.\s+\d+\s+more$")
_NATIVE_FRAME_RE = re.compile(r"^#\d+\s+\S")

_SIGNAL_NAMES = {
    1: "SIGHUP",
    2: "SIGINT",
    3: "SIGQUIT",
    4: "SIGILL",
    5: "SIGTRAP",
    6: "SIGABRT",
    7: "SIGBUS",
    8: "SIGFPE",
    9: "SIGKILL",
    11: "SIGSEGV",
    13: "SIGPIPE",
    15: "SIGTERM",
    16: "SIGSTKFLT",
    31: "SIGSYS",
}


class InputError(Exception):
    """Bad input: unreadable file, malformed metadata, or invalid values."""


@dataclass
class LogcatLine:
    """A line with its logcat envelope removed when present."""

    raw: str
    message: str
    tag: Optional[str] = None
    level: Optional[str] = None
    pid: Optional[str] = None
    tid: Optional[str] = None

    @property
    def is_logcat(self) -> bool:
        return self.tag is not None


@dataclass
class SourceAnalysis:
    """Parsed source plus observations used by the report builder."""

    source: SourceInfo
    crash: CrashInfo
    abort_message: Optional[str] = None
    anr_reason: Optional[str] = None
    crash_evidence: Optional[str] = None
    package: Optional[str] = None
    notes: List[str] = field(default_factory=list)


def read_text_file(path: Union[str, Path]) -> str:
    """Read a UTF-8 text file, raising :class:`InputError` on I/O failure."""

    file_path = Path(path)
    try:
        text = file_path.read_text(encoding="utf-8", errors="replace")
    except OSError as exc:
        detail = exc.strerror or str(exc)
        raise InputError("cannot read {}: {}".format(file_path, detail)) from exc
    if text.startswith("\ufeff"):
        text = text[1:]
    return text


def parse_logcat_line(raw: str) -> Optional[LogcatLine]:
    """Parse a threadtime or brief logcat line, returning ``None`` if not one."""

    match = _THREADTIME_RE.match(raw)
    if match:
        return LogcatLine(
            raw=raw,
            message=match.group("message"),
            tag=match.group("tag").strip(),
            level=match.group("level"),
            pid=match.group("pid"),
            tid=match.group("tid"),
        )
    match = _BRIEF_RE.match(raw)
    if match:
        return LogcatLine(
            raw=raw,
            message=match.group("message"),
            tag=match.group("tag").strip(),
            level=match.group("level"),
            pid=match.group("pid"),
        )
    return None


def _logical_lines(text: str) -> List[LogcatLine]:
    lines: List[LogcatLine] = []
    for raw in text.splitlines():
        parsed = parse_logcat_line(raw)
        if parsed is not None:
            lines.append(parsed)
        else:
            lines.append(LogcatLine(raw=raw, message=raw.strip()))
    return lines


def _first_marker(lines: List[LogcatLine], pattern: re.Pattern) -> Optional[int]:
    for index, line in enumerate(lines):
        if pattern.search(line.message):
            return index
    return None


def _find_process(lines: List[LogcatLine]) -> Optional[str]:
    patterns = (_PROCESS_RE, _CMD_LINE_RE, _NAME_RE, _ANGLE_MARK_RE, _TID_NAME_RE)
    for pattern in patterns:
        for line in lines:
            match = pattern.search(line.message)
            if match:
                value = match.group("process").strip().strip("\"'")
                if value:
                    return value
    return None


def _package_from_process(process: Optional[str]) -> Optional[str]:
    if not process:
        return None
    package = process.split(":", 1)[0].strip()
    if re.match(r"^[A-Za-z0-9_]+(?:\.[A-Za-z0-9_]+)+$", package):
        return package
    return None


def _first_exception(lines: List[LogcatLine], start: int, limit: int = 80) -> Optional[Tuple[str, int]]:
    end = min(len(lines), start + limit)
    for index in range(start, end):
        text = lines[index].message.strip()
        if not text or text.startswith("Caused by:"):
            continue
        if _JAVA_EXCEPTION_RE.match(text):
            return text, index
    return None


def _stack_is_candidate(text: str, native: bool = False) -> bool:
    if not text:
        return False
    if native:
        return bool(_BACKTRACE_RE.match(text) or _NATIVE_FRAME_RE.match(text))
    return bool(
        _AT_RE.match(text)
        or _CAUSED_RE.match(text)
        or _MORE_RE.match(text)
        or _JAVA_EXCEPTION_RE.match(text)
    )


def _collect_stack(
    lines: List[LogcatLine],
    start: int,
    native: bool = False,
    allow_nonmatching: bool = False,
) -> Tuple[List[str], bool]:
    """Collect readable stack lines, capped at :data:`MAX_STACK_LINES`."""

    collected: List[str] = []
    for line in lines[start:]:
        text = line.message.strip()
        if not text:
            continue
        if _stack_is_candidate(text, native=native):
            if text not in collected:
                collected.append(text)
        elif native and _ABORT_RE.match(text):
            continue
        elif not collected and not native:
            # Metadata and the raw FATAL marker may precede the exception.
            if _FATAL_RE.search(text) or _PROCESS_RE.match(text):
                continue
            if text.startswith("PID:") or text.startswith("Flags:"):
                continue
        elif collected and not allow_nonmatching:
            # Stop once a contiguous stack has ended.
            break
        if len(collected) >= MAX_STACK_LINES:
            return collected, True
    return collected, False


def _format_signal(number: str, name: Optional[str] = None) -> str:
    if name:
        return "{} ({})".format(name.strip().upper(), number)
    try:
        mapped = _SIGNAL_NAMES.get(int(number))
    except ValueError:
        mapped = None
    return "{} ({})".format(mapped, number) if mapped else "signal {}".format(number)


def _find_signal(lines: List[LogcatLine]) -> Optional[str]:
    for line in lines:
        match = _NATIVE_FATAL_RE.search(line.message)
        if match:
            return _format_signal(match.group("number"), match.group("name"))
    for line in lines:
        match = _TOMBSTONE_SIGNAL_RE.search(line.message)
        if match:
            return _format_signal(match.group("number"), match.group("name"))
    for line in lines:
        match = _NUMBER_ONLY_SIGNAL_RE.search(line.message)
        if match:
            return _format_signal(match.group("number"))
    return None


def _find_abort_message(lines: List[LogcatLine]) -> Optional[str]:
    for line in lines:
        match = _ABORT_RE.match(line.message)
        if match:
            message = match.group("message").strip()
            if message:
                return message.strip("\"'")
    return None


def _find_reason(lines: List[LogcatLine]) -> Optional[str]:
    for line in lines:
        match = _REASON_RE.match(line.message)
        if match:
            message = match.group("message").strip()
            if message:
                return message
    return None


def _text_has_tombstone_body(lines: List[LogcatLine]) -> bool:
    return any(
        _BACKTRACE_RE.match(line.message)
        or _NATIVE_FATAL_RE.search(line.message)
        or _TOMBSTONE_SIGNAL_RE.search(line.message)
        or _ABORT_RE.match(line.message)
        for line in lines
    )


def _fatal_crash(
    lines: List[LogcatLine], fatal_index: int, process: Optional[str]
) -> Tuple[CrashInfo, Optional[str], List[str]]:
    exception_result = _first_exception(lines, fatal_index + 1)
    exception = exception_result[0] if exception_result else None
    stack, truncated = _collect_stack(lines, fatal_index + 1)
    notes: List[str] = []
    if truncated:
        notes.append(
            "The Java stack was truncated to {} lines.".format(MAX_STACK_LINES)
        )
    package = _package_from_process(process)
    crash = CrashInfo(
        kind="fatal_exception",
        package=package,
        process=process,
        exception=exception,
        stack=stack,
    )
    evidence = lines[fatal_index].message.strip()
    return crash, evidence, notes


def _anr_crash(
    lines: List[LogcatLine], anr_index: int, process: Optional[str]
) -> Tuple[CrashInfo, Optional[str], Optional[str], List[str]]:
    anr_line = lines[anr_index].message
    match = _ANR_RE.search(anr_line)
    package = match.group("package") if match else None
    if package is None:
        package = _package_from_process(process)
    if process is None:
        process = package
    exception_result = _first_exception(lines, anr_index + 1, limit=200)
    exception = exception_result[0] if exception_result else None
    stack, truncated = _collect_stack(
        lines, anr_index + 1, allow_nonmatching=True
    )
    # ANR traces include readable thread headers such as `"main" prio=5 ...`.
    for line in lines[anr_index + 1 :]:
        text = line.message.strip()
        if re.match(r'^"[\w .@-]+"\s+prio=', text) and text not in stack:
            stack.append(text)
        if len(stack) >= MAX_STACK_LINES:
            break
    stack = stack[:MAX_STACK_LINES]
    notes: List[str] = []
    if truncated or len(stack) >= MAX_STACK_LINES:
        notes.append(
            "The ANR stack was truncated to {} lines.".format(MAX_STACK_LINES)
        )
    crash = CrashInfo(
        kind="anr",
        package=package,
        process=process,
        exception=exception,
        stack=stack,
    )
    reason = _find_reason(lines)
    return crash, anr_line.strip(), reason, notes


def _native_crash(
    lines: List[LogcatLine],
    process: Optional[str],
    kind: str,
    marker_index: Optional[int],
) -> Tuple[CrashInfo, Optional[str], List[str]]:
    start = 0 if marker_index is None else marker_index
    # Include earlier tombstone/backtrace context when the signal header comes
    # before the frames.
    stack, truncated = _collect_stack(lines, start, native=True)
    if not stack and marker_index is not None:
        stack, truncated = _collect_stack(lines, 0, native=True)
    package = _package_from_process(process)
    crash = CrashInfo(
        kind=kind,
        package=package,
        process=process,
        signal=_find_signal(lines),
        stack=stack,
    )
    evidence: Optional[str] = None
    for line in lines:
        if _NATIVE_FATAL_RE.search(line.message) or _TOMBSTONE_SIGNAL_RE.search(
            line.message
        ):
            evidence = line.message.strip()
            break
    notes: List[str] = []
    if truncated:
        notes.append(
            "The native backtrace was truncated to {} lines.".format(
                MAX_STACK_LINES
            )
        )
    return crash, evidence, notes


def _detect_source_kind(
    lines: List[LogcatLine], crash_kind: str, is_tombstone: bool
) -> str:
    has_logcat = any(line.is_logcat for line in lines) or any(
        line.message.startswith("--------- beginning of") for line in lines
    )
    non_tombstone_crash = crash_kind in ("fatal_exception", "anr", "native_crash")
    if is_tombstone and has_logcat:
        return "mixed"
    if is_tombstone:
        return "tombstone"
    if has_logcat or non_tombstone_crash:
        return "logcat"
    return "unknown"


def analyze_text(text: str) -> SourceAnalysis:
    """Parse crash information from mixed logcat/tombstone text."""

    lines = _logical_lines(text)
    line_count = len(text.splitlines())
    fatal_index = _first_marker(lines, _FATAL_RE)
    anr_index = _first_marker(lines, _ANR_RE)
    process = _find_process(lines)
    has_stars = any(_TOMBSTONE_STARS_RE.match(line.raw) for line in lines)
    has_fingerprint = any(
        _BUILD_FINGERPRINT_RE.match(line.message) for line in lines
    )
    is_tombstone = has_stars or (
        has_fingerprint and _text_has_tombstone_body(lines)
    )

    native_index: Optional[int] = None
    for index, line in enumerate(lines):
        if _NATIVE_FATAL_RE.search(line.message):
            native_index = index
            break

    notes: List[str] = []
    abort_message = _find_abort_message(lines)
    anr_reason: Optional[str] = None
    crash_evidence: Optional[str] = None

    # First-match priority: Java fatal, ANR, tombstone, native logcat crash.
    if fatal_index is not None:
        crash, crash_evidence, stack_notes = _fatal_crash(
            lines, fatal_index, process
        )
        notes.extend(stack_notes)
    elif anr_index is not None:
        crash, crash_evidence, anr_reason, stack_notes = _anr_crash(
            lines, anr_index, process
        )
        notes.extend(stack_notes)
    elif is_tombstone:
        tombstone_marker = None
        for index, line in enumerate(lines):
            if _TOMBSTONE_SIGNAL_RE.search(line.message):
                tombstone_marker = index
                break
        crash, crash_evidence, stack_notes = _native_crash(
            lines, process, "tombstone", tombstone_marker
        )
        notes.extend(stack_notes)
    elif native_index is not None:
        crash, crash_evidence, stack_notes = _native_crash(
            lines, process, "native_crash", native_index
        )
        notes.extend(stack_notes)
    else:
        crash = CrashInfo(kind="none")
        notes.append(
            "No fatal exception, ANR, native crash, or tombstone signature was found."
        )

    source_kind = _detect_source_kind(lines, crash.kind, is_tombstone)
    if source_kind == "mixed":
        notes.append(
            "Input contained both logcat and tombstone-style sections; crash "
            "markers were evaluated in priority order."
        )
    if crash.package is None and crash.kind != "none":
        notes.append("The package name could not be determined from the input.")

    source = SourceInfo(
        kind=source_kind, line_count=line_count, package=crash.package
    )
    return SourceAnalysis(
        source=source,
        crash=crash,
        abort_message=abort_message,
        anr_reason=anr_reason,
        crash_evidence=crash_evidence,
        package=crash.package,
        notes=notes,
    )


def _coerce_version(value: Any, label: str) -> str:
    if isinstance(value, (str, int, float)) and not isinstance(value, bool):
        text = str(value).strip()
        if text:
            return text
    raise InputError("{} must be a non-empty string or number".format(label))


def _coerce_string(value: Any, label: str) -> str:
    if isinstance(value, str) and value.strip():
        return value.strip()
    raise InputError("{} must be a non-empty string".format(label))


def _coerce_api_level(value: Any, label: str) -> int:
    if isinstance(value, bool):
        raise InputError("{} must be an integer".format(label))
    if isinstance(value, int):
        api_level = value
    elif isinstance(value, str) and value.strip().isdigit():
        api_level = int(value.strip())
    else:
        raise InputError("{} must be an integer".format(label))
    if api_level < 0:
        raise InputError("{} must not be negative".format(label))
    return api_level


def load_metadata(path: Union[str, Path]) -> Tuple[Optional[Device], List[str]]:
    """Load and validate ``--meta`` JSON, returning device data and notes."""

    raw = read_text_file(path)
    try:
        payload = json.loads(raw)
    except json.JSONDecodeError as exc:
        raise InputError(
            "invalid meta JSON in {}: {} (line {}, column {})".format(
                path, exc.msg, exc.lineno, exc.colno
            )
        ) from exc
    if not isinstance(payload, dict):
        raise InputError("meta JSON must be an object")

    notes: List[str] = []
    raw_notes = payload.get("notes")
    if raw_notes is not None:
        if isinstance(raw_notes, str):
            if raw_notes.strip():
                notes.append(raw_notes.strip())
        elif isinstance(raw_notes, list) and all(
            isinstance(item, str) for item in raw_notes
        ):
            notes.extend(item.strip() for item in raw_notes if item.strip())
        else:
            raise InputError("meta.notes must be a string or a list of strings")

    device_values: Dict[str, Any] = {}
    raw_device = payload.get("device")
    if raw_device is not None:
        if not isinstance(raw_device, dict):
            raise InputError("meta.device must be an object")
        for key in ("model", "abi", "system_image", "translation_layer", "renderer"):
            if raw_device.get(key) is not None:
                device_values[key] = _coerce_string(
                    raw_device[key], "meta.device.{}".format(key)
                )
        if raw_device.get("api_level") is not None:
            device_values["api_level"] = _coerce_api_level(
                raw_device["api_level"], "meta.device.api_level"
            )

    for key in ("app_version", "qemu_version", "angle_version"):
        if payload.get(key) is not None:
            device_values[key] = _coerce_version(
                payload[key], "meta.{}".format(key)
            )

    if not device_values:
        return None, notes
    return Device(**device_values), notes