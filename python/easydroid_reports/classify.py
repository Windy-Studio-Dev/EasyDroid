# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors

"""Rule-based crash classification.

Rules are evaluated in :data:`RULE_PRIORITY` order and the first matching
rule wins.  A classification always lists the concrete lines that matched;
the confidence value is deliberately below 1.0 because log signatures are
evidence, not proof of a root cause.
"""

import re
from dataclasses import dataclass
from typing import Any, Callable, List, Optional, Pattern, Sequence, Tuple

from .models import Classification, CrashInfo, Device, Signal

CATEGORIES = (
    "angle_renderer",
    "translation_layer",
    "abi_mismatch",
    "system_image",
    "qemu_whpx",
    "storage",
    "permission",
    "network",
    "memory",
    "graphics_other",
    "unknown",
)

SEVERITIES = ("blocker", "high", "medium", "low", "info")

_ANGLE_SUGGESTIONS = (
    "Confirm the emulator is using the ANGLE backend and retry after updating the host GPU driver.",
    "Capture the full logcat around the first EGL/GLES error; renderer failures often have an earlier trigger.",
    "If the failure started after a renderer or graphics-driver change, retry with the previous renderer setting.",
)

_TRANSLATION_SUGGESTIONS = (
    "Verify that an ARM translation layer (for example libhoudini or libndk) is installed and matches the system image.",
    "Search the EasyDroid issue tracker and plugin catalog for a known translation plugin or app-specific patch instead of assuming the bundled bridge is compatible.",
    "Retest with an x86/x86_64 build of the app when one is available to separate translation problems from app bugs.",
)

_ABI_SUGGESTIONS = (
    "Install an APK that contains the emulator ABI, or enable a compatible ARM translation plugin and retry.",
    "Search for a known app-specific patch/plugin before changing the system image; do not assume every translated app is supported.",
    "Inspect the APK's native libraries with `adb shell pm dump` or a package inspector to confirm the available ABIs.",
)

_IMAGE_SUGGESTIONS = (
    "Verify that the selected LineageOS system image and Android API level match this emulator configuration.",
    "Reinstall or recreate the system image, then retry with a clean userdata partition.",
    "Check whether the image was modified or partially downloaded before reporting the crash.",
)

_WHPX_SUGGESTIONS = (
    "Enable Windows Hypervisor Platform in Windows optional features and reboot before retrying.",
    "Verify that CPU virtualization is enabled in firmware and that conflicting hypervisor features are disabled.",
    "Run a minimal emulator start with verbose QEMU output to confirm WHPX initialization succeeds.",
)

_STORAGE_SUGGESTIONS = (
    "Free space on the Windows drive that hosts the emulator and its userdata image, then retry.",
    "Clear stale emulator snapshots and application caches if the failure occurred while writing data.",
    "Check disk quotas and antivirus/backup software that may temporarily lock or fill the image file.",
)

_PERMISSION_SUGGESTIONS = (
    "Check the app manifest and runtime permission grants, including storage and media permissions.",
    "Reset the app's permissions or reinstall it, then retry and capture the first denial in logcat.",
    "Confirm that the system image's permission policy has not been modified by a custom build.",
)

_NETWORK_SUGGESTIONS = (
    "Verify that Windows networking, DNS, and any VPN or proxy configuration allow the emulator to reach the host/service.",
    "Retry after clearing the app's network state or using a different DNS resolver.",
    "Distinguish an app endpoint failure from emulator networking by testing a known-good host connection.",
)

_MEMORY_SUGGESTIONS = (
    "Increase the emulator RAM allocation and close other memory-heavy host applications before retrying.",
    "Inspect whether the app has a memory leak by reproducing with a larger heap or a profiler build.",
    "If lowmemorykiller is present, check the system image's available memory rather than only the app heap.",
)

_GRAPHICS_SUGGESTIONS = (
    "Retry with the ANGLE renderer and capture graphics logs from the beginning of the emulator session.",
    "Update the host GPU driver and verify that the selected renderer supports the guest GLES version.",
    "If the failure is reproducible, attach the report to the issue tracker with the full graphics log excerpt.",
)

_SYSTEM_IMAGE_SUGGESTIONS = (
    "Verify the downloaded system image checksum and reinstall a clean image for this device profile.",
    "Match the Android API level, ABI, and LineageOS build to the emulator version.",
    "Capture the emulator's startup log; image mount failures often occur before the app process starts.",
)

