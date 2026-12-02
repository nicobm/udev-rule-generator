"""Pruebas del manejo de fallos al instalar las reglas externas."""

from __future__ import annotations

import unittest
from unittest import mock

from gui.device_manager import DeviceManager, _PresetError
from udev_rule_generator import i18n
from udev_rule_generator.presets import (
    GAME_DEVICES,
    JOYSTICK_BLACKLIST,
    STEAM,
    read_preset_text,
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


class MissingPresetFileTests(unittest.TestCase):
    def test_reports_the_missing_file(self) -> None:
        with mock.patch(
            "udev_rule_generator.presets._preset_dir"
        ) as preset_dir:
            preset_dir.return_value.joinpath.return_value.read_text.side_effect = (
                FileNotFoundError(2, "No such file or directory")
            )
            with self.assertRaises(OSError) as context:
                read_preset_text(STEAM[0])
        message = str(context.exception)
        self.assertIn(STEAM[0].source, message)
        self.assertIn("No such file or directory", message)

    def test_failure_message_is_translated(self) -> None:
        text = (
            "No se pudieron leer las reglas incluidas de {name}, así que el "
            "interruptor volvió a su estado anterior y no se modificó el "
            "sistema.\n\nDetalle: {error}"
        )
        with mock.patch.object(i18n, "LANGUAGE", "en"):
            translated = i18n.tr(text, name="steam-devices", error="boom")
        self.assertIn("bundled steam-devices rules", translated)
        self.assertIn("Details: boom", translated)


if __name__ == "__main__":
    unittest.main()
