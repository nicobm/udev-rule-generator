"""Estado del módulo uinput del kernel."""

from __future__ import annotations

import os

from .host import Host, HostError

#: Directorios donde el kernel puede exponer el nodo de caracter de uinput.
#: Comprobarlos es necesario cuando uinput está compilado dentro del kernel
#: (``CONFIG_INPUT_UINPUT=y``): en ese caso no aparece ni en ``/sys/module``
#: ni en ``/proc/modules``, pero el dispositivo existe y Steam puede usarlo.
_DEVICE_DIRS = ("/dev", "/dev/input")


def uinput_available(host: Host) -> bool:
    """Devuelve si uinput está cargado o compilado en el kernel.

    ``TEST_UINPUT_OFF=1`` permite probar la interfaz como si el módulo no
    estuviera disponible sin descargarlo en el sistema real.

    La comprobación se hace siempre a través de :class:`Host`, que en un
    Flatpak ejecuta ``ls`` y ``cat`` en el host con ``flatpak-spawn --host``.
    Así no se confunde el ``/sys`` y ``/proc`` aislados del sandbox con el
    estado real del sistema.
    """
    if os.environ.get("TEST_UINPUT_OFF", "").strip().lower() in {
        "1",
        "true",
        "yes",
        "on",
    }:
        return False

    for directory in ("/sys/module", *_DEVICE_DIRS):
        try:
            if "uinput" in host.list_dir(directory):
                return True
        except HostError:
            pass

    try:
        modules = host.read_text("/proc/modules")
    except HostError:
        # Sin acceso a /proc/modules no podemos afirmar que falte: mejor no
        # deshabilitar el switch por un estado que no pudimos comprobar.
        return True
    return any(
        line.split(maxsplit=1)[0] == "uinput"
        for line in modules.splitlines()
        if line.strip()
    )
