#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (c) 2026 EasyDroid contributors
"""Validation for the EasyDroid AOSP 12 build inputs.

Runs on every push and pull request in the `validate` Cirrus task, and locally
with `python3 scripts/ci_validate.py`. It needs no AOSP checkout and no network,
so it is fast enough to be the first thing that fails.

It checks the things that are cheap to check and expensive to discover during a
multi-hour build: makefile continuation errors, an Android.bp that cannot parse,
a launcher allowlist that names the wrong package, a patch description that no
longer matches the source, and generated files that went missing.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
DEVICE = REPO / "system" / "aosp12" / "device" / "easydroid_x86_64"
PATCHES = REPO / "system" / "aosp12" / "patches"

problems: list[str] = []
notes: list[str] = []


def fail(message: str) -> None:
    problems.append(message)


def note(message: str) -> None:
    notes.append(message)


# ---------------------------------------------------------------------------
# Python and shell syntax
# ---------------------------------------------------------------------------


def check_python() -> None:
    for path in sorted((REPO / "scripts").glob("*.py")):
        result = subprocess.run(
            [sys.executable, "-m", "py_compile", str(path)],
            capture_output=True, text=True,
        )
        if result.returncode != 0:
            fail(f"{path.name}: {result.stderr.strip()}")


def _find_bash() -> str | None:
    """Pick a bash that can actually read the repository.

    On Windows, `bash` on PATH is C:\\Windows\\System32\\bash.exe, which is the
    WSL launcher: it runs *inside* the distro, where D: is not mounted, so it
    reports "No such file or directory" for a path that plainly exists. Git for
    Windows ships a bash that shares the Windows filesystem, which is what this
    check needs.
    """
    candidates: list[str] = []
    if os.name == "nt":
        for base in (os.environ.get("ProgramFiles", r"C:\Program Files"),
                     os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")):
            candidates.append(os.path.join(base, "Git", "bin", "bash.exe"))
            candidates.append(os.path.join(base, "Git", "usr", "bin", "bash.exe"))
        for extra in (r"D:\msys64\usr\bin\bash.exe", r"C:\msys64\usr\bin\bash.exe"):
            candidates.append(extra)
    candidates.append("bash")
    for candidate in candidates:
        if candidate != "bash" and not os.path.exists(candidate):
            continue
        try:
            probe = subprocess.run([candidate, "-c", "echo ok"],
                                   capture_output=True, text=True, timeout=20)
        except (FileNotFoundError, OSError, subprocess.TimeoutExpired):
            continue
        if probe.returncode == 0 and "ok" in probe.stdout:
            return candidate
    return None


def check_shell() -> None:
    """bash -n on every script."""
    scripts = sorted((REPO / "scripts").glob("*.sh"))
    if not scripts:
        fail("no shell scripts found")
        return

    bash = _find_bash()
    if bash is None:
        note("no usable bash found, skipping shell syntax check")
        return
    note(f"shell syntax check with {bash}")

    for path in scripts:
        target = str(path)
        # The chosen bash is a Windows-native one (Git for Windows or MSYS2), so
        # give it the /d/... form it understands instead of a backslash path.
        if os.name == "nt" and bash != "bash":
            drive = path.drive.rstrip(":") or ""
            rest = str(path)[len(path.drive):].lstrip("\\/").replace("\\", "/")
            target = f"/{drive.lower()}/{rest}"
        try:
            result = subprocess.run([bash, "-n", target],
                                    capture_output=True, text=True, timeout=60)
        except subprocess.TimeoutExpired:
            fail(f"{path.name}: bash -n timed out")
            continue
        stderr = result.stderr.strip()
        # The WSL systemd-session advisory is not a script problem.
        stderr = "\n".join(line for line in stderr.splitlines()
                           if "systemd user session" not in line).strip()
        if result.returncode != 0 and stderr:
            fail(f"{path.name}: {stderr}")


def check_powershell() -> None:
    """Parse every .ps1, and require a BOM on any that is not pure ASCII.

    PowerShell 5.1 reads a .ps1 using the ANSI code page unless the file starts
    with a UTF-8 BOM. A UTF-8 file containing Chinese comments is therefore
    decoded as mojibake, and a byte that happens to look like a quote or a brace
    breaks the parse with a misleading "Missing closing '}'" error. That is
    exactly what happened to build-progress.ps1, so it is worth a gate.
    """
    scripts = sorted((REPO / "scripts").glob("*.ps1"))
    if not scripts:
        return

    pwsh = shutil.which("powershell") or shutil.which("pwsh")
    for path in scripts:
        raw = path.read_bytes()
        has_bom = raw.startswith(b"\xef\xbb\xbf")
        try:
            raw.decode("ascii")
            ascii_only = True
        except UnicodeDecodeError:
            ascii_only = False

        if not ascii_only and not has_bom:
            fail(f"{path.name}: non-ASCII content without a UTF-8 BOM "
                 f"(PowerShell 5.1 will mis-decode it)")

        if pwsh is None:
            continue
        # -Command with the parser API: no execution, so a script with side
        # effects is still safe to check.
        quoted = str(path).replace("'", "''")
        probe = (
            "$e=$null;$t=$null;"
            f"[System.Management.Automation.Language.Parser]::ParseFile('{quoted}',"
            "[ref]$t,[ref]$e)|Out-Null;"
            "if($e.Count){$e|%{$_.Message};exit 1}"
        )
        try:
            result = subprocess.run([pwsh, "-NoProfile", "-Command", probe],
                                    capture_output=True, text=True, timeout=60)
        except subprocess.TimeoutExpired:
            fail(f"{path.name}: PowerShell parse timed out")
            continue
        if result.returncode != 0:
            fail(f"{path.name}: {result.stdout.strip() or result.stderr.strip()}")


def check_cmd() -> None:
    """Require .cmd files to be ASCII-only.

    cmd.exe reads a .cmd in the OEM code page, so a UTF-8 comment with non-ASCII
    text is split into fragments it then tries to execute as commands -- the
    failure looks like "'running scripts is disabled' is not recognized".
    """
    for path in sorted((REPO / "scripts").glob("*.cmd")):
        raw = path.read_bytes()
        try:
            raw.decode("ascii")
        except UnicodeDecodeError:
            fail(f"{path.name}: .cmd files must be ASCII-only "
                 f"(cmd.exe mis-parses UTF-8 comments)")


# ---------------------------------------------------------------------------
# Makefiles
# ---------------------------------------------------------------------------


def check_makefiles() -> None:
    files = sorted(DEVICE.rglob("*.mk")) + sorted((REPO / "system" / "aosp12").glob("*.mk"))
    if not files:
        fail("no makefiles found in the device tree")
        return

    for path in files:
        lines = path.read_text(encoding="utf-8").splitlines()
        in_list = False
        for index, raw in enumerate(lines, 1):
            line = raw.split("#", 1)[0].rstrip() if not raw.lstrip().startswith("#") else ""
            if not line:
                continue
            if re.search(r"(:=|\+=|\?=|=)\s*\\$", line):
                in_list = True
                continue
            if in_list:
                if line.endswith("\\"):
                    continue
                # A list entry that closes without a trailing backslash is fine
                # only as the final element; the next non-blank, non-continuation
                # line decides. Treat a following assignment as the terminator.
                in_list = False
                continue
        # A generated copy list with an interior line missing its backslash turns
        # everything after it into make syntax errors, so lint those explicitly.
        if path.name.startswith("copy_files_"):
            entries = [l for l in lines if l.strip().startswith("$(LOCAL_PATH)")]
            for index, line in enumerate(lines):
                if not line.strip().startswith("$(LOCAL_PATH)"):
                    continue
                is_last_entry = index == len(lines) - 1 or not any(
                    l.strip().startswith("$(LOCAL_PATH)") for l in lines[index + 1:]
                )
                if not is_last_entry and not line.rstrip().endswith("\\"):
                    fail(f"{path.name}:{index + 1}: continuation backslash missing")


# ---------------------------------------------------------------------------
# Android.bp (minimal parser: enough to catch the mistakes that break soong)
# ---------------------------------------------------------------------------


def check_blueprints() -> None:
    for path in sorted(DEVICE.rglob("Android.bp")):
        text = path.read_text(encoding="utf-8")
        if text.count("{") != text.count("}"):
            fail(f"{path.relative_to(REPO)}: unbalanced braces")
            continue
        modules = re.findall(r'(\w+)\s*\{\s*\n\s*name:\s*"([^"]+)"', text)
        if not modules:
            fail(f"{path.relative_to(REPO)}: no module with a name")
            continue
        for kind, name in modules:
            note(f"{path.name}: {kind} {name}")

        # android_app_import is the module type used for the launcher; presigned
        # and certificate are mutually exclusive (soong rejects both).
        if "android_app_import" in text:
            for block in re.split(r"android_app_import\s*\{", text)[1:]:
                body = block.split("\n}")[0]
                if "presigned: true" in body and re.search(r"^\s*certificate:", body, re.M):
                    fail(f"{path.relative_to(REPO)}: presigned and certificate are exclusive")

        # prebuilt_etc must not set both sub_dir and relative_install_path.
        for block in re.split(r"prebuilt_etc\s*\{", text)[1:]:
            body = block.split("\n}")[0]
            if "sub_dir:" in body and "relative_install_path:" in body:
                fail(f"{path.relative_to(REPO)}: sub_dir and relative_install_path are exclusive")

        # The declared partition in config.fs has to match the module's own.
        if '"Lawnchair"' in text:
            fs = (DEVICE / "config.fs").read_text(encoding="utf-8") if (DEVICE / "config.fs").is_file() else ""
            on_system_ext = "system_ext_specific: true" in text
            declared_ext = "[system_ext/priv-app/Lawnchair" in fs
            declared_system = "[system/priv-app/Lawnchair" in fs
            if on_system_ext and declared_system:
                fail("Lawnchair is system_ext_specific but config.fs declares /system/priv-app")
            if not on_system_ext and declared_ext:
                fail("Lawnchair is on /system but config.fs declares /system_ext/priv-app")


# ---------------------------------------------------------------------------
# Device tree wiring
# ---------------------------------------------------------------------------


def check_device_tree() -> None:
    required = [
        "AndroidProducts.mk",
        "BoardConfig.mk",
        "easydroid_x86_64.mk",
        "config.fs",
        "nativebridge/nativebridge.mk",
        "lawnchair/Android.bp",
        "lawnchair/privapp-permissions-lawnchair.xml",
    ]
    for relative in required:
        if not (DEVICE / relative).is_file():
            fail(f"missing device tree file: {relative}")

    products = (DEVICE / "AndroidProducts.mk").read_text(encoding="utf-8")
    if "easydroid_x86_64.mk" not in products:
        fail("AndroidProducts.mk does not point at easydroid_x86_64.mk")

    probe = (DEVICE / "easydroid_x86_64.mk").read_text(encoding="utf-8")
    if "PRODUCT_NAME := easydroid_x86_64" not in probe:
        fail("PRODUCT_NAME is not easydroid_x86_64")
    for removed in ("Launcher3", "Launcher3QuickStep"):
        if not re.search(rf"PRODUCT_PACKAGES := \$\(filter-out.*{removed}", probe, re.S):
            fail(f"Launcher {removed} is not filtered out of PRODUCT_PACKAGES")
    if "Lawnchair" not in probe:
        fail("Lawnchair is not added to PRODUCT_PACKAGES")
    if "bootanimation.zip" not in probe:
        fail("the boot animation is not copied into the product image")

    board = (DEVICE / "BoardConfig.mk").read_text(encoding="utf-8")
    if "emulator64_x86_64_arm64" not in board:
        fail("BoardConfig.mk does not inherit the goldfish ARM-on-x86 board")
    if "TARGET_NATIVE_BRIDGE_ABI" not in board:
        fail("BoardConfig.mk does not declare a native bridge ABI")
    # The sepolicy dir must be added from BoardConfig: product makefiles are read
    # before BoardConfig.mk, so an append there would be overwritten. Only an
    # actual assignment is a problem; mentioning the variable in a comment is not.
    bridge_mk = (DEVICE / "nativebridge" / "nativebridge.mk").read_text(encoding="utf-8")
    if re.search(r"^\s*BOARD_SEPOLICY_DIRS\s*[:+]?=", bridge_mk, re.M):
        fail("nativebridge.mk appends BOARD_SEPOLICY_DIRS; it must be in BoardConfig.mk")
    if not re.search(r"^\s*BOARD_SEPOLICY_DIRS\s*\+?=", board, re.M):
        fail("BoardConfig.mk does not add the native bridge sepolicy directory")


def check_allowlist() -> None:
    path = DEVICE / "lawnchair" / "privapp-permissions-lawnchair.xml"
    if not path.is_file():
        return
    try:
        root = ET.parse(path).getroot()
    except ET.ParseError as exc:
        fail(f"allowlist does not parse: {exc}")
        return
    if root.tag != "permissions":
        fail(f"allowlist root is {root.tag}, expected permissions")
    blocks = list(root)
    if not blocks:
        fail("allowlist has no privapp-permissions block")
    for block in blocks:
        if block.get("package") != "app.lawnchair":
            fail(f"allowlist targets {block.get('package')}, expected app.lawnchair")
        for perm in block:
            if not (perm.get("name") or "").startswith("android.permission."):
                fail(f"allowlist entry is not a platform permission: {perm.get('name')}")


def check_patches() -> None:
    path = PATCHES / "easydroid-launcher.json"
    if not path.is_file():
        fail("missing patches/easydroid-launcher.json")
        return
    spec = json.loads(path.read_text(encoding="utf-8"))
    edits = spec.get("edits") or []
    if not edits:
        fail("patch description has no edits")
    for edit in edits:
        missing = {"path", "find", "replace"} - set(edit)
        if missing:
            fail(f"edit is missing {sorted(missing)}: {edit.get('path')}")
            continue
        if edit["find"] == edit["replace"]:
            fail(f"edit find == replace: {edit['path']}")
        # The recents component edit is the one a build cannot survive without.
        if edit["path"].endswith("values/config.xml") and "config_recentsComponentName" in edit["find"]:
            if "app.lawnchair" not in edit["replace"]:
                fail("the recents component edit does not point at Lawnchair")


def check_trim_manifest() -> None:
    """The trim manifest must parse, and must not remove a required project.

    The offline half of check_trim_manifest.py: without the upstream manifest we
    cannot prove every name exists, but we can catch the mistakes that matter
    most - a malformed XML file, and a required project in the removal list.
    """
    path = REPO / "system" / "aosp12" / "local_manifests" / "easydroid-trim.xml"
    if not path.is_file():
        fail("missing local_manifests/easydroid-trim.xml")
        return
    try:
        root = ET.parse(path).getroot()
    except ET.ParseError as exc:
        fail(f"trim manifest does not parse: {exc}")
        return
    if root.tag != "manifest":
        fail(f"trim manifest root is {root.tag}, expected manifest")

    required = {
        "device/generic/goldfish",
        "device/generic/goldfish-opengl",
        "device/generic/common",
        "device/sample",
        "kernel/configs",
        "kernel/prebuilts/5.10/x86-64",
        "kernel/prebuilts/common-modules/virtual-device/5.10/x86-64",
    }
    removed = {p.get("name") for p in root.iter("remove-project") if p.get("name")}
    clobbered = sorted(required & removed)
    for name in clobbered:
        fail(f"trim manifest removes a project the build needs: {name}")
    if not removed:
        fail("trim manifest removes nothing")

    # A name written with an underscore where the repo uses a hyphen is silently
    # ignored by repo; flag the shapes that have bitten us.
    for name in sorted(removed):
        if name.startswith("device/ti/") and "_" in name:
            fail(f"trim manifest uses an underscore; repo names use hyphens: {name}")

    note(f"trim manifest: {len(removed)} projects removed, none required")


def check_generated() -> None:
    """Generated, uncommitted inputs: validate whatever is present.

    The branding assets and the launcher APK are produced by
    `scripts/easydroid_aosp.py prepare` and are deliberately not committed (one
    is a 12 MB APK, the others are derived PNGs). Their absence is expected on a
    fresh clone, so it is a note; their *presence with the wrong shape* is a
    failure, because that is the case that breaks a build late.
    """
    import zipfile

    branding = DEVICE / "branding"
    boot = branding / "bootanimation.zip"
    wallpaper = branding / "default_wallpaper.png"

    if not boot.is_file():
        note("branding/bootanimation.zip not present (prepare generates it)")
    elif boot.stat().st_size < 1024:
        fail(f"bootanimation.zip looks empty ({boot.stat().st_size} bytes)")
    else:
        with zipfile.ZipFile(boot) as archive:
            names = archive.namelist()
            if "desc.txt" not in names:
                fail("bootanimation.zip has no desc.txt")
            else:
                lines = archive.read("desc.txt").decode("ascii", "replace").splitlines()
                header = lines[0].split() if lines else []
                if len(header) != 3:
                    fail(f"desc.txt header is not 'w h fps': {lines[0] if lines else ''!r}")
                parts = [l for l in lines[1:] if l.strip()]
                if not parts:
                    fail("desc.txt declares no part")
                for line in parts:
                    folder = line.split()[-1]
                    if not any(n.startswith(folder + "/") for n in names):
                        fail(f"desc.txt references {folder}/ but the zip has no such folder")
            # bootanimation loads only *stored* entries and logs
            # "bootanimation.zip is compressed; must be only stored" otherwise,
            # then shows the fallback Android logo.
            compressed = [i.filename for i in archive.infolist()
                          if i.filename.startswith("part") and i.compress_type != zipfile.ZIP_STORED]
            if compressed:
                fail(f"boot animation frames must be stored, not deflated: {compressed[:3]}")

    if not wallpaper.is_file():
        note("branding/default_wallpaper.png not present (prepare generates it)")
    elif wallpaper.stat().st_size < 1024:
        fail(f"default_wallpaper.png looks empty ({wallpaper.stat().st_size} bytes)")

    apk = DEVICE / "lawnchair" / "Lawnchair.apk"
    if apk.is_file():
        note(f"Lawnchair.apk present ({apk.stat().st_size} bytes)")
    else:
        note("Lawnchair.apk not present (prepare downloads it)")

    # The APK has to sit beside lawnchair/Android.bp; soong rejects a module
    # reading outside its own directory. Catch a stray copy in prebuilts/ that
    # would make the module point at nothing.
    stray = DEVICE / "prebuilts" / "Lawnchair.apk"
    if stray.is_file() and not apk.is_file():
        fail("Lawnchair.apk is in prebuilts/ but soong needs it in lawnchair/")


def check_translation_wiring() -> None:
    for bridge, lib in (("libndk", "libndk_translation.so"), ("houdini", "libhoudini.so")):
        copy_list = DEVICE / "nativebridge" / f"copy_files_{bridge}.mk"
        if not copy_list.is_file():
            note(f"{copy_list.name} not generated yet (prepare creates it)")
            continue
        text = copy_list.read_text(encoding="utf-8")
        copy_list_text = text
        if f":system/lib64/{lib}" not in text:
            fail(f"{copy_list.name} does not install {lib} to /system/lib64")
        if "system/bin/arm64/linker64" not in text:
            fail(f"{copy_list.name} does not install the 64-bit ARM linker")
        # A /vendor placement would not be found: the native bridge is loaded from
        # the per-ISA /system subdirectories.
        if re.search(r"^\s+\S+:vendor/", text, re.M):
            fail(f"{copy_list.name} installs files under /vendor")

        policy = DEVICE / "nativebridge" / bridge / "sepolicy" / "file_contexts"
        if not policy.is_file():
            note(f"{bridge} sepolicy not generated yet (prepare creates it)")
            continue
        contexts = policy.read_text(encoding="utf-8")
        if "same_process_hal_file" not in contexts:
            fail(f"{bridge} file_contexts does not label the translator")
        if "/vendor/" in contexts:
            fail(f"{bridge} file_contexts still references /vendor paths")

        # The layer's own init .rc copies the binfmt registers. If it still says
        # /vendor/etc the copy finds nothing, no ARM executable runs, and the
        # only symptom is that ARM apps mysteriously fail.
        prebuilts = DEVICE / "prebuilts" / bridge
        if prebuilts.is_dir():
            for rc in prebuilts.rglob("etc/init/*.rc"):
                text = rc.read_text(encoding="utf-8", errors="replace")
                if "/vendor/" in text:
                    fail(f"{bridge}: {rc.name} still copies from /vendor")
                if "ro.enable.native.bridge.exec" not in text:
                    fail(f"{bridge}: {rc.name} does not gate on ro.enable.native.bridge.exec")
            for register in prebuilts.rglob("etc/binfmt_misc/*"):
                text = register.read_text(encoding="utf-8", errors="replace")
                if "/vendor/" in text:
                    fail(f"{bridge}: binfmt register {register.name} points at /vendor")
                # The runner a binfmt register names has to be a file we install.
                for target in re.findall(r"::(/system/bin/[^:]+):", text):
                    name = target.rsplit("/", 1)[-1]
                    if name not in copy_list_text:
                        fail(f"{bridge}: binfmt register {register.name} names "
                             f"{name}, which the copy list does not install")


# ---------------------------------------------------------------------------


def main() -> int:
    check_python()
    check_shell()
    check_powershell()
    check_cmd()
    check_makefiles()
    check_blueprints()
    check_device_tree()
    check_allowlist()
    check_patches()
    check_trim_manifest()
    check_generated()
    check_translation_wiring()

    for message in notes:
        print(f"  . {message}")
    if problems:
        print()
        for message in problems:
            print(f"  ! {message}", file=sys.stderr)
        print(f"\n{len(problems)} problem(s)", file=sys.stderr)
        return 1
    print(f"\nall checks passed ({len(notes)} note(s))")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