_UNKNOWN_SUGGESTIONS = (
    "Attach this report and the full logcat to the EasyDroid issue tracker for triage.",
    "Reproduce once with a clean emulator session and capture logs from emulator startup through the failure.",
    "Include the exact app version, system image, and whether an ARM translation layer is in use.",
)

_ARM_TRANSLATION_RE = re.compile(
    r"(?i)\b(?:houdini|libndk|nativebridge|arm translation)\b"
)
_ARM_SO_RE = re.compile(
    r"(?i)(?:[^\s\"']*(?:arm64-v8a|armeabi-v7a|/arm(?:64)?/)"
    r"[^\s\"']*\.so|lib[^\s\"']*arm[^\s\"']*\.so)"
)
_UNSATISFIED_RE = re.compile(r"UnsatisfiedLinkError", re.IGNORECASE)
_NO_MATCHING_ABI_RE = re.compile(
    r"INSTALL_FAILED_NO_MATCHING_ABIS", re.IGNORECASE
)
_DLOPEN_RE = re.compile(r"dlopen failed", re.IGNORECASE)
_ARM_MARKER_RE = re.compile(
    r"(?i)\b(?:arm[- ]only|arm64-v8a|armeabi-v7a)\b"
)
_X86_64_RE = re.compile(r"(?i)\bx86_64\b")
_IS64BIT_RE = re.compile(r"(?i)\bis64bit\b")
_NATIVE_LOAD_RE = re.compile(
    r"(?i)\b(?:unsatisfiedlinkerror|dlopen|native library|\.so)\b"
)


@dataclass(frozen=True)
class Rule:
    """A matcher in the ordered classification table."""

    category: str
    matcher: Callable[[str, CrashInfo, Optional[Device]], Optional[Classification]]


@dataclass(frozen=True)
class _SignalSpec:
    id: str
    pattern: Pattern[str]
    detail: str


def _clean_evidence(line: str, limit: int = 300) -> str:
    clean = " ".join(line.strip().split())
    if len(clean) > limit:
        return clean[: limit - 3] + "..."
    return clean


def _line_with(haystack: str, pattern: Pattern[str]) -> Optional[str]:
    for line in haystack.splitlines():
        if pattern.search(line):
            evidence = _clean_evidence(line)
            if evidence:
                return evidence
    return None


def _signals_from_specs(
    haystack: str,
    specs: Sequence[_SignalSpec],
    limit: int = 8,
) -> List[Signal]:
    signals: List[Signal] = []
    seen = set()
    for spec in specs:
        evidence = _line_with(haystack, spec.pattern)
        if evidence is None or (spec.id, evidence) in seen:
            continue
        seen.add((spec.id, evidence))
        signals.append(Signal(id=spec.id, evidence=evidence, detail=spec.detail))
        if len(signals) >= limit:
            break
    return signals


def _result(
    category: str,
    severity: str,
    confidence: float,
    summary: str,
    signals: List[Signal],
    suggestions: Sequence[str],
) -> Classification:
    return Classification(
        category=category,
        severity=severity,
        confidence=round(max(0.0, min(1.0, confidence)), 2),
        summary=summary,
        signals=signals,
        suggestions=list(suggestions),
    )


_ANGLE_SPECS = (
    _SignalSpec(
        "angle-angle-token",
        re.compile(r"(?i)\bANGLE\b"),
        "The log names ANGLE, the renderer backend used by EasyDroid.",
    ),
    _SignalSpec(
        "angle-libegl",
        re.compile(r"(?i)\blibEGL\b"),
        "A libEGL component appears in the failure context.",
    ),
    _SignalSpec(
        "angle-egl-bad",
        re.compile(r"(?i)\bEGL_BAD_[A-Z0-9_]+\b"),
        "An EGL_BAD_* error is a renderer or surface-resource failure signature.",
    ),
    _SignalSpec(
        "angle-gles",
        re.compile(r"(?i)\bGLES(?:v?\d(?:\.\d)?)?\b"),
        "A GLES path was active when the crash occurred.",
    ),
    _SignalSpec(
        "angle-gralloc",
        re.compile(r"(?i)\bgralloc\b"),
        "gralloc is part of the graphics buffer allocation path.",
    ),
    _SignalSpec(
        "angle-surfaceflinger",
        re.compile(r"(?i)\bSurfaceFlinger\b"),
        "SurfaceFlinger is involved in compositing or surface creation.",
    ),
    _SignalSpec(
        "angle-egl-call",
        re.compile(r"(?i)\begl(?:Create|Swap|MakeCurrent|Query)[A-Za-z]*\b"),
        "An EGL creation or swap call failed.",
    ),
)


