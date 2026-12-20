#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (c) 2026 EasyDroid contributors
"""Prepare the EasyDroid AOSP 12 device tree for a build.

The repository holds no proprietary binaries and no large generated assets, so
a build needs a preparation step first. This script produces, inside
`system/aosp12/device/easydroid_x86_64/`:

  prebuilts/<bridge>/...          the translation layer, extracted from an
                                  archive under nb_research/ (or --layer-zip),
                                  verified against a pinned SHA-256
  nativebridge/copy_files.mk      the generated PRODUCT_COPY_FILES list
  branding/bootanimation.zip      boot animation built from pictures/标志.png
  branding/default_wallpaper.png  default wallpaper from pictures/壁纸.png
  lawnchair/Lawnchair.apk         the launcher APK, hash verified.
                                  It must sit beside its Android.bp: soong
                                  rejects a module that reads outside its own
                                  directory ("Path is outside directory").
  sepolicy/*.te                   per-bridge SELinux policy

Nothing here needs network access except the optional Lawnchair download, and
that is hash pinned. Downloading goes through `--proxy` when given (the local
clash instance by default) and falls back to a direct connection.

Subcommands:
  prepare     do all of the above (default)
  assets      only regenerate branding assets from pictures/
  bridge      only extract the translation layer
  lawnchair   only fetch/verify the launcher APK
  verify      check every generated file that a build needs is present
"""

from __future__ import annotations

import argparse
import hashlib
import io
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import textwrap
import urllib.request
import zipfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEVICE_DIR = REPO_ROOT / "system" / "aosp12" / "device" / "easydroid_x86_64"
PICTURES = REPO_ROOT / "pictures"
NB_RESEARCH = REPO_ROOT / "nb_research"

# Pinned inputs. Both archives are the upstream Android-x86 vendor trees:
#   houdini  - vendor_intel_proprietary_houdini @ 81f2a51 (from the WSA image)
#   libndk   - vendor_google_proprietary_ndk_translation_prebuilt @ 9324a89
LAYERS = {
    "houdini": {
        "zip": NB_RESEARCH / "houdini11.zip",
        "top": "vendor_intel_proprietary_houdini-81f2a51ef539a35aead396ab7fce2adf89f46e88",
        "sha256": "c46fce463ca55eefa66965119e70d80255ca2f5f26ea31ce7ca010b7829440ed",
        "lib": "libhoudini.so",
    },
    "libndk": {
        "zip": NB_RESEARCH / "ndk11.zip",
        "top": "vendor_google_proprietary_ndk_translation-prebuilt-9324a8914b649b885dad6f2bfd14a67e5d1520bf",
        "sha256": "87089b896ce6fed313dd5c2dd1bf22db857621c27e04471aadda69a1a2795fa1",
        "lib": "libndk_translation.so",
    },
}

LAWNCHAIR = {
    "url": (
        "https://github.com/LawnchairLauncher/lawnchair/releases/download/"
        "v12.1.0-alpha.4/Lawnchair.12.1.0.Alpha.4.apk"
    ),
    "sha256": "db2c5ef7af633367b155dd7c132ddf5559a126456e69a4f029951afa2271c364",
    "size": 12094194,
    "version": "12.1.0-alpha.4",
}

DEFAULT_PROXY = "http://127.0.0.1:7897"

# The desktop app's default AVD is 1280x720 (see
# crates/easydroid-core/src/config.rs, Resolution::default). Boot animation
# frames are drawn at their *native* size and only centred -- bootanimation never
# scales them -- so the frame size has to match the screen, or a larger frame is
# clipped. Both assets are therefore generated for that resolution, which is also
# the artwork's own 16:9 aspect.
BOOT_W, BOOT_H = 1280, 720
BOOT_BG = (11, 22, 44)

WALLPAPER_SIZE = (1280, 720)


