# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors

"""Tests for logcat/tombstone parsing and metadata loading."""

import tempfile
import unittest
from pathlib import Path

from easydroid_reports.sources import (
    InputError,
    analyze_text,
    load_metadata,
    parse_logcat_line,
    read_text_file,
)

FIXTURES = Path(__file__).resolve().parent / "fixtures"


def fixture(name: str) -> str:
    return (FIXTURES / name).read_text(encoding="utf-8")


class LogcatLineTests(unittest.TestCase):
    def test_threadtime_line(self) -> None:
        line = parse_logcat_line(
            "09-14 10:22:01.210  4321  4321 E AndroidRuntime: FATAL EXCEPTION: main"
        )
        self.assertIsNotNone(line)
        assert line is not None
        self.assertTrue(line.is_logcat)
        self.assertEqual(line.level, "E")
        self.assertEqual(line.tag, "AndroidRuntime")
        self.assertEqual(line.pid, "4321")
        self.assertEqual(line.message, "FATAL EXCEPTION: main")

    def test_brief_line(self) -> None:
        line = parse_logcat_line("E/AndroidRuntime( 4321): FATAL EXCEPTION: main")
        self.assertIsNotNone(line)
        assert line is not None
        self.assertTrue(line.is_logcat)
        self.assertEqual(line.tag, "AndroidRuntime")
        self.assertEqual(line.level, "E")
        self.assertEqual(line.pid, "4321")
        self.assertEqual(line.message, "FATAL EXCEPTION: main")

    def test_plain_text_is_not_logcat(self) -> None:
        line = parse_logcat_line("Build fingerprint: 'LineageOS/demo'")
        self.assertIsNone(line)


class AnalyzeFixtureTests(unittest.TestCase):
    def test_fatal_exception(self) -> None:
        analysis = analyze_text(fixture("logcat_fatal.txt"))
        self.assertEqual(analysis.source.kind, "logcat")
        self.assertEqual(analysis.source.line_count, 14)
        self.assertEqual(analysis.crash.kind, "fatal_exception")
        self.assertEqual(analysis.crash.package, "com.example.easydroid.demo")
        self.assertTrue(
            (analysis.crash.exception or "").startswith("java.lang.RuntimeException")
        )
        self.assertTrue(
            any("MainActivity.onCreate" in line for line in analysis.crash.stack)
        )
        self.assertIn("FATAL EXCEPTION", analysis.crash_evidence or "")

    def test_brief_format_fatal_exception(self) -> None:
        analysis = analyze_text(fixture("logcat_brief.txt"))
        self.assertEqual(analysis.source.kind, "logcat")
        self.assertEqual(analysis.crash.kind, "fatal_exception")
        self.assertEqual(analysis.crash.package, "com.example.easydroid.demo")
        self.assertEqual(analysis.crash.exception, "java.lang.RuntimeException: demo failure")
        self.assertEqual(len(analysis.crash.stack), 3)

    def test_anr(self) -> None:
        analysis = analyze_text(fixture("logcat_anr.txt"))
        self.assertEqual(analysis.crash.kind, "anr")
        self.assertEqual(analysis.crash.package, "com.example.easydroid.demo")
        self.assertIn("Input dispatching timed out", analysis.anr_reason or "")
        self.assertTrue(
            any("nativeLoop" in line for line in analysis.crash.stack),
            analysis.crash.stack,
        )

    def test_native_crash(self) -> None:
        analysis = analyze_text(fixture("logcat_native.txt"))
        self.assertEqual(analysis.crash.kind, "native_crash")
        self.assertEqual(analysis.crash.package, "com.example.easydroid.demo")
        self.assertEqual(analysis.crash.signal, "SIGSEGV (11)")
        self.assertTrue(any("#00" in line for line in analysis.crash.stack))

    def test_tombstone(self) -> None:
        analysis = analyze_text(fixture("tombstone.txt"))
        self.assertEqual(analysis.source.kind, "tombstone")
        self.assertEqual(analysis.crash.kind, "tombstone")
        self.assertEqual(analysis.crash.signal, "SIGSEGV (11)")
        self.assertIn("EGL_BAD_ALLOC", analysis.abort_message or "")
        self.assertEqual(analysis.crash.package, "com.example.easydroid.demo")
        self.assertTrue(any("#01" in line for line in analysis.crash.stack))

    def test_no_crash(self) -> None:
        analysis = analyze_text("Nothing to see here.\n")
        self.assertEqual(analysis.crash.kind, "none")
        self.assertEqual(analysis.source.kind, "unknown")
        self.assertEqual(analysis.crash.stack, [])

    def test_logcat_without_crash_is_logcat(self) -> None:
        analysis = analyze_text(
            "--------- beginning of main\n"
            "09-14 10:00:00.000  123  123 I chatty  : uid=1000(example) expire 5 lines\n"
        )
        self.assertEqual(analysis.crash.kind, "none")
        self.assertEqual(analysis.source.kind, "logcat")

    def test_long_stack_is_truncated(self) -> None:
        lines = [
            "09-14 10:00:00.000  111  111 E AndroidRuntime: FATAL EXCEPTION: main",
            "09-14 10:00:00.000  111  111 E AndroidRuntime: Process: com.example.trunc, PID: 111",
            "09-14 10:00:00.000  111  111 E AndroidRuntime: java.lang.RuntimeException: boom",
        ]
        lines.extend(
            "09-14 10:00:00.000  111  111 E AndroidRuntime:     at com.example.Trunc.method{}(Trunc.java:{})".format(
                index, index
            )
            for index in range(70)
        )
        analysis = analyze_text("\n".join(lines))
        self.assertEqual(analysis.crash.kind, "fatal_exception")
        self.assertEqual(len(analysis.crash.stack), 60)
        self.assertTrue(any("truncated" in note.lower() for note in analysis.notes))


class FileAndMetadataTests(unittest.TestCase):
    def test_read_text_file_missing_raises_input_error(self) -> None:
        with self.assertRaises(InputError):
            read_text_file(FIXTURES / "does-not-exist.log")

    def test_load_metadata(self) -> None:
        device, notes = load_metadata(FIXTURES / "meta.json")
        self.assertIsNotNone(device)
        assert device is not None
        self.assertEqual(device.model, "EasyDroid Demo Virtual Device")
        self.assertEqual(device.api_level, 33)
        self.assertEqual(device.translation_layer, "libndk")
        self.assertEqual(device.app_version, "1.2.3-demo")
        self.assertEqual(len(notes), 1)
        self.assertIn("Synthetic capture", notes[0])

    def test_metadata_accepts_string_api_level_and_note_list(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "meta.json"
            path.write_text(
                '{"device": {"api_level": "33"}, "notes": ["one", "two"]}',
                encoding="utf-8",
            )
            device, notes = load_metadata(path)
        assert device is not None
        self.assertEqual(device.api_level, 33)
        self.assertEqual(notes, ["one", "two"])

    def test_invalid_metadata_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "meta.json"
            path.write_text("this is not json", encoding="utf-8")
            with self.assertRaises(InputError):
                load_metadata(path)

            path.write_text('{"device": {"api_level": -1}}', encoding="utf-8")
            with self.assertRaises(InputError):
                load_metadata(path)


if __name__ == "__main__":
    unittest.main()