def _match_angle(
    haystack: str, crash: CrashInfo, device: Optional[Device]
) -> Optional[Classification]:
    signals = _signals_from_specs(haystack, _ANGLE_SPECS)
    if not signals:
        return None
    return _result(
        "angle_renderer",
        "high",
        0.7,
        "An ANGLE/EGL rendering signature was detected; the renderer or a "
        "graphics resource is one plausible cause.",
        signals,
        _ANGLE_SUGGESTIONS,
    )


_TRANSLATION_SPECS = (
    _SignalSpec(
        "translation-houdini",
        re.compile(r"(?i)\bhoudini\b"),
        "The log references the libhoudini ARM translation layer.",
    ),
    _SignalSpec(
        "translation-libndk",
        re.compile(r"(?i)\blibndk\b"),
        "The log references Google's libndk ARM translation layer.",
    ),
    _SignalSpec(
        "translation-nativebridge",
        re.compile(r"(?i)\bnativebridge\b"),
        "The native bridge that runs translated ARM code is active.",
    ),
    _SignalSpec(
        "translation-arm-translation",
        re.compile(r"(?i)\barm translation\b"),
        "The input explicitly refers to ARM translation.",
    ),
)


def _match_translation(
    haystack: str, crash: CrashInfo, device: Optional[Device]
) -> Optional[Classification]:
    signals = _signals_from_specs(haystack, _TRANSLATION_SPECS)
    if not signals:
        x86_evidence = _line_with(haystack, _X86_64_RE)
        arm_evidence = _line_with(haystack, _ARM_MARKER_RE)
        if x86_evidence and arm_evidence:
            signals.append(
                Signal(
                    id="translation-x86-arm-package",
                    evidence=arm_evidence,
                    detail="An x86_64 host is handling an ARM-only package or ARM libraries.",
                )
            )
            if arm_evidence != x86_evidence:
                signals.append(
                    Signal(
                        id="translation-x86-host",
                        evidence=x86_evidence,
                        detail="The active emulator ABI is x86_64.",
                    )
                )
        if _IS64BIT_RE.search(haystack) and (
            x86_evidence or arm_evidence or _ARM_TRANSLATION_RE.search(haystack)
        ):
            evidence = _line_with(haystack, _IS64BIT_RE) or x86_evidence or arm_evidence
            if evidence:
                signals.append(
                    Signal(
                        id="translation-is64bit",
                        evidence=evidence,
                        detail="is64bit process metadata often appears alongside native-bridge loading.",
                    )
                )
        # Metadata can add context when the log itself only shows a native load
        # failure.  It never triggers this rule on metadata alone.
        if (
            not signals
            and device is not None
            and device.abi is not None
            and "x86" in device.abi.lower()
            and device.translation_layer
            and (_ARM_MARKER_RE.search(haystack) or _NATIVE_LOAD_RE.search(haystack))
        ):
            signals.append(
                Signal(
                    id="translation-meta-x86",
                    evidence="device.abi={}; device.translation_layer={}".format(
                        device.abi, device.translation_layer
                    ),
                    detail="Device metadata indicates an ARM translation layer on an x86 emulator.",
                )
            )
    if not signals:
        return None
    return _result(
        "translation_layer",
        "high",
        0.72 if len(signals) == 1 else 0.78,
        "ARM translation (native bridge) signatures were detected; the "
        "translation layer or a translated native library is a plausible cause.",
        signals,
        _TRANSLATION_SUGGESTIONS,
    )


_ABI_SPECS = (
    _SignalSpec(
        "abi-no-matching-abis",
        _NO_MATCHING_ABI_RE,
        "Package installation reported that no ABI in the APK matches the emulator.",
    ),
)


