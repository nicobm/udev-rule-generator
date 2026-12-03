"""Pruebas del manejo de fallos al instalar las reglas externas."""

from __future__ import annotations

import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

from gui.device_manager import DeviceManager, _PresetError, _link_markup
from gi.repository import Gtk
from udev_rule_generator import i18n
from udev_rule_generator.presets import (
    GAME_DEVICES,
    JOYSTICK_BLACKLIST,
    STEAM,
)


class _Pending:
    """Estado mínimo que usa ``_discard_pending_presets``."""

    def __init__(
        self,
        steam: bool | None = None,
        gdu: bool | None = None,
        blacklist: bool | None = None,
    ) -> None:
        self._pending_steam = steam
        self._pending_gdu = gdu
        self._pending_blacklist = blacklist


class DiscardPendingPresetsTests(unittest.TestCase):
    def test_discards_only_the_failed_group(self) -> None:
        state = _Pending(steam=True, gdu=True)
        reverted = DeviceManager._discard_pending_presets(state, STEAM)
        self.assertEqual(reverted, (STEAM,))
        self.assertIsNone(state._pending_steam)
        self.assertTrue(state._pending_gdu)

    def test_discards_every_group_on_apply_failure(self) -> None:
        state = _Pending(steam=True, gdu=False, blacklist=True)
        reverted = DeviceManager._discard_pending_presets(state)
        self.assertEqual(reverted, (STEAM, GAME_DEVICES, JOYSTICK_BLACKLIST))
        self.assertIsNone(state._pending_steam)
        self.assertIsNone(state._pending_gdu)
        self.assertIsNone(state._pending_blacklist)

    def test_groups_without_changes_are_not_reported(self) -> None:
        state = _Pending()
        self.assertEqual(DeviceManager._discard_pending_presets(state), ())

    def test_preset_group_name(self) -> None:
        self.assertEqual(
            DeviceManager._preset_group_name(STEAM), "steam-devices"
        )
        self.assertEqual(
            DeviceManager._preset_group_name(GAME_DEVICES),
            "game-devices-udev",
        )
        self.assertEqual(
            DeviceManager._preset_group_name(JOYSTICK_BLACKLIST),
            "udev-joystick-blacklist",
        )


class PresetErrorTests(unittest.TestCase):
    def test_keeps_the_failed_group(self) -> None:
        error = _PresetError(STEAM, "no such file")
        self.assertIs(error.presets, STEAM)
        self.assertEqual(str(error), "no such file")


class _ManagerStub:
    """Enlaza los manejadores reales a un objeto sin GTK."""

    _discard_pending_presets = DeviceManager._discard_pending_presets
    _preset_group_name = staticmethod(DeviceManager._preset_group_name)

    def __init__(self) -> None:
        self._pending_steam: bool | None = True
        self._pending_gdu: bool | None = None
        self._pending_blacklist: bool | None = None
        self.calls: list[tuple] = []

    def _set_busy(self, busy: bool) -> None:
        self.calls.append(("busy", busy))

    def reload(self) -> None:
        self.calls.append(("reload",))

    def _update_preset_switches(self) -> None:
        self.calls.append(("switches",))

    def _show_error(self, heading: str, body: str) -> None:
        self.calls.append(("error", heading, body))

    def errors(self) -> list[tuple]:
        return [call for call in self.calls if call[0] == "error"]


class PresetFailureHandlerTests(unittest.TestCase):
    def test_preset_failure_turns_the_switch_off_and_warns(self) -> None:
        manager = _ManagerStub()
        self.assertFalse(
            DeviceManager._preset_failed(manager, STEAM, "archivo faltante")
        )
        self.assertIsNone(manager._pending_steam)
        self.assertIn(("reload",), manager.calls)
        self.assertIn(("switches",), manager.calls)
        heading, body = manager.errors()[0][1:]
        self.assertIn("las reglas", heading)
        self.assertIn("steam-devices", body)
        self.assertIn("archivo faltante", body)

    def test_apply_failure_reverts_every_external_switch(self) -> None:
        manager = _ManagerStub()
        manager._pending_steam = True
        manager._pending_gdu = True
        self.assertFalse(DeviceManager._apply_failed(manager, "polkit"))
        self.assertIsNone(manager._pending_steam)
        self.assertIsNone(manager._pending_gdu)
        heading, body = manager.errors()[0][1:]
        self.assertIn("aplicar los cambios", heading)
        self.assertIn("reglas externas", body)
        self.assertIn("polkit", body)

    def test_apply_failure_without_presets_keeps_the_raw_message(self) -> None:
        manager = _ManagerStub()
        manager._pending_steam = None
        self.assertFalse(DeviceManager._apply_failed(manager, "otro error"))
        heading, body = manager.errors()[0][1:]
        self.assertIn("aplicar los cambios", heading)
        self.assertEqual(body, "otro error")

    def test_preset_failure_points_to_the_bundled_rules(self) -> None:
        manager = _ManagerStub()
        self.assertFalse(
            DeviceManager._preset_failed(manager, STEAM, "archivo faltante")
        )
        heading, body = manager.errors()[0][1:]
        self.assertIn("instalar las reglas", heading)
        self.assertIn("incluidas en la aplicación", body)
        self.assertIn("archivo faltante", body)


