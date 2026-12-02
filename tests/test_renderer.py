"""Pruebas de la detección de aceleración 3D y el respaldo a Cairo."""

from __future__ import annotations

import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from gui.renderer import (
    check_gl_and_fall_back,
    hardware_acceleration_possible,
    select_software_renderer,
)


class _Display:
    def __init__(self, result: bool = True, error: Exception | None = None) -> None:
        self._result = result
        self._error = error

    def prepare_gl(self) -> bool:
        if self._error is not None:
            raise self._error
        return self._result


class RendererTests(unittest.TestCase):
    def setUp(self) -> None:
        self._temp = tempfile.TemporaryDirectory()
        self.addCleanup(self._temp.cleanup)
        self.root = Path(self._temp.name)
        self.drm = self.root / "drm"
        self.dev = self.root / "dri"
        self.icd = self.root / "icd"
        self.drm.mkdir()
        self.dev.mkdir()
        self.icd.mkdir()

    def _lavapipe(self) -> None:
        (self.icd / "lvp_icd.x86_64.json").write_text("{}", encoding="utf-8")

    def _card(self, driver: str, name: str = "card0") -> None:
        device = self.drm / name / "device"
        device.mkdir(parents=True)
        (device / "uevent").write_text(
            f"DRIVER={driver}\nPCI_CLASS=30000\n", encoding="utf-8"
        )

    def _render_node(self) -> None:
        (self.dev / "renderD128").touch()

    def test_qxl_without_render_node_has_no_acceleration(self) -> None:
        self._card("qxl")
        self.assertFalse(hardware_acceleration_possible(self.drm, self.dev))

    def test_qxl_without_lavapipe_uses_cairo(self) -> None:
        self._card("qxl")
        self._render_node()
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("GSK_RENDERER", None)
            self.assertTrue(
                select_software_renderer(self.drm, self.dev, icd_dirs=())
            )
            self.assertEqual(os.environ["GSK_RENDERER"], "cairo")

    def test_qxl_uses_lavapipe_vulkan(self) -> None:
        self._card("qxl")
        self._render_node()
        self._lavapipe()
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("GSK_RENDERER", None)
            os.environ.pop("VK_ICD_FILENAMES", None)
            self.assertTrue(
                select_software_renderer(
                    self.drm, self.dev, icd_dirs=(self.icd,)
                )
            )
            self.assertEqual(os.environ["GSK_RENDERER"], "vulkan")
            self.assertEqual(
                os.environ["VK_ICD_FILENAMES"],
                str(self.icd / "lvp_icd.x86_64.json"),
            )

    def test_gpu_with_render_node_keeps_gtk_default(self) -> None:
        self._card("amdgpu")
        self._render_node()
        self.assertTrue(hardware_acceleration_possible(self.drm, self.dev))
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("GSK_RENDERER", None)
            self.assertFalse(
                select_software_renderer(
                    self.drm, self.dev, icd_dirs=(self.icd,)
                )
            )
            self.assertNotIn("GSK_RENDERER", os.environ)

    def test_gpu_without_render_node_falls_back(self) -> None:
        self._card("virtio_gpu")
        self.assertFalse(hardware_acceleration_possible(self.drm, self.dev))

    def test_no_drm_at_all_falls_back(self) -> None:
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("GSK_RENDERER", None)
            self.assertTrue(
                select_software_renderer(self.drm, self.dev, icd_dirs=())
            )
            self.assertEqual(os.environ["GSK_RENDERER"], "cairo")

    def test_existing_renderer_choice_is_respected(self) -> None:
        self._card("qxl")
        with mock.patch.dict(os.environ, {"GSK_RENDERER": "gl"}, clear=False):
            self.assertFalse(
                select_software_renderer(
                    self.drm, self.dev, icd_dirs=(self.icd,)
                )
            )
            self.assertEqual(os.environ["GSK_RENDERER"], "gl")

    def test_failed_gl_probe_uses_cairo_without_lavapipe(self) -> None:
        self._card("virtio-pci")
        self._render_node()
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("GSK_RENDERER", None)
            self.assertTrue(
                check_gl_and_fall_back(
                    _Display(result=False), self.drm, icd_dirs=()
                )
            )
            self.assertEqual(os.environ["GSK_RENDERER"], "cairo")

    def test_failed_gl_probe_uses_lavapipe_before_cairo(self) -> None:
        self._card("virtio-pci")
        self._render_node()
        self._lavapipe()
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("GSK_RENDERER", None)
            os.environ.pop("VK_ICD_FILENAMES", None)
            self.assertTrue(
                check_gl_and_fall_back(
                    _Display(result=False),
                    self.drm,
                    icd_dirs=(self.icd,),
                )
            )
            self.assertEqual(os.environ["GSK_RENDERER"], "vulkan")
            self.assertEqual(
                os.environ["VK_ICD_FILENAMES"],
                str(self.icd / "lvp_icd.x86_64.json"),
            )

    def test_gl_probe_error_uses_cairo_without_lavapipe(self) -> None:
        self._card("virtio-pci")
        self._render_node()
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("GSK_RENDERER", None)
            display = _Display(error=RuntimeError("sin EGL"))
            self.assertTrue(
                check_gl_and_fall_back(display, self.drm, icd_dirs=())
            )
            self.assertEqual(os.environ["GSK_RENDERER"], "cairo")

    def test_working_gl_keeps_gtk_default_on_virtual_gpu(self) -> None:
        self._card("virtio_gpu")
        self._render_node()
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("GSK_RENDERER", None)
            self.assertFalse(
                check_gl_and_fall_back(
                    _Display(result=True), self.drm, icd_dirs=(self.icd,)
                )
            )
            self.assertNotIn("GSK_RENDERER", os.environ)

    def test_failed_gl_probe_on_real_gpu_keeps_gtk_default(self) -> None:
        # Mesa 26.3 dejó de exponer configuraciones de OpenGL ES 1.x y
        # prepare_gl() falla en GPUs reales; GTK todavía puede usar Vulkan.
        self._card("amdgpu")
        self._render_node()
        self._lavapipe()
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("GSK_RENDERER", None)
            self.assertFalse(
                check_gl_and_fall_back(
                    _Display(result=False), self.drm, icd_dirs=(self.icd,)
                )
            )
            self.assertNotIn("GSK_RENDERER", os.environ)

    def test_gl_probe_error_on_real_gpu_keeps_gtk_default(self) -> None:
        self._card("amdgpu")
        self._render_node()
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("GSK_RENDERER", None)
            display = _Display(error=RuntimeError("sin config de EGL"))
            self.assertFalse(check_gl_and_fall_back(display, self.drm))
            self.assertNotIn("GSK_RENDERER", os.environ)


if __name__ == "__main__":
    unittest.main()
