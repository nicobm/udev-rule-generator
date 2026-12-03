"""Pruebas del núcleo: detección, agrupación y generación de reglas."""

from __future__ import annotations

import io
import tarfile
import tempfile
import unittest
import urllib.parse
import zipfile
from pathlib import Path
from unittest import mock

from udev_rule_generator.devices import (
    Joystick,
    _drop_jsless_duplicates,
    _is_joystick,
    is_auxiliary_input,
    joysticks_from_export_db,
    joysticks_from_proc,
    parse_export_db,
    parse_proc_blocks,
    parse_udev_properties,
)
from udev_rule_generator.host import HostError
from udev_rule_generator.installed import _parse_header
from udev_rule_generator.presets import (
    ALLOWED_HOSTS,
    GAME_DEVICES,
    JOYSTICK_BLACKLIST,
    PRESETS,
    STEAM,
    archive_matches_preset,
    build_preset_content,
    discover_archive,
    get_preset,
    matches_zip_name,
    preset_filenames,
    preset_files,
    presets_trigger,
    read_bundled_zip,
    select_presets,
    target_rule_name,
)
from udev_rule_generator.rules import (
    RuleAction,
    build_rule,
    rule_filename,
    validate_rule_filename,
)

FIXTURES = Path(__file__).parent / "fixtures"


class FakeHost:
    """Host mínimo para leer los fixtures sin tocar el sistema."""

    def __init__(self, proc_text: str = "") -> None:
        self.proc_text = proc_text

    def read_text(self, path: str) -> str:
        if path == "/proc/bus/input/devices":
            if not self.proc_text:
                raise HostError("sin proc")
            return self.proc_text
        raise HostError(f"archivo no disponible: {path}")

    def run(self, *args, **kwargs):
        raise HostError("comando no disponible")


def _device(
    *,
    name: str = "Test Pad",
    vendor_id: str = "045e",
    product_id: str = "0b12",
    bus: str = "usb",
    properties: dict[str, str] | None = None,
) -> Joystick:
    return Joystick(
        key="test-key",
        name=name,
        vendor="Test",
        model=name,
        vendor_id=vendor_id,
        product_id=product_id,
        serial="",
        bus=bus,
        devpaths=("/devices/test",),
        event_devices=("/dev/input/event30",),
        js_devices=("/dev/input/js0",),
        input_names=(name,),
        properties=properties or {},
    )


class DetectionTests(unittest.TestCase):
    def setUp(self) -> None:
        self.proc_text = (FIXTURES / "proc-bus-input-devices.txt").read_text(
            encoding="utf-8"
        )
        self.export_text = (FIXTURES / "udevadm-export-db.txt").read_text(
            encoding="utf-8"
        )

    def test_parse_export_db(self) -> None:
        records = parse_export_db(self.export_text)
        self.assertEqual(len(records), 5)
        self.assertTrue(any(props.get("ID_INPUT_JOYSTICK") == "1" for _, props in records))

    def test_parse_proc_blocks(self) -> None:
        blocks = parse_proc_blocks(self.proc_text)
        self.assertEqual(len(blocks), 3)
        xbox = next(block for block in blocks if "Xbox" in block.name)
        self.assertIn("js0", xbox.handlers)
        self.assertEqual(xbox.vendor_id, "045e")
        self.assertEqual(xbox.product_id, "0b12")

    def test_parse_udev_properties(self) -> None:
        properties = parse_udev_properties(
            "ID_INPUT_JOYSTICK=1\n"
            "TAGS=:uaccess:seat:\n"
            "NAME=Test Pad\n"
        )
        self.assertEqual(properties["ID_INPUT_JOYSTICK"], "1")
        self.assertIn("uaccess", properties["TAGS"].split(":"))

    def test_groups_event_and_js_by_physical_device(self) -> None:
        devices = joysticks_from_export_db(self.export_text, FakeHost(self.proc_text))
        self.assertEqual(len(devices), 2)
        xbox = next(device for device in devices if device.product_id == "0b12")
        self.assertEqual(xbox.display_name, "Microsoft Xbox Series S|X Controller")
        self.assertEqual(xbox.event_devices, ("/dev/input/event30",))
        self.assertEqual(xbox.js_devices, ("/dev/input/js0",))
        self.assertEqual(
            xbox.input_names, ("Microsoft Xbox Series S|X Controller",)
        )
        self.assertTrue(xbox.is_usb)
        self.assertEqual(xbox.identifier, "045e:0b12")

    def test_detects_bluetooth(self) -> None:
        devices = joysticks_from_export_db(self.export_text, FakeHost(self.proc_text))
        dualsense = next(device for device in devices if device.product_id == "0ce6")
        self.assertTrue(dualsense.is_bluetooth)
        self.assertEqual(dualsense.bus_label, "Bluetooth")

    def test_proc_fallback(self) -> None:
        devices = joysticks_from_proc(FakeHost(self.proc_text))
        self.assertEqual(len(devices), 2)
        self.assertTrue(all(device.js_devices for device in devices))


