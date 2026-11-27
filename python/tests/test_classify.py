# SPDX-License-Identifier: MIT
# Copyright (c) 2026 EasyDroid contributors

"""Tests for the classification rule table and its priority order."""

import unittest

from easydroid_reports.classify import CATEGORIES, RULE_PRIORITY, SEVERITIES, classify
from easydroid_reports.models import CrashInfo, Device


def classify_text(text: str, device: Device = None):
    return classify(text, CrashInfo(kind="none", stack=[]), device)


class ClassificationTableTests(unittest.TestCase):
    def test_expected_categories(self) -> None:
        cases = [
            ("EGL_BAD_ALLOC in libEGL while creating context", "angle_renderer"),
            ("INSTALL_FAILED_NO_MATCHING_ABIS: Failed to extract native libraries", "abi_mismatch"),
            (
                "nativebridge: failed to load libhoudini.so\n"
                'java.lang.UnsatisfiedLinkError: dlopen failed: library "libdemo.so" not found',
                "translation_layer",
            ),
            ("java.io.IOException: No space left on device", "storage"),
            ("java.lang.SecurityException: Permission Denial: opening provider", "permission"),
            ("java.net.UnknownHostException: Unable to resolve host example.com", "network"),
            ("java.lang.OutOfMemoryError: Java heap space", "memory"),
            ("WHPX: failed to open partition, Hyper-V is not enabled", "qemu_whpx"),
            ("Build fingerprint mismatch: system image is for a different device", "system_image"),
        ]
        for text, expected in cases:
            with self.subTest(expected=expected):
                result = classify_text(text)
                self.assertEqual(result.category, expected)
                self.assertGreater(result.confidence, 0.0)
                self.assertIn(result.severity, SEVERITIES)
                self.assertGreaterEqual(len(result.signals), 1)
                self.assertGreaterEqual(len(result.suggestions), 1)

    def test_unknown_category(self) -> None:
        result = classify_text("Everything is fine.")
        self.assertEqual(result.category, "unknown")
        self.assertEqual(result.severity, "info")
        self.assertEqual(result.confidence, 0.0)
        self.assertEqual(len(result.signals), 1)
        self.assertEqual(result.signals[0].id, "classification-no-signature")

    def test_abi_priority_over_angle(self) -> None:
        text = (
            "INSTALL_FAILED_NO_MATCHING_ABIS: Failed to extract native libraries\n"
            "EGL_BAD_ALLOC in libEGL"
        )
        self.assertEqual(classify_text(text).category, "abi_mismatch")

    def test_translation_priority_over_angle(self) -> None:
        text = "EGL_BAD_ALLOC\nnativebridge: libhoudini.so failed to initialize"
        self.assertEqual(classify_text(text).category, "translation_layer")

    def test_graphics_fallback(self) -> None:
        result = classify_text("gralloc: failed to allocate a buffer")
        self.assertIn(result.category, ("graphics_other", "angle_renderer"))
        self.assertIn(result.severity, SEVERITIES)

    def test_all_rules_are_covered_by_categories(self) -> None:
        self.assertEqual(set(RULE_PRIORITY), set(CATEGORIES))
        self.assertEqual(RULE_PRIORITY[-1], "unknown")

    def test_result_contract(self) -> None:
        samples = [
            "EGL_BAD_ALLOC",
            "INSTALL_FAILED_NO_MATCHING_ABIS",
            "No space left on device",
            "UnknownHostException",
            "OutOfMemoryError",
            "",
        ]
        for text in samples:
            with self.subTest(text=text):
                result = classify_text(text)
                self.assertIn(result.category, CATEGORIES)
                self.assertIn(result.severity, SEVERITIES)
                self.assertGreaterEqual(result.confidence, 0.0)
                self.assertLessEqual(result.confidence, 1.0)
                self.assertTrue(result.summary)
                for signal in result.signals:
                    self.assertTrue(signal.id)
                    self.assertIsInstance(signal.evidence, str)
                    self.assertIsInstance(signal.detail, str)

    def test_device_metadata_is_accepted(self) -> None:
        device = Device(model="EasyDroid Demo", renderer="ANGLE (Vulkan)")
        result = classify_text("EGL_BAD_ALLOC", device)
        self.assertEqual(result.category, "angle_renderer")


if __name__ == "__main__":
    unittest.main()