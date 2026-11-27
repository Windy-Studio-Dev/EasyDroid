# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors

"""End-to-end tests for report generation and the CLI contract."""

import io
import json
import re
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

import easydroid_reports
from easydroid_reports.cli import build_report, build_report_from_text, main
from easydroid_reports.sources import load_metadata

try:  # Optional dependency; CI installs it, local dev may not have it.
    import jsonschema  # type: ignore
except Exception:  # pragma: no cover - import failure means skip
    jsonschema = None

FIXTURES = Path(__file__).resolve().parent / "fixtures"
PYTHON_ROOT = Path(__file__).resolve().parent.parent
FATAL = FIXTURES / "logcat_fatal.txt"
META = FIXTURES / "meta.json"
SCHEMA_PATH = Path(easydroid_reports.__file__).resolve().parent / "schema" / "report.schema.json"


def load_fixture(name: str) -> str:
    return (FIXTURES / name).read_text(encoding="utf-8")


class ReportBuilderTests(unittest.TestCase):
    def test_report_shape_and_deterministic_timestamp(self) -> None:
        device, notes = load_metadata(META)
        document = build_report_from_text(
            load_fixture("logcat_fatal.txt"),
            device=device,
            meta_notes=notes,
            generated_at="2026-09-14T10:30:00Z",
        )
        self.assertEqual(document["generated_at"], "2026-09-14T10:30:00Z")
        self.assertEqual(document["report_version"], "1.0")
        self.assertEqual(document["tool"]["name"], "easydroid-reports")
        self.assertEqual(document["source"]["kind"], "logcat")
        self.assertEqual(document["source"]["package"], "com.example.easydroid.demo")
        self.assertEqual(document["crash"]["kind"], "fatal_exception")
        self.assertEqual(document["classification"]["category"], "angle_renderer")
        self.assertEqual(document["device"]["model"], "EasyDroid Demo Virtual Device")

        serialized = json.dumps(document)
        self.assertNotIn("demo@example.com", serialized)
        self.assertIn("[redacted-email]", serialized)
        self.assertGreaterEqual(document["redactions"]["count"], 4)
        self.assertEqual(
            document["redactions"]["kinds"],
            ["email", "windows_path", "android_serial", "ipv4"],
        )

    def test_report_uses_metadata_from_file(self) -> None:
        document = build_report(str(FATAL), str(META))
        self.assertEqual(document["device"]["translation_layer"], "libndk")
        self.assertEqual(document["device"]["qemu_version"], "8.2.0-easydroid")
        self.assertTrue(any("Synthetic capture" in note for note in document["notes"]))

    def test_no_redact_records_warning(self) -> None:
        document = build_report_from_text(
            load_fixture("logcat_fatal.txt"),
            redact=False,
            meta_notes=["demo@example.com"],
        )
        self.assertFalse(document["redactions"]["enabled"])
        self.assertEqual(document["redactions"]["count"], 0)
        self.assertIn("demo@example.com", json.dumps(document))
        self.assertIn(
            "redaction-disabled", [finding["id"] for finding in document["findings"]]
        )

    @unittest.skipIf(jsonschema is None, "jsonschema is not installed")
    def test_report_matches_schema(self) -> None:
        schema = json.loads(SCHEMA_PATH.read_text(encoding="utf-8"))
        document = build_report(str(FATAL), str(META))
        jsonschema.validate(instance=document, schema=schema)

    def test_unrecognized_input_still_produces_a_report(self) -> None:
        document = build_report_from_text("Nothing to see here.\n")
        self.assertEqual(document["crash"]["kind"], "none")
        self.assertEqual(document["classification"]["category"], "unknown")
        self.assertEqual(document["findings"][0]["id"], "crash-none")


class CliTests(unittest.TestCase):
    def test_cli_writes_json_and_markdown(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            json_path = Path(temp) / "out" / "report.json"
            markdown_path = Path(temp) / "out" / "report.md"
            stdout = io.StringIO()
            stderr = io.StringIO()
            with redirect_stdout(stdout), redirect_stderr(stderr):
                code = main(
                    [
                        "analyze",
                        "--log",
                        str(FATAL),
                        "--meta",
                        str(META),
                        "--json-out",
                        str(json_path),
                        "--md-out",
                        str(markdown_path),
                    ]
                )
            self.assertEqual(code, 0, stderr.getvalue())
            self.assertTrue(json_path.is_file())
            self.assertTrue(markdown_path.is_file())
            document = json.loads(json_path.read_text(encoding="utf-8"))
            self.assertEqual(document["classification"]["category"], "angle_renderer")
            markdown = markdown_path.read_text(encoding="utf-8")
            self.assertTrue(markdown.startswith("# EasyDroid Error Report"))
            self.assertIn("## Findings", markdown)

    def test_cli_writes_json_to_stdout(self) -> None:
        stdout = io.StringIO()
        with redirect_stdout(stdout), redirect_stderr(io.StringIO()):
            code = main(["analyze", "--log", str(FATAL)])
        self.assertEqual(code, 0)
        document = json.loads(stdout.getvalue())
        self.assertEqual(document["crash"]["kind"], "fatal_exception")

    def test_missing_log_exits_2(self) -> None:
        stderr = io.StringIO()
        with redirect_stdout(io.StringIO()), redirect_stderr(stderr):
            code = main(["analyze", "--log", str(FIXTURES / "missing.log")])
        self.assertEqual(code, 2)
        self.assertIn("cannot read", stderr.getvalue())

    def test_invalid_meta_exits_2(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "meta.json"
            path.write_text("not json", encoding="utf-8")
            stderr = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(stderr):
                code = main(["analyze", "--log", str(FATAL), "--meta", str(path)])
            self.assertEqual(code, 2)
            self.assertIn("invalid meta JSON", stderr.getvalue())

    def test_version_flag(self) -> None:
        with redirect_stdout(io.StringIO()):
            with self.assertRaises(SystemExit) as raised:
                main(["--version"])
        self.assertEqual(raised.exception.code, 0)

    def test_module_entry_point(self) -> None:
        result = subprocess.run(
            [sys.executable, "-m", "easydroid_reports", "--version"],
            cwd=str(PYTHON_ROOT),
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("easydroid-reports", result.stdout)


class GeneratedTimestampTests(unittest.TestCase):
    def test_default_timestamp_is_utc_iso8601(self) -> None:
        document = build_report_from_text("no crash")
        self.assertRegex(
            document["generated_at"], r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$"
        )

    def test_schema_file_is_valid_json(self) -> None:
        schema = json.loads(SCHEMA_PATH.read_text(encoding="utf-8"))
        self.assertEqual(schema["$schema"], "https://json-schema.org/draft/2020-12/schema")
        self.assertIn("report_version", schema["required"])


if __name__ == "__main__":
    unittest.main()