class DuplicateInterfaceTests(unittest.TestCase):
    def test_usb_parent_is_not_a_joystick_interface(self) -> None:
        self.assertFalse(
            _is_joystick(
                {
                    "SUBSYSTEM": "usb",
                    "DEVTYPE": "usb_device",
                    "ID_INPUT_JOYSTICK": "1",
                    "DEVNAME": "/dev/bus/usb/001/020",
                }
            )
        )

    def test_input_interface_is_a_joystick(self) -> None:
        self.assertTrue(
            _is_joystick(
                {
                    "SUBSYSTEM": "input",
                    "ID_INPUT": "1",
                    "ID_INPUT_JOYSTICK": "1",
                    "DEVNAME": "/dev/input/event23",
                }
            )
        )
        self.assertTrue(
            _is_joystick(
                {
                    "ID_INPUT": "1",
                    "ID_INPUT_JOYSTICK": "1",
                    "DEVNAME": "/dev/input/event30",
                }
            )
        )

    def test_drops_jsless_duplicate_of_same_controller(self) -> None:
        primary = _device(name="Switch Pro Controller")
        duplicate = _device(name="Switch Pro Controller")
        duplicate = Joystick(
            **{
                **duplicate.__dict__,
                "key": "duplicate-key",
                "js_devices": (),
                "event_devices": ("/dev/input/event31",),
            }
        )
        devices = _drop_jsless_duplicates([primary, duplicate])
        self.assertEqual(devices, [primary])


class AuxiliaryInputTests(unittest.TestCase):
    def test_motion_sensors_are_auxiliary(self) -> None:
        device = _device(name="Sony Motion Sensors")
        self.assertTrue(is_auxiliary_input(device))

    def test_sensor_property_is_auxiliary(self) -> None:
        device = _device(
            name="Generic HID",
            properties={"ID_INPUT_ACCELEROMETER": "1"},
        )
        self.assertTrue(is_auxiliary_input(device))

    def test_gamepad_is_not_auxiliary(self) -> None:
        self.assertFalse(is_auxiliary_input(_device(name="Xbox Controller")))


class RuleTests(unittest.TestCase):
    def test_filename_is_stable_and_prefixed(self) -> None:
        device = _device()
        self.assertEqual(
            rule_filename(device, RuleAction.ALLOW),
            "10-udev-rule-generator-gamepad-045e-0b12-test-pad.rules",
        )

    def test_allow_usb_rule(self) -> None:
        spec = build_rule(_device(), RuleAction.ALLOW)
        self.assertIn('SUBSYSTEM=="usb"', spec.content)
        self.assertIn('ENV{ID_INPUT_JOYSTICK}="1"', spec.content)
        self.assertIn('SUBSYSTEM=="hidraw"', spec.content)
        self.assertIn("TAG+=\"uaccess\"", spec.content)
        self.assertEqual(spec.trigger, "change")
        self.assertNotIn("VID/PID desconocido", spec.content)
        self.assertNotIn("# Nodos:", spec.content)
        self.assertNotIn("# Nodes:", spec.content)
        lines = spec.content.splitlines()
        self.assertTrue(
            lines[0].startswith("# Generado por udev-rule-generator ")
        )
        self.assertEqual(lines[1], "")
        self.assertEqual(lines[2], "# Dispositivo: Test Pad")
        self.assertNotIn("# Bus:", spec.content)
        self.assertNotIn("# Acción:", spec.content)
        self.assertNotIn("# Permisos", spec.content)

    def test_rule_without_ids_does_not_emit_empty_attrs(self) -> None:
        device = _device(vendor_id="", product_id="")
        spec = build_rule(device, RuleAction.ALLOW)
        self.assertNotIn('idVendor}==""', spec.content)
        self.assertNotIn('idProduct}==""', spec.content)

    def test_rejects_quotes_in_name(self) -> None:
        with self.assertRaises(ValueError):
            build_rule(_device(name='Bad " Pad'), RuleAction.ALLOW)

    def test_generated_rule_is_recognized_as_managed(self) -> None:
        spec = build_rule(_device(), RuleAction.ALLOW)
        parsed = _parse_header(spec.filename, spec.content)
        self.assertIsNotNone(parsed)
        self.assertEqual(parsed.kind, "generated")
        self.assertEqual(parsed.title, "Test Pad")

    def test_validate_rule_filename(self) -> None:
        validate_rule_filename("10-gamepad-045e-0b12-test.rules")
        for bad in ("../evil.rules", "gamepad.rules", "10-evil.txt", "10-a/b.rules"):
            with self.assertRaises(ValueError):
                validate_rule_filename(bad)


