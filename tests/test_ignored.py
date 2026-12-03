"""Pruebas de la sección Ignorados: clasificación, HID y persistencia."""

from __future__ import annotations

import shutil
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from udev_rule_generator import privileged
from udev_rule_generator.devices import (
    Joystick,
    hid_devices_from_export_db,
)
from udev_rule_generator.host import CommandResult
from udev_rule_generator.known import KnownDevice, KnownDevices
from udev_rule_generator.privileged import (
    HidBindingChange,
    UsbRebind,
    _helper_arguments,
    _helper_source,
    apply_rule_changes,
    usb_rebinds_for_compaction,
)
from udev_rule_generator.userconfig import device_identity


def _device(
    *,
    name: str = "ASRock LED Controller",
    vendor_id: str = "26ce",
    product_id: str = "01a2",
    serial: str = "A02019100900",
    js: bool = True,
    properties: dict[str, str] | None = None,
) -> Joystick:
    return Joystick(
        key="test-key",
        name=name,
        vendor="ASRock",
        model="LED Controller",
        vendor_id=vendor_id,
        product_id=product_id,
        serial=serial,
        bus="usb",
        devpaths=("/devices/test",),
        event_devices=("/dev/input/event10",),
        js_devices=("/dev/input/js0",) if js else (),
        input_names=(name,),
        properties=(
            {"ID_BUS": "usb", "ID_MODEL": "LED_Controller"}
            if properties is None
            else properties
        ),
    )


class IgnorableTests(unittest.TestCase):
    def test_js_without_joystick_property_is_ignorable(self) -> None:
        self.assertTrue(_device().is_ignorable)

    def test_real_joystick_is_not_ignorable(self) -> None:
        device = _device(
            properties={
                "ID_BUS": "usb",
                "ID_INPUT_JOYSTICK": "1",
            }
        )
        self.assertFalse(device.is_ignorable)

    def test_device_without_js_is_not_ignorable(self) -> None:
        self.assertFalse(_device(js=False).is_ignorable)

    def test_device_without_udev_properties_is_not_ignorable(self) -> None:
        self.assertFalse(_device(properties={}).is_ignorable)


class HidExportTests(unittest.TestCase):
    def test_parses_bound_and_unbound_hid_devices(self) -> None:
        export = """
P: /devices/pci0000:00/0000:00:14.0/usb1/1-13/1-13:1.0/0003:26CE:01A2.0006
M: 0003:26CE:01A2.0006
U: hid
E: DEVPATH=/devices/pci0000:00/0000:00:14.0/usb1/1-13/1-13:1.0/0003:26CE:01A2.0006
E: DRIVER=hid-generic
E: HID_ID=0003:000026CE:000001A2
E: HID_NAME=ASRock LED Controller
E: SUBSYSTEM=hid

P: /devices/pci0000:00/0000:00:14.0/usb1/1-14/1-14:1.0/0003:1234:5678.0001
U: hid
E: DEVPATH=/devices/pci0000:00/0000:00:14.0/usb1/1-14/1-14:1.0/0003:1234:5678.0001
E: HID_ID=0003:00001234:00005678
E: HID_NAME=Test HID
E: SUBSYSTEM=hid
""".strip()
        devices = hid_devices_from_export_db(export)
        self.assertEqual(len(devices), 2)
        asrock = next(d for d in devices if d.identifier == "26ce:01a2")
        self.assertEqual(asrock.sysname, "0003:26CE:01A2.0006")
        self.assertEqual(asrock.driver, "hid-generic")
        self.assertTrue(asrock.bound)
        test = next(d for d in devices if d.identifier == "1234:5678")
        self.assertEqual(test.driver, "")
        self.assertFalse(test.bound)


