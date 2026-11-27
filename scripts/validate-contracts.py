#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors
"""Validate repository contracts before CI accepts a change.

Checks:
  * plugin/patch JSON Schemas against their example documents;
  * patch diff hashes match patch.json;
  * the generated report matches the report schema;
  * no proprietary binaries (libhoudini/libndk, .so/.dll/.exe/.img/.zip) are
    present in the source tree.

Requires `jsonschema` (CI installs it via pip).
"""

from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PYTHON_DIR = ROOT / "python"
sys.path.insert(0, str(PYTHON_DIR))

import jsonschema  # noqa: E402

from easydroid_reports.cli import build_report  # noqa: E402

FORBIDDEN_SUFFIXES = {".so", ".dll", ".exe", ".img", ".qcow2", ".zip", ".iso"}
FORBIDDEN_NAMES = ("libhoudini", "libndk")
IGNORED_DIRS = {".git", "target", "node_modules", "dist", "__pycache__", ".venv", ".tools"}


def load_json(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def validate_example(schema_path: Path, document_path: Path) -> None:
    schema = load_json(schema_path)
    document = load_json(document_path)
    jsonschema.validate(instance=document, schema=schema)
    print(f"OK  {document_path.relative_to(ROOT)}")


def validate_patch_hash() -> None:
    base = ROOT / "patches" / "examples" / "native-bridge-props-houdini"
    metadata = load_json(base / "patch.json")
    diff = (base / metadata["patch"]["file"]).read_bytes()
    digest = hashlib.sha256(diff).hexdigest()
    if digest != metadata["patch"]["sha256"]:
        raise SystemExit(
            f"patch hash mismatch: metadata has {metadata['patch']['sha256']}, file is {digest}"
        )
    print("OK  patch diff hash matches patch.json")


def validate_report() -> None:
    schema = load_json(PYTHON_DIR / "easydroid_reports" / "schema" / "report.schema.json")
    document = build_report(
        str(PYTHON_DIR / "tests" / "fixtures" / "logcat_fatal.txt"),
        str(PYTHON_DIR / "tests" / "fixtures" / "meta.json"),
    )
    jsonschema.validate(instance=document, schema=schema)
    print("OK  generated report matches report.schema.json")


def validate_plugin_entry() -> None:
    directory = ROOT / "examples" / "plugins" / "hello-world"
    manifest = load_json(directory / "plugin.json")
    entry = directory / manifest["entry"]
    if not entry.is_file():
        raise SystemExit(f"plugin entry missing: {entry}")
    if "activate" not in entry.read_text(encoding="utf-8"):
        raise SystemExit(f"plugin entry does not reference activate: {entry}")
    print("OK  example plugin entry exists")


def find_proprietary_binaries() -> list[Path]:
    findings: list[Path] = []
    for path in ROOT.rglob("*"):
        if not path.is_file():
            continue
        if any(part in IGNORED_DIRS for part in path.parts):
            continue
        lowered = path.name.lower()
        if lowered.endswith(tuple(FORBIDDEN_SUFFIXES)) or any(
            token in lowered for token in FORBIDDEN_NAMES
        ):
            findings.append(path.relative_to(ROOT))
    return findings


def main() -> int:
    validate_example(
        ROOT / "schemas" / "plugin.schema.json",
        ROOT / "examples" / "plugins" / "hello-world" / "plugin.json",
    )
    validate_example(
        ROOT / "schemas" / "patch.schema.json",
        ROOT / "patches" / "examples" / "native-bridge-props-houdini" / "patch.json",
    )
    validate_patch_hash()
    validate_report()
    validate_plugin_entry()

    findings = find_proprietary_binaries()
    if findings:
        print("ERROR proprietary binaries must not be committed:", file=sys.stderr)
        for item in findings:
            print(f"  {item}", file=sys.stderr)
        return 1

    print("OK  no proprietary binaries in the source tree")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())