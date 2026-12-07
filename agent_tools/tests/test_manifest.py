"""Pruebas del manifiesto Flatpak y de las fuentes de reglas externas."""

from __future__ import annotations

import json
import re
import unittest
from pathlib import Path

from core.presets import PRESETS

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = ROOT / "io.github.nicobm.UdevRuleGenerator.json"
_SHA256 = re.compile(r"^[0-9a-f]{64}$")


class FlatpakManifestTests(unittest.TestCase):
    def setUp(self) -> None:
        self.manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
        self.module = self.manifest["modules"][0]

    def test_gpu_node_is_not_exposed_to_the_sandbox(self) -> None:
        finish_args = self.manifest["finish-args"]
        self.assertNotIn("--device=dri", finish_args)
        self.assertNotIn("--device=all", finish_args)

    def test_host_spawn_permission_is_kept(self) -> None:
        # Needed by Host for udevadm, /sys and /proc reads and pkexec.
        self.assertIn("--talk-name=org.freedesktop.Flatpak", self.manifest["finish-args"])

    def test_network_is_disabled_for_the_whole_application(self) -> None:
        finish_args = self.manifest["finish-args"]
        self.assertIn("--unshare=network", finish_args)
        self.assertNotIn("--share=network", finish_args)

    def test_every_rule_zip_is_downloaded_by_the_manifest(self) -> None:
        file_sources = {
            source["url"]: source
            for source in self.module["sources"]
            if source.get("type") == "file"
        }
        for preset in PRESETS:
            with self.subTest(preset=preset.id):
                source = file_sources[preset.url]
                self.assertEqual(source["dest"], "preset-data")
                self.assertEqual(
                    source["dest-filename"], preset.zip_name
                )
                self.assertRegex(source["sha256"], _SHA256)

    def test_manifest_only_pins_the_three_rule_zips(self) -> None:
        file_sources = [
            source
            for source in self.module["sources"]
            if source.get("type") == "file"
        ]
        self.assertEqual(len(file_sources), len(PRESETS))

    def test_build_installs_the_downloaded_rules_as_package_data(self) -> None:
        commands = "\n".join(self.module["build-commands"])
        self.assertIn("preset-data", commands)
        self.assertIn(
            "/app/lib/udev-rule-generator/core/data/presets",
            commands,
        )


if __name__ == "__main__":
    unittest.main()
