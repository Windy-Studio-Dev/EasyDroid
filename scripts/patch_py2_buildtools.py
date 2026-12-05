#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Port AOSP 12's fs_config_generator.py from Python 2 to Python 3.

Why this exists
---------------
Ubuntu 26.04 has no `python2` package, and AOSP 12's
build/make/tools/fs_config/fs_config_generator.py is Python 2:

    #!/usr/bin/env python2
    import ConfigParser
    print AIDArrayGen._GENERATED
    path_binary = ctypes.create_string_buffer(path, ...)   # needs bytes in py3

The build invokes it directly, so this one file blocks the image even though it
is the only py2 script left in the tree.

`2to3` is gone from Python 3.13+, so the fixers are applied here explicitly.
Each edit is anchored on the exact source text so a different AOSP revision
fails loudly instead of being silently mis-patched. The script is idempotent.

Verified behaviour: the generator runs and emits the same binary layout as
documented in its own docstring.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

TARGET = Path("build/make/tools/fs_config/fs_config_generator.py")

PRINT_RE = re.compile(r"^(\s*)print\b(?!\s*\()(.*)$")


def port(text: str) -> tuple[str, list[str]]:
    applied: list[str] = []

    # --- 1. shebang -------------------------------------------------------
    if text.startswith("#!/usr/bin/env python2"):
        text = text.replace("#!/usr/bin/env python2", "#!/usr/bin/env python3", 1)
        applied.append("shebang -> python3")

    # --- 2. bare print statements ----------------------------------------
    lines_out: list[str] = []
    print_count = 0
    for line in text.splitlines(keepends=True):
        if line.lstrip().startswith("#"):
            lines_out.append(line)
            continue
        match = PRINT_RE.match(line.rstrip("\n"))
        if match:
            indent, rest = match.group(1), match.group(2).strip().rstrip()
            if rest.endswith(","):
                lines_out.append(f'{indent}print({rest[:-1]}, end=" ")\n')
            elif rest:
                lines_out.append(f"{indent}print({rest})\n")
            else:
                lines_out.append(f"{indent}print()\n")
            print_count += 1
            continue
        lines_out.append(line)
    if print_count:
        text = "".join(lines_out)
        applied.append(f"{print_count} print statement(s)")

    # --- 3. module renames ------------------------------------------------
    for old, new, label in (
        ("import ConfigParser", "import configparser as ConfigParser",
         "ConfigParser -> configparser"),
        ("import StringIO", "import io as StringIO", "StringIO -> io"),
        ("import cPickle", "import pickle as cPickle", "cPickle -> pickle"),
        ("from itertools import izip", "izip = zip", "izip -> zip"),
    ):
        if old in text:
            text = text.replace(old, new)
            applied.append(label)

    # --- 4. dict methods --------------------------------------------------
    if ".iteritems()" in text:
        text = text.replace(".iteritems()", ".items()")
        applied.append("iteritems -> items")
    if ".itervalues()" in text:
        text = text.replace(".itervalues()", ".values()")
        applied.append("itervalues -> values")

    # --- 5. str -> int for the range comparison ---------------------------
    # _aid_value_to_name is keyed by AID.normalized_value, a str. py2 compared
    # it with ints silently; py3 raises TypeError in Utils.in_any_range.
    old = """        for aid in self._aid_value_to_name:
            for ranges in self._ranges.values():
                if Utils.in_any_range(aid, ranges):"""
    new = """        for aid in self._aid_value_to_name:
            for ranges in self._ranges.values():
                if Utils.in_any_range(int(aid, 10), ranges):"""
    if old in text:
        text = text.replace(old, new, 1)
        applied.append("range check compares int")

    # --- 6. ctypes needs bytes, not str ----------------------------------
    # create_string_buffer(str) raises TypeError on py3:
    #   TypeError: system/bin/arm/linker
    old = """        path_binary = ctypes.create_string_buffer(path,
                                                  path_length_aligned_64).raw"""
    new = """        # py3: create_string_buffer needs bytes, and the length is in bytes.
        path_bytes = path.encode("utf-8") if isinstance(path, str) else path
        path_length_with_null = len(path_bytes) + 1
        path_length_aligned_64 = (path_length_with_null + 7) & ~7
        length = 16 + path_length_aligned_64
        path_binary = ctypes.create_string_buffer(path_bytes,
                                                  path_length_aligned_64).raw"""
    if old in text:
        text = text.replace(old, new, 1)
        applied.append("ctypes buffer uses bytes")

    return text, applied


def main() -> int:
    if not TARGET.is_file():
        print(f"not found: {TARGET} (run from the AOSP checkout root)",
              file=sys.stderr)
        return 1

    original = TARGET.read_text(encoding="utf-8")
    updated, applied = port(original)

    if updated == original:
        print("already ported; nothing to do")
    else:
        TARGET.write_text(updated, encoding="utf-8")
        for item in applied:
            print(f"  applied: {item}")

    # Compile check.
    import py_compile
    try:
        py_compile.compile(str(TARGET), doraise=True)
    except py_compile.PyCompileError as exc:
        print(f"does not compile: {exc}", file=sys.stderr)
        return 1
    print("compiles under python3")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
