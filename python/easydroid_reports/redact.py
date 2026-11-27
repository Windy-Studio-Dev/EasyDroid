# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors

"""Best-effort, deterministic redaction of the generated report.

Only values are rewritten; JSON keys and the report structure are untouched.
Path usernames are replaced in place (for example
``C:\\Users\\demo\\Desktop`` becomes ``C:\\Users\\<redacted-user>\\Desktop``)
so stack frames and file locations remain readable.
"""

import re
from collections import Counter
from typing import Any, Callable, List, Match, Pattern, Tuple

# Stable order used when the JSON report lists the kinds that were redacted.
REDACTION_KINDS = (
    "email",
    "windows_path",
    "home_path",
    "android_serial",
    "ipv4",
    "jwt",
    "phone",
)

_EMAIL_RE = re.compile(
    r"(?<![\w.+-])"
    r"[A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]+"
    r"@[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?"
    r"(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)+"
)

_WINDOWS_USERS_RE = re.compile(
    r"(?i)\b(?P<prefix>[A-Za-z]:[\\/]+Users[\\/]+)"
    r"(?P<user>[^\\/\s\"'<>]+)"
)

_HOME_RE = re.compile(
    r"(?<![\w.:-])(?P<prefix>/(?:home|Users)/)"
    r"(?P<user>[^/\s\"'<>]+)"
)

_SERIAL_RE = re.compile(
    r"(?i)(?P<label>\b(?:ro\.serialno|serial(?:\s*(?:no|number))?)\b"
    r"\s*[:=]\s*[\"']?)(?P<serial>[A-Z0-9]{10,20})(?![A-Za-z0-9])"
)

_IPV4_RE = re.compile(r"(?<![\w.])(?:\d{1,3}\.){3}\d{1,3}(?!\d|\.\d)")

_JWT_RE = re.compile(
    r"\beyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\b"
)

# Phone numbers are redacted only when they are plausibly formatted or
# explicitly labelled as a phone/tel/msisdn value.
_PHONE_LABEL_RE = re.compile(
    r"(?i)(?P<label>\b(?:phone|telephone|tel|mobile|msisdn)\b"
    r"\s*[:=]\s*)"
    r"(?P<number>\+?[0-9][0-9()\[\]\s.\-]{6,24}[0-9])"
)

_PHONE_INTL_RE = re.compile(
    r"(?<![\w.])\+\d{1,3}"
    r"(?:[\s.-]*\(\d{1,4}\))?"
    r"(?:[\s.-]*\d{2,4}){2,4}"
    r"(?![\w.])"
)

_PHONE_NATIONAL_RE = re.compile(
    r"(?<![\w.])(?:\(\d{3}\)\s*|\d{3}[-. ])"
    r"\d{3}[-. ]\d{4}(?![\w.])"
)


def _replace_email(text: str) -> Tuple[str, int]:
    return _sub_count(text, _EMAIL_RE, "[redacted-email]")


def _replace_windows_path(text: str) -> Tuple[str, int]:
    def replacement(match: Match[str]) -> str:
        return match.group("prefix") + "<redacted-user>"

    return _sub_count(text, _WINDOWS_USERS_RE, replacement)


def _replace_home_path(text: str) -> Tuple[str, int]:
    def replacement(match: Match[str]) -> str:
        return match.group("prefix") + "<redacted-user>"

    return _sub_count(text, _HOME_RE, replacement)


def _replace_serial(text: str) -> Tuple[str, int]:
    def replacement(match: Match[str]) -> str:
        return match.group("label") + "[redacted-serial]"

    return _sub_count(text, _SERIAL_RE, replacement)


def _is_ipv4(match: Match[str]) -> bool:
    return all(0 <= int(part) <= 255 for part in match.group(0).split("."))


def _replace_ipv4(text: str) -> Tuple[str, int]:
    return _sub_count(text, _IPV4_RE, "[redacted-ip]", validator=_is_ipv4)


def _replace_jwt(text: str) -> Tuple[str, int]:
    return _sub_count(text, _JWT_RE, "[redacted-jwt]")


def _valid_phone(match: Match[str]) -> bool:
    digits = sum(character.isdigit() for character in match.group(0))
    return 7 <= digits <= 15


def _replace_phone(text: str) -> Tuple[str, int]:
    def label_replacement(match: Match[str]) -> str:
        return match.group("label") + "[redacted-phone]"

    text, count = _sub_count(
        text, _PHONE_LABEL_RE, label_replacement, validator=_valid_phone
    )
    for pattern in (_PHONE_INTL_RE, _PHONE_NATIONAL_RE):
        text, extra = _sub_count(
            text, pattern, "[redacted-phone]", validator=_valid_phone
        )
        count += extra
    return text, count


def _sub_count(
    text: str,
    pattern: Pattern[str],
    replacement: Any,
    validator: Callable[[Match[str]], bool] = None,
) -> Tuple[str, int]:
    """Substitute matches and return the number of values actually replaced."""

    replaced = 0

    def replace(match: Match[str]) -> str:
        nonlocal replaced
        if validator is not None and not validator(match):
            return match.group(0)
        replaced += 1
        if callable(replacement):
            return replacement(match)
        return replacement

    return pattern.sub(replace, text), replaced


_RULES = (
    ("email", _replace_email),
    ("windows_path", _replace_windows_path),
    ("home_path", _replace_home_path),
    ("android_serial", _replace_serial),
    ("ipv4", _replace_ipv4),
    ("jwt", _replace_jwt),
    ("phone", _replace_phone),
)


def redact_text(text: str) -> Tuple[str, Counter]:
    """Redact one string, returning it with per-kind replacement counts."""

    counts: Counter = Counter()
    result = text
    for kind, redactor in _RULES:
        result, replaced = redactor(result)
        if replaced:
            counts[kind] += replaced
    return result, counts


def redact_object(value: Any) -> Tuple[Any, Counter]:
    """Recursively redact string values in a JSON-like object."""

    counts: Counter = Counter()

    def walk(item: Any) -> Any:
        if isinstance(item, str):
            redacted, found = redact_text(item)
            counts.update(found)
            return redacted
        if isinstance(item, list):
            return [walk(element) for element in item]
        if isinstance(item, dict):
            return {key: walk(element) for key, element in item.items()}
        return item

    return walk(value), counts


def ordered_kinds(counts: Counter) -> List[str]:
    """Return redacted kinds in stable order."""

    return [kind for kind in REDACTION_KINDS if counts.get(kind, 0) > 0]