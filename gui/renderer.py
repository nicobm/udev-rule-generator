"""Elige un renderizador de GTK que funcione en el equipo actual.

GTK4 intenta Vulkan y OpenGL antes de caer al renderizador Cairo.  En una
máquina virtual el ICD de la GPU virtual (o el del host) puede fallar aunque
Mesa incluya lavapipe, su ICD de Vulkan por software.  Este módulo detecta una
GPU virtual y fija ``VK_ICD_FILENAMES`` a lavapipe y ``GSK_RENDERER=vulkan``
antes de crear la primera ventana.  Si lavapipe no está disponible, usa Cairo.

En equipos con una GPU real se deja la elección automática de GTK.  El usuario
siempre puede imponer un renderizador con ``GSK_RENDERER``; en ese caso la
aplicación no lo pisa.
"""

from __future__ import annotations

import os
import sys
from pathlib import Path

from udev_rule_generator.i18n import tr

# Controladores DRM de tarjetas virtuales sin OpenGL/Vulkan utilizables.
# ``virtio_gpu`` queda afuera a propósito: con virgl puede ofrecer aceleración.
_SOFTWARE_DRM_DRIVERS = frozenset(
    {
        "bochs",
        "cirrus",
        "efifb",
        "qxl",
        "simpledrm",
        "vboxvideo",
        "vesafb",
        "vkms",
    }
)

# Tarjetas virtuales cuyo ICD de Vulkan del host puede no funcionar.  En ellas
# se prefiere Vulkan con lavapipe; una GPU real conserva la elección de GTK.
_VIRTUAL_DRM_DRIVERS = _SOFTWARE_DRM_DRIVERS | frozenset(
    {
        "virtio-pci",
        "virtio_gpu",
        "vmwgfx",
    }
)

_DRM_ROOT = Path("/sys/class/drm")
_DEV_DRM = Path("/dev/dri")

# Lugares donde Mesa instala el ICD de Vulkan por software (lavapipe).
_LAVAPIPE_DIRS = (
    Path("/usr/share/vulkan/icd.d"),
    Path("/usr/lib/x86_64-linux-gnu/GL/vulkan/icd.d"),
    Path("/usr/lib/aarch64-linux-gnu/GL/vulkan/icd.d"),
    Path("/app/share/vulkan/icd.d"),
    Path("/run/host/usr/share/vulkan/icd.d"),
)


def _log(message: str) -> None:
    print(message, file=sys.stderr, flush=True)


def _drm_drivers(root: Path = _DRM_ROOT) -> set[str]:
    """Devuelve los controladores DRM de las tarjetas presentes en ``root``."""
    drivers: set[str] = set()
    try:
        uevents = root.glob("card[0-9]*/device/uevent")
        for uevent in uevents:
            try:
                contents = uevent.read_text(encoding="utf-8", errors="replace")
            except OSError:
                continue
            for line in contents.splitlines():
                if line.startswith("DRIVER="):
                    driver = line.split("=", 1)[1].strip()
                    if driver:
                        drivers.add(driver)
    except OSError:
        return set()
    return drivers


def _has_render_node(dev_root: Path = _DEV_DRM) -> bool:
    try:
        return any(dev_root.glob("renderD*"))
    except OSError:
        return False


def hardware_acceleration_possible(
    drm_root: Path = _DRM_ROOT,
    dev_root: Path = _DEV_DRM,
) -> bool:
    """Indica si el equipo tiene una GPU con nodo de render utilizable."""
    drivers = _drm_drivers(drm_root)
    if not drivers or drivers <= _SOFTWARE_DRM_DRIVERS:
        return False
    return _has_render_node(dev_root)


def _only_virtual_gpus(drm_root: Path = _DRM_ROOT) -> bool:
    """Indica si las tarjetas presentes son virtuales o desconocidas."""
    drivers = _drm_drivers(drm_root)
    return not drivers or drivers <= _VIRTUAL_DRM_DRIVERS


def _lavapipe_icd(icd_dirs=_LAVAPIPE_DIRS) -> Path | None:
    """Devuelve el JSON del ICD de Vulkan por software, si está instalado."""
    for directory in icd_dirs:
        matches = sorted(directory.glob("lvp_icd.*.json"))
        if matches:
            return matches[0]
    return None


def _force_vulkan(icd_dirs=_LAVAPIPE_DIRS) -> bool:
    """Usa Vulkan con lavapipe en una GPU virtual, si está disponible."""
    icd = _lavapipe_icd(icd_dirs)
    if icd is None:
        return False
    if not os.environ.get("VK_ICD_FILENAMES"):
        os.environ["VK_ICD_FILENAMES"] = str(icd)
    os.environ["GSK_RENDERER"] = "vulkan"
    _log(tr("Usando Vulkan por software (lavapipe) para la interfaz."))
    return True


def _force_cairo() -> None:
    os.environ["GSK_RENDERER"] = "cairo"
    _log(
        tr(
            "No se detectó aceleración 3D utilizable; "
            "usando el renderizador por software (Cairo)."
        )
    )


def select_software_renderer(
    drm_root: Path = _DRM_ROOT,
    dev_root: Path = _DEV_DRM,
    icd_dirs=_LAVAPIPE_DIRS,
) -> bool:
    """Elige Vulkan por software o Cairo antes de iniciar GTK.

    En una GPU virtual se fija lavapipe y ``GSK_RENDERER=vulkan``; si no está
    disponible, se fuerza Cairo.  En una GPU real se deja la elección
    automática de GTK.  Debe llamarse antes de crear ``Gtk.Application``
    porque GTK lee ``GSK_RENDERER`` una sola vez, al crear el primer
    renderizador.  Devuelve ``True`` si impuso un renderizador.
    """
    if os.environ.get("GSK_RENDERER"):
        # El usuario eligió un renderizador: se respeta.
        return False
    if _only_virtual_gpus(drm_root):
        if _force_vulkan(icd_dirs):
            return True
        _force_cairo()
        return True
    if hardware_acceleration_possible(drm_root, dev_root):
        return False
    _force_cairo()
    return True


def check_gl_and_fall_back(
    display,
    drm_root: Path = _DRM_ROOT,
    icd_dirs=_LAVAPIPE_DIRS,
) -> bool:
    """Comprueba OpenGL en tiempo de ejecución y elige un respaldo.

    Cubre las tarjetas virtuales que sí exponen un nodo de render pero cuyo
    OpenGL/EGL no funciona (por ejemplo algunas VM con virtio-gpu o
    VirtualBox).  Si OpenGL falla, intenta Vulkan con lavapipe y, solo si
    tampoco está disponible, cae a Cairo.  En una GPU real no se toca nada:
    GTK puede usar Vulkan aunque ``prepare_gl()`` falle.  Debe llamarse
    después de que GTK abrió el display y antes de presentar la primera
    ventana.
    """
    if os.environ.get("GSK_RENDERER") or display is None:
        return False
    if not _only_virtual_gpus(drm_root):
        return False
    try:
        available = bool(display.prepare_gl())
    except Exception as error:
        # Sin OpenGL: PyGObject convierte el GError en una excepción.  Se
        # registra el motivo real para poder diagnosticarlo.
        _log(tr("OpenGL no está disponible: {error}", error=error))
        available = False
    if available:
        return False
    if _force_vulkan(icd_dirs):
        return True
    _force_cairo()
    return True