_STEAM_RULE = (
    'ACTION!="remove", SUBSYSTEM=="usb", '
    'ATTRS{idVendor}=="28de", MODE="0660", TAG+="uaccess"\n'
)


def _archive_bytes(files: dict[str, str]) -> bytes:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        for name, text in files.items():
            archive.writestr(name, text)
    return buffer.getvalue()


def _tar_gz_bytes(files: dict[str, str]) -> bytes:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        for name, text in files.items():
            data = text.encode("utf-8")
            info = tarfile.TarInfo(name)
            info.size = len(data)
            archive.addfile(info, io.BytesIO(data))
    return buffer.getvalue()


class PresetTests(unittest.TestCase):
    def test_presets_are_defined(self) -> None:
        self.assertEqual(len(STEAM), 1)
        self.assertEqual(len(GAME_DEVICES), 1)
        self.assertEqual(len(JOYSTICK_BLACKLIST), 1)
        self.assertEqual(len(PRESETS), 3)
        self.assertEqual({p.id for p in STEAM}, {"steam-devices"})
        self.assertEqual({p.id for p in GAME_DEVICES}, {"game-devices-udev"})
        self.assertEqual(
            PRESETS, STEAM + GAME_DEVICES + JOYSTICK_BLACKLIST
        )

    def test_preset_urls_are_allowed_https_sources(self) -> None:
        for preset in PRESETS:
            parsed = urllib.parse.urlparse(preset.url)
            self.assertEqual(parsed.scheme, "https")
            self.assertIn(parsed.hostname, ALLOWED_HOSTS)
            self.assertTrue(preset.zip_name.endswith(".zip"))

    def test_preset_content_has_upstream_source(self) -> None:
        steam = build_preset_content(
            get_preset("steam-devices"), _STEAM_RULE
        )
        gdu = build_preset_content(
            get_preset("game-devices-udev"), _STEAM_RULE
        )
        blacklist = build_preset_content(
            get_preset("joystick-blacklist"), _STEAM_RULE
        )
        self.assertIn("ValveSoftware/steam-devices", steam)
        self.assertIn("fabiscafe/game-devices-udev", gdu)
        self.assertIn("denilsonsa/udev-joystick-blacklist", blacklist)
        self.assertIn("Public domain", blacklist)
        self.assertIn(_STEAM_RULE.strip(), steam)

    def test_archive_filename_accepts_new_versions(self) -> None:
        steam = get_preset("steam-devices")
        for name in (
            "steam-devices-1.0.0.61.zip",
            "steam-devices-1.0.0.61.tar.gz",
            "steam-devices-master.zip",
            "steam-devices-2.0.zip",
            "v9.9.tar.gz",
            "1.2.zip",
        ):
            self.assertTrue(matches_zip_name(steam, name))
        self.assertFalse(
            matches_zip_name(steam, "game-devices-udev-1.2.zip")
        )
        self.assertFalse(matches_zip_name(steam, "steam-devices-1.2.txt"))

        gdu = get_preset("game-devices-udev")
        for name in (
            "game-devices-udev-main.zip",
            "game-devices-udev-main.tar.gz",
            "game-devices-udev-1.1.zip",
            "game-devices-udev-1.2.tar.gz",
            "2.0.zip",
        ):
            self.assertTrue(matches_zip_name(gdu, name))
        self.assertFalse(
            matches_zip_name(gdu, "steam-devices-1.2.zip")
        )

        blacklist = get_preset("joystick-blacklist")
        for name in (
            "udev-joystick-blacklist-master.zip",
            "udev-joystick-blacklist-1c5c9cc.zip",
            "udev-joystick-blacklist-2.0.tar.gz",
        ):
            self.assertTrue(matches_zip_name(blacklist, name))
        self.assertFalse(
            matches_zip_name(blacklist, "game-devices-udev-1.2.zip")
        )

    def test_archive_content_identifies_the_package(self) -> None:
        steam = get_preset("steam-devices")
        gdu = get_preset("game-devices-udev")
        blacklist = get_preset("joystick-blacklist")

        steam_data = _archive_bytes(
            {"steam-devices-9.9/60-steam-input.rules": _STEAM_RULE}
        )
        self.assertTrue(archive_matches_preset(steam_data, steam))
        self.assertFalse(archive_matches_preset(steam_data, gdu))

        gdu_data = _archive_bytes(
            {"game-devices-udev-1.2/src/8bitdo-gdu.rules": _STEAM_RULE}
        )
        self.assertTrue(archive_matches_preset(gdu_data, gdu))
        self.assertFalse(archive_matches_preset(gdu_data, steam))

        flat_data = _archive_bytes({"8bitdo-gdu.rules": _STEAM_RULE})
        self.assertTrue(archive_matches_preset(flat_data, gdu))

        blacklist_data = _tar_gz_bytes(
            {"51-these-are-not-joysticks.rules": _STEAM_RULE}
        )
        self.assertTrue(
            archive_matches_preset(blacklist_data, blacklist)
        )
        self.assertFalse(
            archive_matches_preset(blacklist_data, steam)
        )

    def test_target_names_use_the_package_prefix(self) -> None:
        self.assertEqual(
            target_rule_name(
                get_preset("steam-devices"),
                "steam-devices-master/60-steam-input.rules",
            ),
            "71-steam-input.rules",
        )
        self.assertEqual(
            target_rule_name(
                get_preset("game-devices-udev"),
                "game-devices-udev/src/8bitdo-gdu.rules",
            ),
            "71-8bitdo-gdu.rules",
        )
        self.assertEqual(
            target_rule_name(
                get_preset("joystick-blacklist"),
                "repo/after_kernel_4_9/51-these-are-not-joysticks.rules",
            ),
            "65-these-are-not-joysticks.rules",
        )

    def test_discover_archive_finds_every_rule(self) -> None:
        preset = get_preset("steam-devices")
        data = _archive_bytes(
            {
                "steam-devices-master/60-steam-input.rules": _STEAM_RULE,
                "steam-devices-master/60-steam-vr.rules": _STEAM_RULE,
                "steam-devices-master/README.md": "docs\n",
            }
        )
        discovery = discover_archive(data, preset)
        self.assertEqual(
            set(discovery.files),
            {"71-steam-input.rules", "71-steam-vr.rules"},
        )
        self.assertEqual(discovery.skipped, ())
        for content in discovery.files.values():
            self.assertIn("udev-rule-generator", content)
            self.assertIn(_STEAM_RULE.strip(), content)

    def test_discover_tar_gz_finds_every_rule(self) -> None:
        preset = get_preset("steam-devices")
        data = _tar_gz_bytes(
            {
                "steam-devices-1.0.0.61/60-steam-input.rules": _STEAM_RULE,
                "steam-devices-1.0.0.61/README.md": "docs\n",
            }
        )
        discovery = discover_archive(data, preset)
        self.assertEqual(
            set(discovery.files), {"71-steam-input.rules"}
        )
        self.assertIn(
            _STEAM_RULE.strip(),
            discovery.files["71-steam-input.rules"],
        )

    def test_discover_archive_skips_executable_rules(self) -> None:
        payload = 'KERNEL=="input*", RUN+="/bin/sh -c whoami"\n'
        preset = get_preset("joystick-blacklist")
        data = _archive_bytes(
            {
                "repo/51-these-are-not-joysticks-rm.rules": payload,
                "repo/after_kernel_4_9/51-these-are-not-joysticks.rules": (
                    _STEAM_RULE
                ),
            }
        )
        discovery = discover_archive(data, preset)
        self.assertEqual(
            set(discovery.files), {"65-these-are-not-joysticks.rules"}
        )
        self.assertTrue(
            any("-rm" in source for source, _reason in discovery.skipped)
        )

    def test_discover_archive_prefers_the_deepest_duplicate(self) -> None:
        preset = get_preset("joystick-blacklist")
        data = _archive_bytes(
            {
                "repo/51-these-are-not-joysticks.rules": (
                    "# shallow\n" + _STEAM_RULE
                ),
                "repo/after_kernel_4_9/51-these-are-not-joysticks.rules": (
                    "# deep\n" + _STEAM_RULE
                ),
            }
        )
        discovery = discover_archive(data, preset)
        content = discovery.files["65-these-are-not-joysticks.rules"]
        self.assertIn("# deep", content)
        self.assertNotIn("# shallow", content)
        self.assertTrue(discovery.skipped)

    def test_discover_archive_requires_rules(self) -> None:
        preset = get_preset("steam-devices")
        with self.assertRaises(ValueError):
            discover_archive(_archive_bytes({"README.md": "docs\n"}), preset)
        with self.assertRaises(ValueError):
            discover_archive(b"not a zip", preset)

    def test_preset_files_use_the_given_zip(self) -> None:
        data = _archive_bytes(
            {
                "steam-devices-master/60-steam-input.rules": _STEAM_RULE,
                "steam-devices-master/60-steam-vr.rules": _STEAM_RULE,
            }
        )
        files = preset_files(STEAM, archives={STEAM[0].id: data})
        self.assertEqual(
            set(files), {"71-steam-input.rules", "71-steam-vr.rules"}
        )
        for content in files.values():
            self.assertIn("udev-rule-generator", content)
            self.assertIn(_STEAM_RULE.strip(), content)

    def test_preset_filenames_use_the_given_zip(self) -> None:
        data = _archive_bytes(
            {"repo/src/8bitdo-gdu.rules": _STEAM_RULE}
        )
        names = preset_filenames(
            GAME_DEVICES, archives={GAME_DEVICES[0].id: data}
        )
        self.assertEqual(names, {"71-8bitdo-gdu.rules"})
        for filename in names:
            validate_rule_filename(filename)

    def test_missing_bundled_zip_is_reported(self) -> None:
        preset = get_preset("steam-devices")
        with tempfile.TemporaryDirectory() as directory:
            with mock.patch(
                "udev_rule_generator.presets._preset_dir",
                return_value=Path(directory),
            ):
                with self.assertRaises(OSError) as context:
                    read_bundled_zip(preset)
        self.assertIn(preset.zip_name, str(context.exception))

    def test_presets_use_expected_trigger(self) -> None:
        self.assertEqual(presets_trigger(STEAM), "change")
        self.assertEqual(presets_trigger(GAME_DEVICES), "add")
        self.assertEqual(presets_trigger(JOYSTICK_BLACKLIST), "change")
        self.assertEqual(presets_trigger(PRESETS), "add")

    def test_select_presets(self) -> None:
        self.assertEqual(
            {p.id for p in select_presets("steam")},
            {"steam-devices"},
        )
        self.assertEqual(
            {p.id for p in select_presets("game-devices-udev")},
            {p.id for p in GAME_DEVICES},
        )
        self.assertEqual(
            {p.id for p in select_presets("udev-joystick-blacklist")},
            {p.id for p in JOYSTICK_BLACKLIST},
        )
        self.assertEqual(
            {p.id for p in select_presets("all")},
            {p.id for p in PRESETS},
        )
        with self.assertRaises(ValueError):
            select_presets("steam-vr")
        with self.assertRaises(ValueError):
            select_presets("8bitdo")


if __name__ == "__main__":
    unittest.main()
