"""Pruebas de detección del módulo uinput."""

from __future__ import annotations

import os
import unittest
from unittest import mock

from core.host import HostError
from core.uinput import uinput_available


class FakeHost:
    def __init__(
        self,
        modules: list[str] | None = None,
        proc: str = "",
        directories: dict[str, list[str]] | None = None,
    ) -> None:
        self.modules = modules or []
        self.proc = proc
        self.directories = directories or {}

    def list_dir(self, path: str) -> list[str]:
        if path == "/sys/module":
            return self.modules
        return self.directories.get(path, [])

    def read_text(self, _path: str) -> str:
        if not self.proc:
            raise HostError("sin proc")
        return self.proc


class UinputTests(unittest.TestCase):
    def test_detects_module_in_sys_module(self) -> None:
        self.assertTrue(uinput_available(FakeHost(["uinput"])))

    def test_detects_module_in_proc_modules(self) -> None:
        host = FakeHost([], "uinput 20480 0 - Live 0x0000000000000000\n")
        self.assertTrue(uinput_available(host))

    def test_detects_builtin_uinput_device_node(self) -> None:
        # CONFIG_INPUT_UINPUT=y: no hay módulo, pero /dev/uinput existe.
        host = FakeHost(
            [],
            "other 20480 0 - Live 0x0000000000000000\n",
            {"/dev": ["null", "uinput"]},
        )
        self.assertTrue(uinput_available(host))

    def test_detects_uinput_in_dev_input(self) -> None:
        host = FakeHost(
            [],
            "other 20480 0 - Live 0x0000000000000000\n",
            {"/dev/input": ["event0", "uinput"]},
        )
        self.assertTrue(uinput_available(host))

    def test_debug_override_forces_off(self) -> None:
        with mock.patch.dict(os.environ, {"TEST_UINPUT_OFF": "1"}):
            self.assertFalse(
                uinput_available(FakeHost(["uinput"], directories={"/dev": ["uinput"]}))
            )

    def test_unknown_state_does_not_disable(self) -> None:
        self.assertTrue(uinput_available(FakeHost([], "")))

    def test_missing_module_and_device_reports_unavailable(self) -> None:
        host = FakeHost(
            [],
            "other 20480 0 - Live 0x0000000000000000\n",
            {"/dev": ["null"], "/dev/input": ["event0"]},
        )
        self.assertFalse(uinput_available(host))


if __name__ == "__main__":
    unittest.main()
