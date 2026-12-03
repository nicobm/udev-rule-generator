"""Pruebas del archivo externo retenido por el usuario."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from udev_rule_generator.external import ExternalRules
from udev_rule_generator.presets import STEAM


class ExternalRulesTests(unittest.TestCase):
    def test_retains_the_archive_and_rule_names(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            store = ExternalRules(Path(directory))
            store.store(STEAM[0], b"PK\x03\x04zip", ("71-a.rules",))
            self.assertEqual(store.archive_bytes(STEAM[0]), b"PK\x03\x04zip")
            self.assertEqual(store.filenames(STEAM[0]), ["71-a.rules"])
            self.assertTrue(
                (Path(directory) / "external_rules.json").is_file()
            )

    def test_reloads_the_saved_state(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            first = ExternalRules(Path(directory))
            first.store(STEAM[0], b"zip", ("71-a.rules",))
            second = ExternalRules(Path(directory))
            self.assertEqual(second.archive_bytes(STEAM[0]), b"zip")
            self.assertEqual(second.filenames(STEAM[0]), ["71-a.rules"])

    def test_unknown_package_has_no_state(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            store = ExternalRules(Path(directory))
            self.assertIsNone(store.archive_bytes(STEAM[0]))
            self.assertIsNone(store.filenames(STEAM[0]))


if __name__ == "__main__":
    unittest.main()
