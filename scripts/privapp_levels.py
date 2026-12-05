#!/usr/bin/env python3
"""Extract signature|privileged protection levels from an AOSP framework manifest.

Feeds the priv-app permission allowlist generator: a preinstalled launcher may
only be granted permissions whose protectionLevel includes `signature` or
`privileged`, and only those have to be listed in the allowlist.
"""

from __future__ import annotations

import re
import sys
import xml.etree.ElementTree as ET

ANDROID = "{http://schemas.android.com/apk/res/android}"


def main(path: str) -> int:
    tree = ET.parse(path)
    root = tree.getroot()
    wanted: dict[str, str] = {}
    for perm in root.iter("permission"):
        name = perm.get(f"{ANDROID}name")
        level = perm.get(f"{ANDROID}protectionLevel", "")
        if not name:
            continue
        if "signature" in level or "privileged" in level:
            wanted[name] = level
    for name in sorted(wanted):
        print(f"{name}\t{wanted[name]}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1]))
