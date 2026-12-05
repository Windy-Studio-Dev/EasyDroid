#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Add the mandatory `caps` key to every path section of a config.fs.

fs_config_generator.py recognises a path section only when all four options are
present:

    _SECTIONS = [('_handle_aid', ('value',)),
                 ('_handle_path', ('mode', 'user', 'group', 'caps'))]
    ...
    if all([config.has_option(section, item) for item in options]):

A section with only mode/user/group matches no handler and the generator exits
with `Invalid section "..."`. `caps` is allowed to be empty of *capabilities* but
the key must be present with a non-empty value; `0` is the conventional
"no capabilities" marker and is what the toolchain itself uses.

Also: section names are parsed by ConfigParser, so a backslash-escaped dot
(`libhoudini\\.so`) is not a valid INI key character in the way it looks - it is
fine, but the escaping is unnecessary and confusing. This script leaves names
alone; it only guarantees the four keys exist.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

DEVICE = Path("system/aosp12/device/easydroid_x86_64/config.fs")

# A section header line.
SECTION = re.compile(r"^\[(?P<name>.+)\]\s*$")


def patch(path: Path) -> int:
    lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
    out: list[str] = []
    added = 0
    i = 0
    while i < len(lines):
        line = lines[i]
        match = SECTION.match(line.rstrip("\n"))
        out.append(line)
        if not match:
            i += 1
            continue

        # Collect the options belonging to this section.
        block: list[str] = []
        j = i + 1
        while j < len(lines):
            candidate = lines[j]
            if SECTION.match(candidate.rstrip("\n")) or (
                    candidate.strip() and not candidate.strip().startswith("#")
                    and ":" not in candidate and "=" not in candidate):
                break
            if candidate.strip().startswith("#") or not candidate.strip():
                break
            block.append(candidate)
            j += 1

        keys = {b.split(":", 1)[0].strip().lower() for b in block if ":" in b}
        # A section that is all-digit / AID style (value: N) is an aid section.
        if "value" in keys:
            out.extend(block)
            i = j
            continue
        if "caps" not in keys:
            if block and not block[-1].endswith("\n"):
                block[-1] = block[-1] + "\n"
            block.append("caps: 0\n")
            added += 1
        out.extend(block)
        i = j

    path.write_text("".join(out), encoding="utf-8")
    return added


def main() -> int:
    target = DEVICE
    if not target.is_file():
        print(f"not found: {target} (run from the repo root)", file=sys.stderr)
        return 1
    added = patch(target)
    print(f"added 'caps: 0' to {added} section(s) in {target}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