class SubtitleLinkTests(unittest.TestCase):
    def test_url_becomes_a_pango_link(self) -> None:
        markup = _link_markup("https://example.com/a?b=1&c=2")
        self.assertEqual(
            markup,
            '<a href="https://example.com/a?b=1&amp;c=2">'
            "https://example.com/a?b=1&amp;c=2</a>",
        )
        Gtk.Label().set_markup(markup)

    def test_subtitle_markup_is_valid(self) -> None:
        subtitle = i18n.tr(
            "Añade las reglas udev de Valve para usar Steam Input y "
            "SteamVR. · {url} (MIT)",
            url=_link_markup("https://github.com/ValveSoftware/steam-devices"),
        )
        self.assertIn('<a href="https://github.com/', subtitle)
        label = Gtk.Label()
        label.set_markup(subtitle)
        self.assertIn("https://github.com/", label.get_text())


class PresetErrorMessageTests(unittest.TestCase):
    def test_bundled_rule_failure_message_is_translated(self) -> None:
        text = (
            "No se pudieron leer las reglas de {name} incluidas en la "
            "aplicación, así que el interruptor volvió a su estado anterior "
            "y no se modificó el sistema.\n\nDetalle: {error}"
        )
        with mock.patch.object(i18n, "LANGUAGE", "en"):
            translated = i18n.tr(text, name="steam-devices", error="boom")
        self.assertIn(
            "steam-devices rules bundled with the application", translated
        )
        self.assertIn("Details: boom", translated)


class _CollectStub:
    """Estado mínimo para preparar paquetes sin GTK ni disco."""

    _preset_archives = DeviceManager._preset_archives
    _preset_names = DeviceManager._preset_names

    def __init__(self) -> None:
        self.external = mock.Mock()
        self.external.archive_bytes.return_value = None
        self.external.filenames.return_value = None


class PresetZipChoiceTests(unittest.TestCase):
    def test_a_zip_from_another_package_is_rejected(self) -> None:
        manager = _ManagerStub()
        manager._busy = False

        DeviceManager.install_preset_zip(
            manager, STEAM, "/tmp/udev-joystick-blacklist-1c5c9cc.zip"
        )

        heading, body = manager.errors()[0][1:]
        self.assertIn("no corresponde", heading)
        self.assertIn("pertenece a otro paquete", body)
        self.assertIn("steam-devices", body)


class PresetZipInstallTests(unittest.TestCase):
    def test_replacing_a_package_removes_the_old_rule_names(self) -> None:
        rule = 'KERNEL=="input*", MODE="0660", TAG+="uaccess"\n'
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "steam-devices-1.1.zip"
            with zipfile.ZipFile(path, "w") as archive:
                archive.writestr("steam/60-steam-input.rules", rule)
            stub = mock.Mock()
            stub._preset_names.return_value = {"71-old.rules"}
            with (
                mock.patch("gui.device_manager.apply_rule_changes") as apply,
                mock.patch(
                    "gui.device_manager.GLib.idle_add", return_value=False
                ),
            ):
                DeviceManager._install_preset_zip_worker(
                    stub, STEAM, str(path)
                )
        self.assertEqual(
            set(apply.call_args.args[1]), {"71-steam-input.rules"}
        )
        self.assertEqual(apply.call_args.args[2], ["71-old.rules"])
        stub.external.store.assert_called_once()


class PresetChangePlanTests(unittest.TestCase):
    def test_disabling_uses_the_known_rule_names(self) -> None:
        stub = _CollectStub()
        stub.external.filenames.return_value = [
            "71-steam-input.rules",
            "71-steam-vr.rules",
        ]
        with mock.patch(
            "gui.device_manager.preset_files"
        ) as prepare:
            install, removed, trigger = DeviceManager._collect_preset_changes(
                stub, ((STEAM, False),)
            )
        prepare.assert_not_called()
        self.assertEqual(install, {})
        self.assertEqual(
            set(removed),
            {"71-steam-input.rules", "71-steam-vr.rules"},
        )
        self.assertFalse(trigger)

    def test_enabling_uses_the_bundled_zip(self) -> None:
        files = {
            "71-steam-input.rules": "x",
            "71-steam-vr.rules": "y",
        }
        with mock.patch(
            "gui.device_manager.preset_files", return_value=files
        ) as prepare:
            install, removed, trigger = DeviceManager._collect_preset_changes(
                _CollectStub(), ((STEAM, True),)
            )
        prepare.assert_called_once_with(STEAM, archives={})
        self.assertEqual(install, files)
        self.assertEqual(removed, [])
        self.assertFalse(trigger)

    def test_game_devices_enabling_asks_for_usb_reauth(self) -> None:
        files = {"71-8bitdo-gdu.rules": "x"}
        with mock.patch(
            "gui.device_manager.preset_files", return_value=files
        ):
            _, _, trigger = DeviceManager._collect_preset_changes(
                _CollectStub(), ((GAME_DEVICES, True),)
            )
        self.assertTrue(trigger)

    def test_missing_zip_is_reported_for_that_group(self) -> None:
        with mock.patch(
            "gui.device_manager.preset_files",
            side_effect=OSError("archivo faltante"),
        ):
            with self.assertRaises(_PresetError) as context:
                DeviceManager._collect_preset_changes(
                    _CollectStub(), ((STEAM, True),)
                )
        self.assertIs(context.exception.presets, STEAM)

    def test_untouched_groups_are_ignored(self) -> None:
        install, removed, trigger = DeviceManager._collect_preset_changes(
            _CollectStub(), ((STEAM, None),)
        )
        self.assertEqual((install, removed, trigger), ({}, [], False))


if __name__ == "__main__":
    unittest.main()
