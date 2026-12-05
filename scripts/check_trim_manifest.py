#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (c) 2026 EasyDroid contributors
"""Check the trim manifest against the real AOSP manifest.

`repo sync` silently ignores a <remove-project> whose name does not exist.
That turns a typo into "the trim did nothing" - a 20 GB surprise at the worst
possible moment. This script resolves every name in the local manifest against
the upstream manifest and also verifies that no project the build depends on
got removed.

    python3 scripts/check_trim_manifest.py --manifest default.xml \\
        --trim system/aosp12/local_manifests/easydroid-trim.xml
"""

from __future__ import annotations

import argparse
import re
import sys
import urllib.request
import xml.etree.ElementTree as ET
from pathlib import Path

# Projects the goldfish x86_64 product provably needs. Checked against
# device/generic/goldfish/64bitonly/product/sdk_phone64_x86_64.mk and
# device/generic/goldfish/x86_64-kernel.mk.
REQUIRED = {
    "device/generic/goldfish",
    "device/generic/goldfish-opengl",
    "device/generic/common",
    "device/sample",
    "kernel/configs",
    "kernel/prebuilts/5.10/x86-64",  # note: repo name uses x86-64, path x86_64
    "kernel/prebuilts/common-modules/virtual-device/5.10/x86-64",
}

# Projects that must stay because another module in the tree depends on a module
# they define, even though this product does not inherit their makefiles.
#
# Soong parses every Android.bp and resolves dependencies across the whole tree,
# so removing a provider fails the bootstrap with "depends on undefined module"
# rather than "module not found for this product".
#
# Both entries below were discovered by breaking a real build:
#   device/generic/vulkan-cereal  -> libgfxstream_backend, used by crosvm
#   device/google/cuttlefish      -> libcdisk_spec, libimage_aggregator,
#                                    libcuttlefish_fs/libcuttlefish_utils,
#                                    used by packages/modules/Virtualization
#
# The general lesson: do not trim device/ trees. They are 463 MB out of 84 GB,
# and every removal risks a bootstrap failure that costs a full rebuild cycle.
REQUIRED_PROVIDERS = {
    "device/generic/vulkan-cereal": "libgfxstream_backend, used by external/crosvm/rutabaga_gfx",
    "device/google/cuttlefish": "libcdisk_spec/libcuttlefish_fs, used by packages/modules/Virtualization",
    "device/google/cuttlefish_prebuilts": "cuttlefish prebuilt payloads",
}

# Trimming device/ is refused outright: see the module comment above.
FORBIDDEN_PREFIX = "device/"

UPSTREAM = (
    "https://android.googlesource.com/platform/manifest/+/refs/tags/"
    "android-12.0.0_r34/default.xml?format=TEXT"
)


def load_upstream(path: Path | None) -> ET.Element:
    if path and path.is_file():
        return ET.parse(path).getroot()
    import base64

    print(f"fetching {UPSTREAM}", file=sys.stderr)
    with urllib.request.urlopen(UPSTREAM, timeout=120) as response:
        raw = base64.b64decode(response.read())
    import io

    return ET.fromstring(raw.decode("utf-8"))


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path,
                        help="upstream default.xml (downloaded if omitted)")
    parser.add_argument("--trim", type=Path, required=True)
    args = parser.parse_args(argv)

    upstream = load_upstream(args.manifest)
    trim = ET.parse(args.trim).getroot()

    known = {p.get("name") for p in upstream.iter("project") if p.get("name")}
    removed = [p.get("name") for p in trim.iter("remove-project") if p.get("name")]

    problems: list[str] = []

    unknown = [n for n in removed if n not in known]
    for name in unknown:
        problems.append(f"not in upstream manifest (repo would ignore it): {name}")

    clobbered = [n for n in removed if n in REQUIRED]
    for name in clobbered:
        problems.append(f"REQUIRED for this product but removed: {name}")

    # Providers: removing one of these compiles fine but fails soong_build with
    # "depends on undefined module".
    for name, why in REQUIRED_PROVIDERS.items():
        if name in removed:
            problems.append(f"removed, but it provides {why}: {name}")

    # Device trees are out of scope for trimming: soong resolves module names
    # across every Android.bp in the tree, so a device project nothing here
    # inherits can still be the sole provider of a module another project links
    # against. Two builds were lost learning this.
    device_removals = [n for n in removed if n.startswith(FORBIDDEN_PREFIX)]
    for name in device_removals:
        problems.append(
            f"device trees must not be trimmed (they are <1% of the tree and "
            f"can break soong_build): {name}")

    duplicated = {n for n in removed if removed.count(n) > 1}
    for name in sorted(duplicated):
        problems.append(f"listed more than once: {name}")

    print(f"upstream projects : {len(known)}")
    print(f"removals declared : {len(removed)}")
    print(f"removals valid    : {len(removed) - len(unknown)}")
    print(f"remaining         : {len(known) - (len(removed) - len(unknown))}")

    if problems:
        print()
        for problem in problems:
            print(f"  ! {problem}", file=sys.stderr)
        return 1

    print("\ntrim manifest is consistent with the upstream manifest")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