def _match_abi(
    haystack: str, crash: CrashInfo, device: Optional[Device]
) -> Optional[Classification]:
    signals = _signals_from_specs(haystack, _ABI_SPECS)
    if _UNSATISFIED_RE.search(haystack) and _ARM_SO_RE.search(haystack):
        evidence = _line_with(haystack, _UNSATISFIED_RE)
        if evidence:
            signals.append(
                Signal(
                    id="abi-unsatisfied-link-arm-so",
                    evidence=evidence,
                    detail="UnsatisfiedLinkError occurred while an ARM .so path was present.",
                )
            )
        arm_evidence = _line_with(haystack, _ARM_SO_RE)
        if arm_evidence:
            signals.append(
                Signal(
                    id="abi-arm-library-path",
                    evidence=arm_evidence,
                    detail="The referenced native library is an ARM-only object.",
                )
            )
    elif _DLOPEN_RE.search(haystack) and _ARM_SO_RE.search(haystack):
        evidence = _line_with(haystack, _ARM_SO_RE)
        if evidence:
            signals.append(
                Signal(
                    id="abi-dlopen-arm-library",
                    evidence=evidence,
                    detail="A native loader failure references an ARM-only library path.",
                )
            )
    if not signals:
        return None
    return _result(
        "abi_mismatch",
        "blocker",
        0.92,
        "The APK's native ABI does not match the emulator, or an ARM-only "
        "library cannot be loaded by the selected ABI.",
        signals,
        _ABI_SUGGESTIONS,
    )


_WHPX_SPECS = (
    _SignalSpec(
        "whpx-token",
        re.compile(r"(?i)\bWHPX\b"),
        "WHPX is the Windows Hypervisor Platform acceleration backend.",
    ),
    _SignalSpec(
        "whpx-hvplatform",
        re.compile(r"(?i)\bHvPlatform\b"),
        "The Hyper-V platform API failed or was unavailable.",
    ),
    _SignalSpec(
        "whpx-windows-hypervisor",
        re.compile(r"(?i)\bWindows Hypervisor Platform\b"),
        "Windows Hypervisor Platform is named in the failure.",
    ),
    _SignalSpec(
        "whpx-hypervisor",
        re.compile(r"(?i)\bhypervisor\b"),
        "The log references hypervisor availability or initialization.",
    ),
)


def _match_whpx(
    haystack: str, crash: CrashInfo, device: Optional[Device]
) -> Optional[Classification]:
    signals = _signals_from_specs(haystack, _WHPX_SPECS)
    if not signals:
        return None
    return _result(
        "qemu_whpx",
        "blocker",
        0.82,
        "A WHPX/hypervisor acceleration signature was detected; host "
        "virtualization configuration is a plausible cause.",
        signals,
        _WHPX_SUGGESTIONS,
    )


_IMAGE_SPECS = (
    _SignalSpec(
        "image-system-image",
        re.compile(r"(?i)\bsystem image\b"),
        "The failure explicitly references the Android system image.",
    ),
    _SignalSpec(
        "image-system-img",
        re.compile(r"(?i)\bsystem\.img\b"),
        "The system image file is referenced directly.",
    ),
    _SignalSpec(
        "image-mount-failure",
        re.compile(
            r"(?i)\b(?:failed to mount|mount failed|failed to open)\b.*"
            r"\b(?:system|vendor|product)\b"
        ),
        "A system/vendor image mount or open operation failed.",
    ),
    _SignalSpec(
        "image-incompatible-lineage",
        re.compile(
            r"(?i)\bLineageOS\b.*\b(?:mismatch|incompatible|unsupported|corrupt|not found)\b"
        ),
        "A LineageOS image mismatch or corruption signature is present.",
    ),
    _SignalSpec(
        "image-fingerprint-mismatch",
        re.compile(
            r"(?i)\bBuild fingerprint\b.*\b(?:mismatch|invalid|unsupported)\b"
        ),
        "The build fingerprint is reported as mismatched or invalid.",
    ),
    _SignalSpec(
        "image-install-deprecated-sdk",
        re.compile(r"(?i)\bINSTALL_FAILED_DEPRECATED_SDK\b"),
        "The package requires a newer SDK than the selected system image.",
    ),
)


def _match_system_image(
    haystack: str, crash: CrashInfo, device: Optional[Device]
) -> Optional[Classification]:
    signals = _signals_from_specs(haystack, _IMAGE_SPECS)
    if not signals:
        return None
    return _result(
        "system_image",
        "medium",
        0.62,
        "The failure references the system image or its mount state; an image "
        "mismatch is one plausible cause.",
        signals,
        _SYSTEM_IMAGE_SUGGESTIONS,
    )


