"""Elige un renderizador de GTK que funcione en el equipo actual.

GTK4 intenta Vulkan y OpenGL antes de caer al renderizador Cairo.  En
tarjetas virtuales sin aceleración 3D (por ejemplo ``qxl`` en una VM con
SPICE) esos intentos fallan y, según la versión de Mesa, la ventana puede
tardar mucho en aparecer o no aparecer nunca.  Este módulo detecta el caso
antes de crear la primera ventana y fuerza ``GSK_RENDERER=cairo``.

La detección no toca los equipos con una GPU utilizable: si hay un nodo de
render o un controlador 3D conocido se deja la elección automática de GTK.
El usuario siempre puede imponer un renderizador con ``GSK_RENDERER``; en ese
caso la aplicación no lo pisa.
"""

from __future__ import annotations

import os
import sys
from pathlib import Path

from udev_rule_generator.i18n import tr

# Controladores DRM de tarjetas virtuales sin OpenGL/Vulkan utilizables.
# ``virtio_gpu`` queda afuera a propósito: con virgl sí ofrece aceleración y
# la comprobación de OpenGL de más abajo decide en tiempo de ejecución.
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

# Tarjetas virtuales que pueden exponer un nodo de render sin poder crear un
# contexto OpenGL (por ejemplo virtio-gpu sin virgl).  El chequeo de OpenGL en
# tiempo de ejecución solo tiene sentido ahí: en una GPU real GTK puede usar
# Vulkan (el renderizador ``ngl`` lo prefiere en Wayland) aunque EGL/GL falle.
# Un caso concreto es Mesa 26.3, que dejó de exponer configuraciones de
# OpenGL ES 1.x: GTK 4.22 las pide de forma implícita y ``prepare_gl()`` falla
# en equipos con aceleración perfectamente utilizable.
_VIRTUAL_DRM_DRIVERS = _SOFTWARE_DRM_DRIVERS | frozenset(
    {
        "virtio-pci",
        "virtio_gpu",
        "vmwgfx",
    }
)

_DRM_ROOT = Path("/sys/class/drm")
_DEV_DRM = Path("/dev/dri")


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
) -> bool:
    """Fuerza Cairo antes de iniciar GTK si no hay aceleración 3D.

    Se llama antes de crear ``Gtk.Application`` porque GTK lee
    ``GSK_RENDERER`` una sola vez, al crear el primer renderizador.
    Devuelve ``True`` si impuso el renderizador por software.
    """
    if os.environ.get("GSK_RENDERER"):
        # El usuario eligió un renderizador: se respeta.
        return False
    if hardware_acceleration_possible(drm_root, dev_root):
        return False
    _force_cairo()
    return True


def check_gl_and_fall_back(display, drm_root: Path = _DRM_ROOT) -> bool:
    """Comprueba OpenGL en tiempo de ejecución y cae a Cairo si falla.

    Cubre las tarjetas virtuales que sí exponen un nodo de render pero cuyo
    OpenGL/EGL no funciona (por ejemplo algunas VM con virtio-gpu o
    VirtualBox).  En una GPU real no se fuerza Cairo: GTK puede usar Vulkan
    aunque ``prepare_gl()`` falle, y si tampoco hay Vulkan cae solo al
    renderizador por software.  Debe llamarse después de que GTK abrió el
    display y antes de presentar la primera ventana.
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
    _force_cairo()
    return True
