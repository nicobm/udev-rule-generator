"""Pruebas del manejo de fallos al instalar las reglas externas."""

from __future__ import annotations

import unittest
from unittest import mock

from gui.device_manager import DeviceManager, _PresetError, _link_markup
from gi.repository import Gtk
from udev_rule_generator import i18n
from udev_rule_generator.host import HostError
from udev_rule_generator.presets import (
    GAME_DEVICES,
    JOYSTICK_BLACKLIST,
    STEAM,
    PresetOfflineError,
    build_preset_content,
    preset_filenames,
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

    def test_offline_preset_failure_uses_the_connection_heading(self) -> None:
        manager = _ManagerStub()
        self.assertFalse(
            DeviceManager._preset_failed(manager, STEAM, "sin red", True)
        )
        heading, body = manager.errors()[0][1:]
        self.assertIn("conexión", heading)
        self.assertIn("sin red", body)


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
    def test_download_failure_message_is_translated(self) -> None:
        text = (
            "No se pudieron descargar las reglas de {name}, así que el "
            "interruptor volvió a su estado anterior y no se modificó el "
            "sistema.\n\nDetalle: {error}"
        )
        with mock.patch.object(i18n, "LANGUAGE", "en"):
            translated = i18n.tr(text, name="steam-devices", error="boom")
        self.assertIn(
            "steam-devices rules could not be downloaded", translated
        )
        self.assertIn("Details: boom", translated)


_RULE_TEXT = 'KERNEL=="input*", MODE="0660", TAG+="uaccess"\n'


class PresetChangePlanTests(unittest.TestCase):
    def test_disabling_does_not_download(self) -> None:
        with mock.patch(
            "gui.device_manager.fetch_preset_group"
        ) as fetch:
            install, removed, trigger = DeviceManager._collect_preset_changes(
                None, ((STEAM, False),)
            )
        fetch.assert_not_called()
        self.assertEqual(install, {})
        self.assertEqual(set(removed), preset_filenames(STEAM))
        self.assertFalse(trigger)

    def test_enabling_downloads_the_package(self) -> None:
        files = {preset.install_name: "x" for preset in STEAM}
        with mock.patch(
            "gui.device_manager.fetch_preset_group", return_value=files
        ) as fetch:
            install, removed, trigger = DeviceManager._collect_preset_changes(
                None, ((STEAM, True),)
            )
        fetch.assert_called_once_with(STEAM)
        self.assertEqual(install, files)
        self.assertEqual(removed, [])
        self.assertFalse(trigger)

    def test_game_devices_enabling_asks_for_usb_reauth(self) -> None:
        files = {preset.install_name: "x" for preset in GAME_DEVICES}
        with mock.patch(
            "gui.device_manager.fetch_preset_group", return_value=files
        ):
            _, _, trigger = DeviceManager._collect_preset_changes(
                None, ((GAME_DEVICES, True),)
            )
        self.assertTrue(trigger)

    def test_offline_download_is_reported_for_that_group(self) -> None:
        with mock.patch(
            "gui.device_manager.fetch_preset_group",
            side_effect=PresetOfflineError("sin internet"),
        ):
            with self.assertRaises(_PresetError) as context:
                DeviceManager._collect_preset_changes(None, ((STEAM, True),))
        self.assertIs(context.exception.presets, STEAM)
        self.assertTrue(context.exception.offline)

    def test_untouched_groups_are_ignored(self) -> None:
        install, removed, trigger = DeviceManager._collect_preset_changes(
            None, ((STEAM, None),)
        )
        self.assertEqual((install, removed, trigger), ({}, [], False))


class _UpdateStub:
    """Estado mínimo para probar el trabajador de actualizaciones."""

    def __init__(self, installed: dict[str, str] | None = None) -> None:
        installed = installed or {}
        self.host = mock.Mock()

        def read_text(path: str) -> str:
            name = path.rsplit("/", 1)[-1]
            if name not in installed:
                raise HostError("no está instalado")
            return installed[name]

        self.host.read_text.side_effect = read_text
        self._steam_installed = False
        self._gdu_installed = False
        self._blacklist_installed = False
        self._pending_steam = None
        self._pending_gdu = None
        self._pending_blacklist = None

    _active_preset_groups = DeviceManager._active_preset_groups

    def _set_status(self, message: str) -> bool:
        return False

    def _update_presets_finished(self, count: int) -> bool:
        return False

    def _update_presets_failed(self, message: str, offline: bool) -> bool:
        return False


class PresetUpdateTests(unittest.TestCase):
    def _run_worker(self, groups, downloaded, installed):
        calls: list[tuple] = []

        def idle_add(callback, *args):
            calls.append((callback.__name__, args))
            return False

        stub = _UpdateStub(installed)
        with (
            mock.patch(
                "gui.device_manager.fetch_preset_group",
                return_value=downloaded,
            ),
            mock.patch("gui.device_manager.apply_rule_changes") as apply,
            mock.patch(
                "gui.device_manager.GLib.idle_add",
                side_effect=idle_add,
            ),
        ):
            DeviceManager._update_presets_worker(stub, groups)
        return calls, apply

    def test_updates_only_installed_groups(self) -> None:
        stub = _UpdateStub()
        stub._steam_installed = True
        stub._blacklist_installed = True
        self.assertEqual(
            DeviceManager._active_preset_groups(stub),
            (STEAM, JOYSTICK_BLACKLIST),
        )

    def test_unchanged_rules_do_not_ask_for_a_password(self) -> None:
        desired = build_preset_content(STEAM[0], _RULE_TEXT)
        calls, apply = self._run_worker(
            (STEAM,),
            {STEAM[0].install_name: desired},
            {STEAM[0].install_name: desired},
        )
        apply.assert_not_called()
        self.assertEqual(calls[-1], ("_update_presets_finished", (0,)))

    def test_changed_rules_install_once_with_every_file(self) -> None:
        desired = {
            preset.install_name: build_preset_content(preset, _RULE_TEXT)
            for preset in STEAM
        }
        calls, apply = self._run_worker((STEAM,), desired, {})
        apply.assert_called_once()
        files = apply.call_args.args[1]
        self.assertEqual(set(files), set(desired))
        self.assertEqual(apply.call_args.kwargs["trigger"], "change")
        self.assertEqual(
            calls[-1], ("_update_presets_finished", (len(desired),))
        )

    def test_game_devices_trigger_usb_reauth(self) -> None:
        desired = {
            preset.install_name: build_preset_content(preset, _RULE_TEXT)
            for preset in (GAME_DEVICES[0],)
        }
        _, apply = self._run_worker((GAME_DEVICES,), desired, {})
        self.assertEqual(apply.call_args.kwargs["trigger"], "add")

    def test_offline_update_reports_the_error(self) -> None:
        calls: list[tuple] = []

        def idle_add(callback, *args):
            calls.append((callback.__name__, args))
            return False

        with (
            mock.patch(
                "gui.device_manager.fetch_preset_group",
                side_effect=PresetOfflineError("sin internet"),
            ),
            mock.patch("gui.device_manager.apply_rule_changes") as apply,
            mock.patch(
                "gui.device_manager.GLib.idle_add",
                side_effect=idle_add,
            ),
        ):
            DeviceManager._update_presets_worker(_UpdateStub(), (STEAM,))
        apply.assert_not_called()
        self.assertEqual(
            calls[-1], ("_update_presets_failed", ("sin internet", True))
        )


if __name__ == "__main__":
    unittest.main()
