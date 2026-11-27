# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors

"""Tests for the best-effort redaction pass."""

import unittest

from easydroid_reports.redact import (
    REDACTION_KINDS,
    ordered_kinds,
    redact_object,
    redact_text,
)


class RedactTextTests(unittest.TestCase):
    def assert_kind(self, text: str, kind: str, marker: str) -> None:
        redacted, counts = redact_text(text)
        self.assertIn(marker, redacted)
        self.assertEqual(counts.get(kind), 1, counts)

    def test_email(self) -> None:
        self.assert_kind("Contact demo@example.com for details", "email", "[redacted-email]")

    def test_windows_user_path(self) -> None:
        redacted, counts = redact_text(r"Workspace: C:\Users\demo\Desktop\easydroid-demo")
        self.assertIn(r"C:\Users\<redacted-user>\Desktop\easydroid-demo", redacted)
        self.assertEqual(counts["windows_path"], 1)

    def test_posix_home_paths(self) -> None:
        for text in ("at /home/demo/project/app.log", "at /Users/demo/project/app.log"):
            redacted, counts = redact_text(text)
            self.assertIn("<redacted-user>/project/app.log", redacted)
            self.assertEqual(counts["home_path"], 1)

    def test_android_serial(self) -> None:
        self.assert_kind("ro.serialno=R58M12345ABC", "android_serial", "[redacted-serial]")

    def test_ipv4_with_trailing_sentence_period(self) -> None:
        redacted, counts = redact_text("Host address: 192.0.2.10.")
        self.assertIn("Host address: [redacted-ip].", redacted)
        self.assertEqual(counts["ipv4"], 1)

    def test_ipv4_without_punctuation(self) -> None:
        self.assert_kind("Listening on 127.0.0.1", "ipv4", "[redacted-ip]")

    def test_invalid_ipv4_is_not_redacted(self) -> None:
        redacted, counts = redact_text("version 999.999.999.999")
        self.assertEqual(redacted, "version 999.999.999.999")
        self.assertEqual(counts["ipv4"], 0)

    def test_jwt(self) -> None:
        token = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJkZW1vIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c"
        self.assert_kind("token=" + token, "jwt", "[redacted-jwt]")

    def test_labelled_phone(self) -> None:
        redacted, counts = redact_text("phone: +1 (555) 123-4567")
        self.assertIn("[redacted-phone]", redacted)
        self.assertGreaterEqual(counts["phone"], 1)
        self.assertNotIn("555", redacted)

    def test_national_phone_format(self) -> None:
        redacted, counts = redact_text("call (555) 123-4567 now")
        self.assertIn("[redacted-phone]", redacted)
        self.assertGreaterEqual(counts["phone"], 1)

    def test_benign_text_is_unchanged(self) -> None:
        text = "ActivityManager: start proc com.example.demo for activity"
        redacted, counts = redact_text(text)
        self.assertEqual(redacted, text)
        self.assertEqual(sum(counts.values()), 0)


class RedactObjectTests(unittest.TestCase):
    def test_nested_values_and_keys(self) -> None:
        document = {
            "email": "demo@example.com",
            "nested": ["C:\\Users\\demo\\app", "plain"],
            "count": 3,
        }
        redacted, counts = redact_object(document)
        self.assertEqual(redacted["email"], "[redacted-email]")
        self.assertEqual(redacted["nested"][1], "plain")
        self.assertIn("<redacted-user>", redacted["nested"][0])
        self.assertEqual(redacted["count"], 3)
        self.assertEqual(ordered_kinds(counts), ["email", "windows_path"])
        self.assertEqual(sum(counts.values()), 2)

    def test_ordered_kinds_is_stable(self) -> None:
        _, counts = redact_text(
            "demo@example.com 192.0.2.10 ro.serialno=R58M12345ABC"
        )
        self.assertEqual(
            ordered_kinds(counts), ["email", "android_serial", "ipv4"]
        )
        self.assertEqual(
            [kind for kind in REDACTION_KINDS if counts.get(kind)],
            ordered_kinds(counts),
        )


if __name__ == "__main__":
    unittest.main()