class KnownIgnoredTests(unittest.TestCase):
    def test_ignored_record_round_trips(self) -> None:
        device = _device()
        record = KnownDevice.from_ignored(
            device,
            driver="hid-generic",
        )
        self.assertTrue(record.ignorable)
        self.assertTrue(record.ignored)
        self.assertEqual(record.hid_driver, "hid-generic")
        restored = KnownDevice.from_dict(record.to_dict())
        self.assertEqual(restored.id, record.id)
        self.assertTrue(restored.ignorable)
        self.assertTrue(restored.ignored)
        self.assertEqual(restored.hid_driver, "hid-generic")

    def test_store_persists_ignored_state(self) -> None:
        device = _device()
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "devices.json"
            store = KnownDevices(path)
            record = store.set_ignored(
                "26ce|01a2|ASRock LED Controller|A02019100900",
                True,
                device=device,
                driver="hid-generic",
            )
            self.assertIsNotNone(record)
            reloaded = KnownDevices(path)
            saved = reloaded.get(
                "26ce|01a2|ASRock LED Controller|A02019100900"
            )
            self.assertIsNotNone(saved)
            assert saved is not None
            self.assertTrue(saved.ignored)
            self.assertTrue(saved.ignorable)

            updated = reloaded.set_ignored(
                saved.id,
                False,
                device=device,
                driver="hid-generic",
            )
            self.assertIsNotNone(updated)
            assert updated is not None
            self.assertFalse(updated.ignored)
            self.assertTrue(updated.ignorable)


class HidScriptTests(unittest.TestCase):
    def test_unbind_uses_current_driver(self) -> None:
        arguments = _helper_arguments(
            "/etc/udev/rules.d",
            "change",
            Path("/tmp/stage"),
            {},
            [],
            [HidBindingChange("26ce", "01a2", bound=False)],
            [],
        )
        self.assertEqual(
            arguments[2:],
            ["hid-unbind", "26CE", "01A2"],
        )
        source = _helper_source()
        self.assertIn('/sys/bus/hid/devices/*"$vendor":"$product"*', source)
        self.assertIn('readlink -f "$dev/driver"', source)

    def test_bind_uses_stored_driver(self) -> None:
        arguments = _helper_arguments(
            "/etc/udev/rules.d",
            "change",
            Path("/tmp/stage"),
            {},
            [],
            [
                HidBindingChange(
                    "26ce",
                    "01a2",
                    bound=True,
                    driver="hid-generic",
                )
            ],
            [],
        )
        self.assertEqual(
            arguments[2:],
            ["hid-bind", "26CE", "01A2", "hid-generic"],
        )
        self.assertIn("/bind", _helper_source())

    def test_invalid_values_are_rejected(self) -> None:
        with self.assertRaises(ValueError):
            _helper_arguments(
                "/etc/udev/rules.d",
                "change",
                Path("/tmp/stage"),
                {},
                [],
                [HidBindingChange("../etc", "01a2", bound=False)],
                [],
            )
        with self.assertRaises(ValueError):
            _helper_arguments(
                "/etc/udev/rules.d",
                "change",
                Path("/tmp/stage"),
                {},
                [],
                [
                    HidBindingChange(
                        "26ce",
                        "01a2",
                        bound=True,
                        driver="hid-generic; rm -rf /",
                    )
                ],
                [],
            )


def _usb_device(
    *,
    name: str,
    js_node: str,
    driver: str = "xpad",
    interface: str = "1-7:1.0",
    serial: str = "USB1",
) -> Joystick:
    return Joystick(
        key=name,
        name=name,
        vendor="Test",
        model=name,
        vendor_id="045e",
        product_id="0b12",
        serial=serial,
        bus="usb",
        devpaths=(
            f"/devices/pci0000:00/0000:00:14.0/usb1/1-7/{interface}"
            f"/input/input24/{js_node}",
        ),
        event_devices=("/dev/input/event20",),
        js_devices=(f"/dev/input/{js_node}",),
        input_names=(name,),
        properties={"ID_BUS": "usb", "ID_USB_DRIVER": driver},
    )