_STORAGE_SPECS = (
    _SignalSpec(
        "storage-enospc",
        re.compile(r"(?i)\bENOSPC\b"),
        "ENOSPC is the POSIX out-of-space error.",
    ),
    _SignalSpec(
        "storage-no-space",
        re.compile(r"(?i)\bNo space left(?: on device)?\b"),
        "The log reports that the storage device is full.",
    ),
    _SignalSpec(
        "storage-install-insufficient",
        re.compile(r"(?i)\bINSTALL_FAILED_INSUFFICIENT_STORAGE\b"),
        "Package installation failed because emulator storage is full.",
    ),
    _SignalSpec(
        "storage-disk-full",
        re.compile(r"(?i)\b(?:disk (?:is )?full|quota exceeded)\b"),
        "A disk-full or quota condition is present.",
    ),
)


def _match_storage(
    haystack: str, crash: CrashInfo, device: Optional[Device]
) -> Optional[Classification]:
    signals = _signals_from_specs(haystack, _STORAGE_SPECS)
    if not signals:
        return None
    return _result(
        "storage",
        "high",
        0.88,
        "A storage-exhaustion signature was detected; the emulator or its "
        "userdata volume may be out of space.",
        signals,
        _STORAGE_SUGGESTIONS,
    )


_PERMISSION_SPECS = (
    _SignalSpec(
        "permission-security-exception",
        re.compile(r"(?i)\bSecurityException\b"),
        "Android denied an operation through a security exception.",
    ),
    _SignalSpec(
        "permission-eacces",
        re.compile(r"(?i)\bEACCES\b"),
        "EACCES is the POSIX permission-denied error.",
    ),
    _SignalSpec(
        "permission-denied",
        re.compile(r"(?i)\bPermission denied\b"),
        "The log explicitly reports a denied permission.",
    ),
    _SignalSpec(
        "permission-install-failed",
        re.compile(r"(?i)\bINSTALL_FAILED_[A-Z_]*PERMISSION[A-Z_]*\b"),
        "Package installation failed on a permission check.",
    ),
)


def _match_permission(
    haystack: str, crash: CrashInfo, device: Optional[Device]
) -> Optional[Classification]:
    signals = _signals_from_specs(haystack, _PERMISSION_SPECS)
    if not signals:
        return None
    return _result(
        "permission",
        "medium",
        0.75,
        "A permission-denied signature was detected; an app or system-image "
        "permission policy is a plausible cause.",
        signals,
        _PERMISSION_SUGGESTIONS,
    )


_NETWORK_SPECS = (
    _SignalSpec(
        "network-unknown-host",
        re.compile(r"(?i)\bUnknownHostException\b"),
        "DNS resolution failed for the requested host.",
    ),
    _SignalSpec(
        "network-unreachable",
        re.compile(r"(?i)\bNetwork is unreachable\b"),
        "The emulator reports that the network is unreachable.",
    ),
    _SignalSpec(
        "network-connect-exception",
        re.compile(r"(?i)\bConnectException\b"),
        "A TCP connection attempt failed.",
    ),
    _SignalSpec(
        "network-socket-timeout",
        re.compile(r"(?i)\bSocketTimeoutException\b"),
        "A socket operation timed out.",
    ),
    _SignalSpec(
        "network-eai-again",
        re.compile(r"(?i)\bEAI_AGAIN\b"),
        "The resolver returned a temporary name-resolution failure.",
    ),
)


def _match_network(
    haystack: str, crash: CrashInfo, device: Optional[Device]
) -> Optional[Classification]:
    signals = _signals_from_specs(haystack, _NETWORK_SPECS)
    if not signals:
        return None
    return _result(
        "network",
        "medium",
        0.7,
        "A hostname or connection failure signature was detected; emulator "
        "or app networking is a plausible cause.",
        signals,
        _NETWORK_SUGGESTIONS,
    )


_MEMORY_SPECS = (
    _SignalSpec(
        "memory-oom",
        re.compile(r"(?i)\bOutOfMemoryError\b"),
        "The app exhausted its Java heap or native memory budget.",
    ),
    _SignalSpec(
        "memory-oom-token",
        re.compile(r"(?i)\bOOM\b"),
        "An OOM signature was found.",
    ),
    _SignalSpec(
        "memory-lowmemorykiller",
        re.compile(r"(?i)\blowmemorykiller\b"),
        "The Android low-memory killer is involved.",
    ),
    _SignalSpec(
        "memory-lmkd",
        re.compile(r"(?i)\blmkd\b"),
        "The low-memory kernel daemon (lmkd) is involved.",
    ),
    _SignalSpec(
        "memory-killed",
        re.compile(r"(?i)\bKilled by low memory\b"),
        "A process was killed because memory was low.",
    ),
)