def sha256_of(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def log(message: str) -> None:
    print(f"[easydroid] {message}", flush=True)


def _display(path: Path) -> str:
    """A short, readable path for log lines.

    `--device-dir` may be relative to the current directory and need not live
    under REPO_ROOT: aosp12-build.sh passes `device/easydroid_x86_64` while
    sitting inside the AOSP checkout, which is nowhere near the repository.
    `Path.relative_to(REPO_ROOT)` raises ValueError in that case, so fall back to
    the path as given.
    """
    try:
        return str(path.resolve().relative_to(REPO_ROOT))
    except (ValueError, OSError):
        return str(path)


# ---------------------------------------------------------------------------
# Translation layer
# ---------------------------------------------------------------------------


def extract_layer(name: str, layer_zip: Path | None, out_dir: Path) -> None:
    spec = LAYERS[name]
    source = layer_zip or spec["zip"]
    if not source.is_file():
        raise SystemExit(
            f"translation layer archive not found: {source}\n"
            f"place {spec['zip'].name} under nb_research/ or pass --layer-zip"
        )
    actual = sha256_of(source)
    if spec["sha256"] and actual != spec["sha256"]:
        raise SystemExit(
            f"{source.name}: SHA-256 mismatch\n  expected {spec['sha256']}\n  actual   {actual}"
        )
    log(f"{name}: {source.name} sha256={actual}")

    target = out_dir / "prebuilts" / name
    if target.exists():
        shutil.rmtree(target)
    target.mkdir(parents=True)

    copied: list[str] = []
    with zipfile.ZipFile(source) as archive:
        prefix = spec["top"] + "/"
        for name_in_zip in archive.namelist():
            if not name_in_zip.startswith(prefix) or name_in_zip.endswith("/"):
                continue
            relative = name_in_zip[len(prefix):]
            # Only the runtime payload. The archive's own build glue
            # (Android.mk, README) is not used: this device tree installs the
            # files through the generated copy list instead, which is what
            # makes the /system placement and SELinux labels explicit.
            if not relative.startswith("prebuilts/"):
                continue
            destination = target / relative[len("prebuilts/"):]
            destination.parent.mkdir(parents=True, exist_ok=True)
            with archive.open(name_in_zip) as reader, destination.open("wb") as writer:
                shutil.copyfileobj(reader, writer)
            copied.append(relative)

    log(f"{name}: extracted {len(copied)} files into {_display(target)}")

    # The archives' init .rc and binfmt register files reference /vendor, because
    # upstream installs the translator there. This device tree installs it under
    # /system (that is where the native-bridge search paths are), so the paths
    # inside those small text files have to be rewritten. Without this the init
    # script copies from /vendor/etc/binfmt_misc, finds nothing, and no ARM
    # executable ever runs - the classic silent native-bridge failure.
    rewrite_vendor_paths(target)

    # The sepolicy shipped in the archive targets /vendor; replace it with a
    # /system-targeted policy.
    write_sepolicy(name, source, out_dir)

    # Write the copy list the product makefile includes.
    write_copy_list(name, out_dir)


def rewrite_vendor_paths(root: Path) -> None:
    """Point the layer's own text references at /system instead of /vendor.

    Only the small text files are touched (init .rc, binfmt_misc registers,
    ld.config/cpuinfo templates); binaries are left byte-identical. Each
    rewritten file is logged, because these are the files whose paths decide
    whether the bridge actually starts.
    """
    rewritten: list[str] = []
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        # Text payload only: everything under etc/ is small and textual, and a
        # .so or an ELF must never be touched.
        if path.suffix not in ("", ".rc", ".txt", ".conf") and path.parent.name != "binfmt_misc":
            continue
        if path.stat().st_size > 64 * 1024:
            continue
        try:
            original = path.read_text(encoding="utf-8")
        except (UnicodeDecodeError, OSError):
            continue
        if "/vendor/" not in original:
            continue
        updated = original.replace("/vendor/", "/system/")
        path.write_text(updated, encoding="utf-8")
        rewritten.append(path.name)

    if rewritten:
        log(f"paths: /vendor -> /system in {len(rewritten)} file(s): "
            f"{', '.join(sorted(set(rewritten)))}")


def write_sepolicy(name: str, source: Path, out_dir: Path) -> None:
    spec = LAYERS[name]
    policy_dir = out_dir / "nativebridge" / name / "sepolicy"
    if policy_dir.exists():
        shutil.rmtree(policy_dir)
    policy_dir.mkdir(parents=True)

    # Record what the archive shipped, so the log states what was replaced.
    shipped: dict[str, str] = {}
    with zipfile.ZipFile(source) as archive:
        for entry in archive.namelist():
            if entry.endswith("/") or "/sepolicy/" not in entry:
                continue
            filename = entry.rsplit("/", 1)[1]
            shipped[filename] = archive.read(entry).decode("utf-8", "replace")

    # Always emit a file_contexts of our own: it is what lets app processes map
    # the translator, and it must name /system paths because that is where the
    # copy list puts the files.
    if name == "houdini":
        contexts = textwrap.dedent(
            """\
            # EasyDroid: ARM translation layer supplied by Intel's Houdini.
            # Paths are /system, matching nativebridge/copy_files.mk.
            /system/lib64/libhoudini\\.so      u:object_r:same_process_hal_file:s0
            /system/lib/libhoudini\\.so        u:object_r:same_process_hal_file:s0
            /system/lib64/arm64(/.*)?          u:object_r:same_process_hal_file:s0
            /system/lib/arm(/.*)?              u:object_r:same_process_hal_file:s0
            /system/bin/houdini(64)?           u:object_r:same_process_hal_file:s0
            /system/bin/arm(64)?(/.*)?         u:object_r:same_process_hal_file:s0
            /system/etc/binfmt_misc(/.*)?      u:object_r:system_file:s0
            """
        )
    else:
        contexts = textwrap.dedent(
            """\
            # EasyDroid: ARM translation layer supplied by Google's
            # ndk_translation. Paths are /system, matching
            # nativebridge/copy_files.mk.
            /system/lib64/libndk_translation\\.so           u:object_r:same_process_hal_file:s0
            /system/lib64/libndk_translation_.*\\.so        u:object_r:same_process_hal_file:s0
            /system/lib64/arm64(/.*)?                       u:object_r:same_process_hal_file:s0
            /system/lib/arm(/.*)?                           u:object_r:same_process_hal_file:s0
            /system/bin/ndk_translation_program_runner.*    u:object_r:same_process_hal_file:s0
            /system/etc/binfmt_misc(/.*)?                   u:object_r:system_file:s0
            /system/etc/ld\\.config\\.arm(64)?\\.txt            u:object_r:system_file:s0
            /system/etc/cpuinfo\\.arm(64)?\\.txt                u:object_r:system_file:s0
            """
        )
    (policy_dir / "file_contexts").write_text(contexts, encoding="utf-8")

    # Property labels: deliberately EMPTY - see the reasoning in
    # scripts/write_bridge_sepolicy.py (PROPERTY_CONTEXTS). Two labels were
    # tried and both fail:
    #
    #   * ro.enable.native.bridge.* / ro.ndk_translation.version are
    #     system_public_prop/default_prop, and a property_contexts file under
    #     device/ is treated as VENDOR policy: check_prop_prefix (part of the
    #     vendor_property_contexts soong module) rejects every non-vendor
    #     prefix with "violations found: ... not properly namespaced", which
    #     VTS enforces. Writing them here hard-fails the build once the vendor
    #     property check runs.
    #
    #   * ro.dalvik.* is dalvik_prop (already labelled by AOSP's own
    #     system/sepolicy, exported as system_public_prop), so a duplicate
    #     vendor-side label is neither needed nor allowed.
    #
    # An unlabelled property falls back to default_prop in property_service
    # (BuildTrie), which is exactly what the bridge needs at runtime. Keep the
    # file (empty) so the module structure stays uniform across bridges.
    props = textwrap.dedent(
        """\
        # EasyDroid native bridge: intentionally no property_contexts entries.
        #
        # See scripts/write_bridge_sepolicy.py. Unlabelled properties default to
        # default_prop, and a property_contexts file under device/ is subject to
        # the VENDOR property namespace rules, which reject `ro.enable.*`.
        """
    )
    (policy_dir / "property_contexts").write_text(props, encoding="utf-8")

    # A minimal .te. The upstream one assumes /vendor paths and vendor_init; with
    # the /system placement what is needed is:
    #   * app processes mapping the translator (same_process_hal_file),
    #   * init writing the binfmt_misc registers.
    # `get_prop`/`set_prop` take a single argument, so every domain is named
    # explicitly rather than assumed.
    te = textwrap.dedent(
        """\
        # EasyDroid: allow app processes to map the ARM translator.
        allow appdomain same_process_hal_file:file { execute read open getattr map };
        allow shell same_process_hal_file:file rx_file_perms;

        # binfmt_misc registration for stand-alone ARM executables. The bridge's
        # init .rc copies the register files into /proc/sys/fs/binfmt_misc
        # during early-init, which is before the framework exists.
        allow init proc:dir mounton;
        allow init binfmt_miscfs:dir { create read open getattr search };
        allow init binfmt_miscfs:file { create write read open getattr setattr };

        # The native bridge properties are read by the framework and by apps.
        # Everything is labelled dalvik_prop (a system_public_prop), so these
        # reads are legal for non-coredomain. Their values are baked at build
        # time through PRODUCT_PROPERTY_OVERRIDES, so no set_prop appears here:
        # `neverallow { domain -init } default_prop:property_service set`
        # forbids every non-init domain from writing default_prop, and leaving
        # it out is what lets build/make run sepolicy_neverallows.
        get_prop(system_server, dalvik_prop)
        get_prop(shell, dalvik_prop)
        get_prop(appdomain, dalvik_prop)
        """
    )
    (policy_dir / "easydroid_nativebridge.te").write_text(te, encoding="utf-8")

    if shipped:
        log(f"{name}: upstream sepolicy had {', '.join(sorted(shipped))}; "
            f"replaced with a /system-targeted policy")


def write_copy_list(name: str, out_dir: Path) -> None:
    """Emit nativebridge/copy_files_<bridge>.mk mapping each bridge file to a path."""
    root = out_dir / "prebuilts" / name
    if not root.is_dir():
        raise SystemExit(f"no extracted prebuilts for {name}")

    mapping: list[str] = []
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(root).as_posix()
        src = f"$(LOCAL_PATH)/prebuilts/{name}/{relative}"

        if relative == "lib64/" + LAYERS[name]["lib"]:
            dest = "system/lib64/" + LAYERS[name]["lib"]
        elif relative == "lib/" + LAYERS[name]["lib"]:
            dest = "system/lib/" + LAYERS[name]["lib"]
        elif relative.startswith("lib64/arm64/"):
            dest = "system/lib64/arm64/" + relative[len("lib64/arm64/"):]
        elif relative.startswith("lib/arm/"):
            dest = "system/lib/arm/" + relative[len("lib/arm/"):]
        elif relative.startswith("bin/arm64/"):
            dest = "system/bin/arm64/" + relative[len("bin/arm64/"):]
        elif relative.startswith("bin/arm/"):
            dest = "system/bin/arm/" + relative[len("bin/arm/"):]
        elif relative.startswith("bin/"):
            dest = "system/bin/" + relative[len("bin/"):]
        elif relative.startswith("etc/binfmt_misc/"):
            dest = "system/etc/binfmt_misc/" + relative[len("etc/binfmt_misc/"):]
        elif relative.startswith("etc/init/"):
            dest = "system/etc/init/" + relative[len("etc/init/"):]
        elif relative.startswith("etc/"):
            dest = "system/etc/" + relative[len("etc/"):]
        else:
            continue
        mapping.append(f"    {src}:{dest}")

    if not mapping:
        raise SystemExit(f"{name}: no files mapped, the archive layout changed")

    lines = [
        "# Generated by scripts/easydroid_aosp.py - do not edit.",
        f"# Translation layer: {name} ({len(mapping)} files)",
        "",
        "# Every continuation line needs its own trailing backslash; a missing one",
        "# turns the rest of the list into make syntax errors rather than a copy.",
        "PRODUCT_COPY_FILES += \\",
    ]
    for index, entry in enumerate(mapping):
        last = index == len(mapping) - 1
        lines.append(entry if last else entry + " \\")
    lines.append("")

    # Per-bridge file name: a single copy_files.mk was overwritten when both
    # layers were prepared in one run, which silently produced an image with the
    # wrong translator installed.
    destination = out_dir / "nativebridge" / f"copy_files_{name}.mk"
    destination.write_text("\n".join(lines), encoding="utf-8")
    log(f"{name}: wrote {destination.name} ({len(mapping)} files)")


# ---------------------------------------------------------------------------
# Branding assets
# ---------------------------------------------------------------------------


def load_pillow():
    try:
        from PIL import Image, ImageDraw, ImageFilter  # noqa: F401
    except ImportError as exc:  # pragma: no cover - environment issue
        raise SystemExit(
            "Pillow is required to generate the boot animation and wallpaper: "
            f"{exc}"
        ) from exc
    from PIL import Image, ImageDraw, ImageFilter

    return Image, ImageDraw, ImageFilter


def fit_cover(image, size):
    """Resize `image` to cover `size`, centre-cropping the overflow."""
    from PIL import Image

    target_w, target_h = size
    scale = max(target_w / image.width, target_h / image.height)
    new_size = (max(1, round(image.width * scale)), max(1, round(image.height * scale)))
    resized = image.resize(new_size, Image.LANCZOS)
    left = (new_size[0] - target_w) // 2
    top = (new_size[1] - target_h) // 2
    return resized.crop((left, top, left + target_w, top + target_h))


def build_wallpaper(out_dir: Path) -> Path:
    Image, _, _ = load_pillow()
    source = PICTURES / "壁纸.png"
    if not source.is_file():
        raise SystemExit(f"wallpaper source missing: {source}")

    branding = out_dir / "branding"
    branding.mkdir(parents=True, exist_ok=True)

    with Image.open(source) as raw:
        artwork = raw.convert("RGB")
        # Source is 1672x941 (~16:9); the AVD is 1280x720 (16:9), so a cover
        # resize keeps the whole composition and only trims a few percent.
        canvas = fit_cover(artwork, WALLPAPER_SIZE)

    destination = branding / "default_wallpaper.png"
    canvas.save(destination, format="PNG", optimize=True)
    log(f"wallpaper: {source.name} -> {_display(destination)} "
        f"({canvas.width}x{canvas.height})")
    return destination


def build_bootanimation(out_dir: Path) -> Path:
    Image, ImageDraw, ImageFilter = load_pillow()
    source = PICTURES / "标志.png"
    if not source.is_file():
        raise SystemExit(f"boot animation logo missing: {source}")

    branding = out_dir / "branding"
    branding.mkdir(parents=True, exist_ok=True)

    with Image.open(source) as raw:
        logo = raw.convert("RGBA")

    # Trim the logo's transparent margin so it fills a predictable fraction of
    # the screen regardless of how the source PNG was exported.
    bbox = logo.getbbox()
    if bbox:
        logo = logo.crop(bbox)

    # Scale the logo to 42% of the screen width.
    logo_w = int(BOOT_W * 0.42)
    logo_h = max(1, round(logo.height * logo_w / logo.width))
    logo = logo.resize((logo_w, logo_h), Image.LANCZOS)

    frames: list[bytes] = []
    # A short fade-in: 18 frames from 0% to 100% opacity, then a long hold, so
    # the animation is stable for however long the first boot takes.
    fade_steps = 18
    hold_steps = 10
    for index in range(fade_steps + hold_steps):
        opacity = 1.0 if index >= fade_steps else (index + 1) / fade_steps
        frame = Image.new("RGB", (BOOT_W, BOOT_H), BOOT_BG)
        layer = logo.copy()
        if opacity < 1.0:
            alpha = layer.getchannel("A").point(lambda v, o=opacity: int(v * o))
            layer.putalpha(alpha)
        x = (BOOT_W - logo_w) // 2
        y = (BOOT_H - logo_h) // 2
        frame.paste(layer, (x, y), layer)
        buffer = io.BytesIO()
        frame.save(buffer, format="PNG", optimize=True)
        frames.append(buffer.getvalue())

    total = fade_steps + hold_steps
    # desc.txt:
    #   <w> <h> <fps>
    #   p <count> <pause-ms> <folder> [#background] [#clock] [clockpos]
    # fps 24 and count 1 means the part plays one full pass through its frames.
    desc = (
        f"{BOOT_W} {BOOT_H} 24\n"
        f"p 1 0 part0\n"
    )

    destination = branding / "bootanimation.zip"
    with zipfile.ZipFile(destination, "w") as archive:
        # bootanimation only accepts *stored* entries; deflated PNGs are
        # skipped with "bootanimation.zip is compressed; must be only stored".
        archive.writestr(
            zipfile.ZipInfo("desc.txt"),
            desc.encode("ascii"),
            compress_type=zipfile.ZIP_STORED,
        )
        for index, data in enumerate(frames):
            info = zipfile.ZipInfo(f"part0/{index:04d}.png")
            archive.writestr(info, data, compress_type=zipfile.ZIP_STORED)

    log(f"bootanimation: {source.name} -> {_display(destination)} "
        f"({total} frames, {BOOT_W}x{BOOT_H})")
    return destination


# ---------------------------------------------------------------------------
# Lawnchair
# ---------------------------------------------------------------------------


def fetch_lawnchair(out_dir: Path, proxy: str | None, local_apk: Path | None) -> Path:
    # Must live in lawnchair/, next to the Android.bp that imports it: soong
    # refuses a module that reads outside its own directory, and reports
    # "Path is outside directory: ../prebuilts/Lawnchair.apk".
    destination = out_dir / "lawnchair" / "Lawnchair.apk"
    destination.parent.mkdir(parents=True, exist_ok=True)
    if local_apk:
        if not local_apk.is_file():
            raise SystemExit(f"--lawnchair-apk not found: {local_apk}")
        shutil.copyfile(local_apk, destination)
    elif destination.is_file() and sha256_of(destination) == LAWNCHAIR["sha256"]:
        log("lawnchair: cached copy is intact")
    else:
        download(LAWNCHAIR["url"], destination, proxy)

    actual = sha256_of(destination)
    if actual != LAWNCHAIR["sha256"]:
        destination.unlink(missing_ok=True)
        raise SystemExit(
            f"Lawnchair APK SHA-256 mismatch\n  expected {LAWNCHAIR['sha256']}\n  actual   {actual}"
        )
    size = destination.stat().st_size
    if LAWNCHAIR["size"] and size != LAWNCHAIR["size"]:
        raise SystemExit(f"Lawnchair APK size mismatch: {size} != {LAWNCHAIR['size']}")
    log(f"lawnchair: {LAWNCHAIR['version']} sha256={actual} ({size} bytes)")
    return destination


def download(url: str, destination: Path, proxy: str | None) -> None:
    # CI passes --proxy none (a literal string) to mean "no proxy". It is truthy
    # in Python, so without this normalisation urllib would try to use the host
    # named "none" as a proxy and fail with "Temporary failure in name
    # resolution" -- exactly what happened on GitHub Actions run 47478609559
    # while downloading the Lawnchair APK. Treat the common spellings of "off"
    # the same as None.
    if proxy and proxy.strip().lower() in ("none", "off", "direct", ""):
        proxy = None
    handlers = []
    if proxy:
        handlers.append(urllib.request.ProxyHandler({"http": proxy, "https": proxy}))
    else:
        handlers.append(urllib.request.ProxyHandler({}))
    opener = urllib.request.build_opener(*handlers)
    opener.addheaders = [("User-Agent", "EasyDroid-AOSP/1.0")]
    log(f"downloading {url}" + (f" via {proxy}" if proxy else " (direct)"))
    try:
        with opener.open(url, timeout=120) as response, destination.open("wb") as out:
            shutil.copyfileobj(response, out)
    except Exception as exc:  # noqa: BLE001 - reported, not swallowed
        destination.unlink(missing_ok=True)
        raise SystemExit(f"download failed: {url}\n  {exc}") from exc


# ---------------------------------------------------------------------------
# AOSP source edits
# ---------------------------------------------------------------------------

PATCH_DIR = REPO_ROOT / "system" / "aosp12" / "patches"
PATCH_FILE = PATCH_DIR / "easydroid-launcher.json"

# Every *.json under patches/ is applied, in name order. Keeping them separate
# per concern (launcher branding, crosvm graphics, ...) means one patch can be
# dropped without touching another, and a patch that no longer matches its
# target fails on its own instead of blocking the rest.
def _patch_specs():
    import json
    specs = []
    for path in sorted(PATCH_DIR.glob("*.json")):
        specs.append((path, json.loads(path.read_text(encoding="utf-8"))))
    return specs


def apply_patches(aosp_root: Path) -> int:
    """Apply the device tree's declarative source edits to an AOSP checkout.

    Idempotent: an edit whose replacement text is already present is reported as
    applied and left alone. A non-optional edit whose search text is missing is a
    hard failure, because it means the AOSP revision changed and the value the
    build depends on would silently stay at the AOSP default.
    """
    import json

    if not PATCH_DIR.is_dir():
        raise SystemExit(f"patch directory missing: {PATCH_DIR}")

    if not (aosp_root / "build" / "envsetup.sh").is_file():
        raise SystemExit(f"{aosp_root} is not an AOSP checkout (no build/envsetup.sh)")

    failures = 0
    for spec_path, spec in _patch_specs():
        log(f"patch set: {spec_path.name}")
        for edit in spec["edits"]:
            target = aosp_root / edit["path"]
            optional = bool(edit.get("optional"))
            if not target.is_file():
                if optional:
                    log(f"patch: skipped (absent) {edit['path']}")
                    continue
                print(f"  ! missing file: {edit['path']}", file=sys.stderr)
                failures += 1
                continue

            text = target.read_text(encoding="utf-8")
            if edit["replace"] in text:
                log(f"patch: already applied  {edit['path']}")
                continue
            if edit["find"] not in text:
                if optional:
                    log(f"patch: skipped (pattern gone) {edit['path']}")
                    continue
                print(f"  ! pattern not found in {edit['path']}: {edit['why']}", file=sys.stderr)
                failures += 1
                continue

            target.write_text(text.replace(edit["find"], edit["replace"], 1), encoding="utf-8")
            log(f"patch: {edit['why']}  [{edit['path']}]")

    if failures:
        print(f"{failures} source edit(s) could not be applied", file=sys.stderr)
        return 1
    return 0


# ---------------------------------------------------------------------------
# Verification
# ---------------------------------------------------------------------------


def verify(out_dir: Path, bridge: str) -> int:
    problems: list[str] = []
    required = [
        out_dir / "branding" / "bootanimation.zip",
        out_dir / "branding" / "default_wallpaper.png",
        out_dir / "lawnchair" / "Lawnchair.apk",
        out_dir / "config.fs",
    ]
    if bridge != "none":
        required += [
            out_dir / "nativebridge" / f"copy_files_{bridge}.mk",
            out_dir / "prebuilts" / bridge,
            out_dir / "nativebridge" / bridge / "sepolicy" / "file_contexts",
        ]
    for path in required:
        if not path.exists():
            problems.append(f"missing: {_display(path)}")

    if bridge != "none":
        pre = out_dir / "prebuilts" / bridge
        if pre.is_dir():
            want = ["lib64/" + LAYERS[bridge]["lib"], "bin/arm64", "etc/init"]
            for item in want:
                if not (pre / item).exists():
                    problems.append(f"missing in layer: {item}")

    if problems:
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        return 1
    log("verify: all generated inputs are present")
    return 0


# ---------------------------------------------------------------------------


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", nargs="?", default="prepare",
                        choices=["prepare", "assets", "bridge", "lawnchair", "verify",
                                 "patch", "print-hashes"])
    parser.add_argument("--bridge", default="libndk", choices=["libndk", "houdini", "none", "both"])
    parser.add_argument("--layer-zip", type=Path,
                        help="use this translation-layer archive instead of nb_research/")
    parser.add_argument("--lawnchair-apk", type=Path,
                        help="use this APK instead of downloading the pinned release")
    parser.add_argument("--proxy", default=os.environ.get("EASYDROID_PROXY", DEFAULT_PROXY),
                        help=f"HTTP proxy for downloads (default {DEFAULT_PROXY}; "
                             "pass an empty string to go direct)")
    parser.add_argument("--device-dir", type=Path, default=DEVICE_DIR)
    parser.add_argument("--aosp-root", type=Path,
                        help="AOSP checkout to patch (command: patch)")
    args = parser.parse_args(argv)

    out_dir: Path = args.device_dir
    out_dir.mkdir(parents=True, exist_ok=True)
    proxy = args.proxy or None

    if args.command == "patch":
        root = args.aosp_root or Path.cwd()
        return apply_patches(root)

    if args.command == "print-hashes":
        for name, spec in LAYERS.items():
            path = spec["zip"]
            state = sha256_of(path) if path.is_file() else "missing"
            print(f"{name}\t{path.name}\t{state}")
        print(f"lawnchair\t{Path(LAWNCHAIR['url']).name}\t{LAWNCHAIR['sha256']}")
        return 0

    if args.command == "verify":
        bridge = args.bridge if args.bridge != "both" else "libndk"
        return verify(out_dir, bridge)

    bridges = ["libndk", "houdini"] if args.bridge == "both" else [args.bridge]

    if args.command in ("prepare", "assets"):
        build_wallpaper(out_dir)
        build_bootanimation(out_dir)

    if args.command in ("prepare", "lawnchair"):
        fetch_lawnchair(out_dir, proxy, args.lawnchair_apk)

    if args.command in ("prepare", "bridge"):
        for bridge in bridges:
            if bridge == "none":
                continue
            extract_layer(bridge, args.layer_zip, out_dir)

    log("done")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main(sys.argv[1:]))
    except KeyboardInterrupt:
        raise SystemExit(130) from None