class UsbRebindTests(unittest.TestCase):
    def test_compaction_rebinds_controller_with_gap(self) -> None:
        xbox = _usb_device(name="Xbox", js_node="js1")
        rebinds = usb_rebinds_for_compaction([xbox], set())
        self.assertEqual(
            rebinds,
            [UsbRebind(driver="xpad", interface="1-7:1.0")],
        )

    def test_compaction_skips_controller_already_in_place(self) -> None:
        xbox = _usb_device(name="Xbox", js_node="js0")
        self.assertEqual(usb_rebinds_for_compaction([xbox], set()), [])

    def test_compaction_skips_ignored_device(self) -> None:
        xbox = _usb_device(name="Xbox", js_node="js1")
        self.assertEqual(
            usb_rebinds_for_compaction(
                [xbox],
                {device_identity(xbox)},
            ),
            [],
        )

    def test_compaction_orders_multiple_controllers(self) -> None:
        first = _usb_device(
            name="First",
            js_node="js1",
            interface="1-7:1.0",
            serial="A",
        )
        second = _usb_device(
            name="Second",
            js_node="js2",
            interface="1-8:1.0",
            serial="B",
        )
        rebinds = usb_rebinds_for_compaction([second, first], set())
        self.assertEqual(
            rebinds,
            [
                UsbRebind(driver="xpad", interface="1-7:1.0"),
                UsbRebind(driver="xpad", interface="1-8:1.0"),
            ],
        )

    def test_skips_non_usb_controller(self) -> None:
        xbox = _usb_device(name="Xbox", js_node="js1", driver="")
        self.assertEqual(usb_rebinds_for_compaction([xbox], set()), [])

    def test_usb_rebind_arguments_and_validation(self) -> None:
        arguments = _helper_arguments(
            "/etc/udev/rules.d",
            "change",
            Path("/tmp/stage"),
            {},
            [],
            [],
            [UsbRebind("xpad", "1-7:1.0")],
        )
        self.assertEqual(
            arguments[2:],
            ["usb-rebind", "xpad", "1-7:1.0"],
        )
        source = _helper_source()
        self.assertIn("/sys/bus/usb/drivers/$driver/unbind", source)
        self.assertIn("/sys/bus/usb/drivers/$driver/bind", source)
        with self.assertRaises(ValueError):
            _helper_arguments(
                "/etc/udev/rules.d",
                "change",
                Path("/tmp/stage"),
                {},
                [],
                [],
                [UsbRebind("xpad; rm -rf /", "1-7:1.0")],
            )
        with self.assertRaises(ValueError):
            _helper_arguments(
                "/etc/udev/rules.d",
                "change",
                Path("/tmp/stage"),
                {},
                [],
                [],
                [UsbRebind("xpad", "../1-7:1.0")],
            )


class FakePkexecHost:
    in_flatpak = False

    def __init__(self) -> None:
        self.argv: list[str] = []
        self.stage: Path | None = None

    def which(self, program: str) -> str | None:
        if program == "pkexec":
            return "/usr/bin/pkexec"
        if program == "udevadm":
            return "/usr/bin/udevadm"
        return None

    def run(self, argv, **_kwargs):
        self.argv = list(argv)
        return CommandResult(
            argv=tuple(argv),
            returncode=0,
            stdout="",
            stderr="",
        )

    def stage_files(self, files):
        directory = Path(tempfile.mkdtemp(prefix="udev-rule-generator-test."))
        for name, content in files.items():
            (directory / name).write_text(content, encoding="utf-8")
        self.stage = directory
        return directory

    def make_executable(self, path: Path) -> None:
        path.chmod(0o755)

    def cleanup_stage(self, directory: Path) -> None:
        shutil.rmtree(directory, ignore_errors=True)


class PrivilegedIntegrationTests(unittest.TestCase):
    def test_hid_only_changes_reach_the_pkexec_helper(self) -> None:
        host = FakePkexecHost()
        with mock.patch.object(
            privileged.os, "geteuid", return_value=1000
        ):
            result = apply_rule_changes(
                host,
                {},
                [],
                hid_changes=[
                    HidBindingChange("26ce", "01a2", bound=False)
                ],
            )
        self.assertTrue(result.used_pkexec)
        self.assertTrue(host.argv)
        self.assertEqual(Path(host.argv[1]).name, "privileged-helper")
        index = host.argv.index("hid-unbind")
        self.assertEqual(host.argv[index + 1 : index + 3], ["26CE", "01A2"])

    def test_usb_rebinds_reach_the_pkexec_helper(self) -> None:
        host = FakePkexecHost()
        with mock.patch.object(
            privileged.os, "geteuid", return_value=1000
        ):
            result = apply_rule_changes(
                host,
                {},
                [],
                usb_rebinds=[UsbRebind("xpad", "1-7:1.0")],
            )
        self.assertTrue(result.used_pkexec)
        index = host.argv.index("usb-rebind")
        self.assertEqual(
            host.argv[index + 1 : index + 3],
            ["xpad", "1-7:1.0"],
        )


if __name__ == "__main__":
    unittest.main()