def _match_memory(
    haystack: str, crash: CrashInfo, device: Optional[Device]
) -> Optional[Classification]:
    signals = _signals_from_specs(haystack, _MEMORY_SPECS)
    if not signals:
        return None
    return _result(
        "memory",
        "high",
        0.82,
        "A memory-exhaustion or low-memory-killer signature was detected; the "
        "app or emulator memory budget is a plausible cause.",
        signals,
        _MEMORY_SUGGESTIONS,
    )


_GRAPHICS_SPECS = (
    _SignalSpec(
        "graphics-opengl",
        re.compile(r"(?i)\bOpenGL\b"),
        "OpenGL is referenced outside the specific ANGLE rules.",
    ),
    _SignalSpec(
        "graphics-vulkan",
        re.compile(r"(?i)\bVulkan\b"),
        "Vulkan is referenced outside the specific ANGLE rules.",
    ),
    _SignalSpec(
        "graphics-hwui",
        re.compile(r"(?i)\bHWUI\b"),
        "Android HWUI rendering is involved.",
    ),
    _SignalSpec(
        "graphics-renderthread",
        re.compile(r"(?i)\bRenderThread\b"),
        "Android RenderThread is involved.",
    ),
    _SignalSpec(
        "graphics-skia",
        re.compile(r"(?i)\bSkia\b"),
        "Skia rendering is involved.",
    ),
    _SignalSpec(
        "graphics-bufferqueue",
        re.compile(r"(?i)\bBufferQueue\b"),
        "A graphics buffer queue is referenced.",
    ),
    _SignalSpec(
        "graphics-egl",
        re.compile(r"(?i)\bEGL\b"),
        "A generic EGL path was active.",
    ),
)


def _match_graphics(
    haystack: str, crash: CrashInfo, device: Optional[Device]
) -> Optional[Classification]:
    signals = _signals_from_specs(haystack, _GRAPHICS_SPECS)
    if not signals:
        return None
    return _result(
        "graphics_other",
        "medium",
        0.45,
        "A graphics subsystem signature was detected that is not specific "
        "enough to attribute to ANGLE with confidence.",
        signals,
        _GRAPHICS_SUGGESTIONS,
    )


RULE_TABLE: Tuple[Rule, ...] = (
    Rule("abi_mismatch", _match_abi),
    Rule("translation_layer", _match_translation),
    Rule("angle_renderer", _match_angle),
    Rule("qemu_whpx", _match_whpx),
    Rule("system_image", _match_system_image),
    Rule("storage", _match_storage),
    Rule("permission", _match_permission),
    Rule("network", _match_network),
    Rule("memory", _match_memory),
    Rule("graphics_other", _match_graphics),
)

RULE_PRIORITY = tuple(rule.category for rule in RULE_TABLE) + ("unknown",)


def _unknown(haystack: str) -> Classification:
    evidence = "no input lines"
    for line in haystack.splitlines():
        cleaned = _clean_evidence(line)
        if cleaned:
            evidence = cleaned
            break
    return _result(
        "unknown",
        "info",
        0.0,
        "No known crash signature matched; the report contains raw context "
        "for manual triage rather than a confident classification.",
        [
            Signal(
                id="classification-no-signature",
                evidence=evidence,
                detail="No rule in the classification table matched this input.",
            )
        ],
        _UNKNOWN_SUGGESTIONS,
    )


def classify(
    text: str, crash: CrashInfo, device: Optional[Device] = None
) -> Classification:
    """Classify crash evidence using the first matching rule.

    ``text`` is the original input; missing pieces from ``crash`` are appended
    so callers that already parsed a crash can still classify it.
    """

    parts = [text or ""]
    for value in (crash.exception, crash.signal):
        if value and value not in parts[0]:
            parts.append(value)
    if crash.stack and not text:
        parts.append("\n".join(crash.stack))
    haystack = "\n".join(parts)
    for rule in RULE_TABLE:
        result = rule.matcher(haystack, crash, device)
        if result is not None:
            return result
    return _unknown(haystack)