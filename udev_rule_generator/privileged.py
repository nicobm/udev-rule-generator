"""Instalación y eliminación de reglas con polkit/pkexec.

Cuando la aplicación corre como usuario normal, ``pkexec`` pide la
autenticación al agente de polkit de la sesión (en GNOME, el diálogo del
sistema).  Si ya se es root, se escribe directamente y no se muestra diálogo.
"""

from __future__ import annotations

import os
import re
from dataclasses import dataclass
from importlib import resources
from pathlib import Path
from typing import Sequence

from . import RULES_DIR
from .devices import Joystick
from .host import Host, HostError
from .i18n import tr
from .rules import validate_rule_filename
from .userconfig import device_identity

_POLKIT_CANCELLED = 126
_POLKIT_NOT_AUTHORIZED = 127
_POLKIT_ERROR = 125
_HEX4 = re.compile(r"^[0-9a-f]{4}$")
_DRIVER_NAME = re.compile(r"^[A-Za-z0-9_-]+$")
_USB_INTERFACE = re.compile(
    r"^[0-9]+-[0-9.]+:[0-9]+\.[0-9]+$"
)
_USB_INTERFACE_IN_PATH = re.compile(
    r"(?:^|/)([0-9]+-[0-9.]+:[0-9]+\.[0-9]+)(?:/|$)"
)
_JS_NODE = re.compile(r"^js([0-9]+)$")


@dataclass(frozen=True)
class UsbRebind:
    """Reasocia una interfaz USB para que el kernel reasigne su jsX."""

    driver: str
    interface: str

    def validate(self) -> None:
        if not _DRIVER_NAME.fullmatch(self.driver):
            raise ValueError(
                tr("Driver USB no válido: {value!r}", value=self.driver)
            )
        if not _USB_INTERFACE.fullmatch(self.interface):
            raise ValueError(
                tr("Interfaz USB no válida: {value!r}", value=self.interface)
            )


def _write_sysfs(path: Path, value: str) -> None:
    """Escribe en sysfs sin interrumpir el resto de los cambios."""
    try:
        path.write_text(f"{value}\n", encoding="utf-8")
    except OSError:
        pass


def _apply_usb_rebinds(rebinds: Sequence[UsbRebind]) -> None:
    """Reasocia interfaces USB en orden, para compactar los índices js."""
    base = Path("/sys/bus/usb/drivers")
    for rebind in rebinds:
        rebind.validate()
        device = base / rebind.driver / rebind.interface
        if not device.exists():
            continue
        _write_sysfs(base / rebind.driver / "unbind", rebind.interface)
        _write_sysfs(base / rebind.driver / "bind", rebind.interface)


def _js_index(device: Joystick) -> int | None:
    indices: list[int] = []
    for node in device.js_devices:
        match = _JS_NODE.fullmatch(Path(node).name)
        if match:
            indices.append(int(match.group(1)))
    return min(indices) if indices else None


def usb_rebinds_for_compaction(
    connected: Sequence[Joystick],
    ignored_ids: set[str],
) -> list[UsbRebind]:
    """Calcula los rebinds USB para eliminar huecos en la numeración js.

    Se ordenan los mandos activos por su índice js actual y se reasocian los
    que no coinciden con su posición final (0, 1, 2…).  Los dispositivos que
    no son USB o que no exponen js se omiten: no se puede garantizar que el
    kernel les reasigne un número.
    """
    active: list[tuple[int, Joystick]] = []
    for device in connected:
        if device_identity(device) in ignored_ids:
            continue
        index = _js_index(device)
        if index is None:
            continue
        active.append((index, device))
    active.sort(key=lambda item: item[0])

    rebinds: list[UsbRebind] = []
    for rank, (index, device) in enumerate(active):
        if index == rank:
            continue
        driver = (device.properties.get("ID_USB_DRIVER") or "").strip()
        if not driver:
            continue
        interface = ""
        for path in device.devpaths:
            match = _USB_INTERFACE_IN_PATH.search(path)
            if match:
                interface = match.group(1)
                break
        if not interface:
            continue
        rebinds.append(UsbRebind(driver, interface))
    return rebinds



@dataclass(frozen=True)
class HidBindingChange:
    """Unbind/bind de un dispositivo HID para la sección Ignorados."""

    vendor_id: str
    product_id: str
    bound: bool
    driver: str = ""

    def validate(self) -> None:
        if not _HEX4.fullmatch(self.vendor_id):
            raise ValueError(
                tr("VID no válido: {value!r}", value=self.vendor_id)
            )
        if not _HEX4.fullmatch(self.product_id):
            raise ValueError(
                tr("PID no válido: {value!r}", value=self.product_id)
            )
        if self.driver and not _DRIVER_NAME.fullmatch(self.driver):
            raise ValueError(
                tr("Driver HID no válido: {value!r}", value=self.driver)
            )


def _apply_hid_bindings(changes: Sequence[HidBindingChange]) -> None:
    """Desvincula o revincula drivers HID según la sección Ignorados."""
    base = Path("/sys/bus/hid")
    for change in changes:
        change.validate()
        pattern = f"*{change.vendor_id.upper()}:{change.product_id.upper()}*"
        for device in base.joinpath("devices").glob(pattern):
            driver_link = device / "driver"
            if change.bound:
                if driver_link.exists():
                    continue
                driver = change.driver or "hid-generic"
                if not _DRIVER_NAME.fullmatch(driver):
                    raise ValueError(
                        tr("Driver HID no válido: {value!r}", value=driver)
                    )
                bind = base / "drivers" / driver / "bind"
                if not bind.parent.is_dir():
                    continue
                _write_sysfs(bind, device.name)
            else:
                if not driver_link.exists():
                    continue
                driver = Path(os.path.realpath(driver_link)).name
                if not driver:
                    continue
                _write_sysfs(
                    base / "drivers" / driver / "unbind",
                    device.name,
                )



@dataclass(frozen=True)
class InstallResult:
    """Resultado de una instalación o eliminación."""

    filenames: tuple[str, ...]
    target_dir: str = RULES_DIR
    used_pkexec: bool = False
    reloaded: bool = False
    trigger: str = "change"
    warning: str | None = None


def _run_udevadm_local(host: Host, trigger: str) -> bool:
    """Recarga udev sin privilegios intermedios; devuelve si lo logró."""
    if not host.which("udevadm"):
        return False
    try:
        host.run(
            ["udevadm", "control", "--reload-rules"],
            timeout=60,
        )
        if trigger == "add":
            host.run(
                [
                    "udevadm",
                    "trigger",
                    "--action=add",
                    "--subsystem-match=usb",
                    "--settle",
                ],
                timeout=120,
            )
            host.run(
                [
                    "udevadm",
                    "trigger",
                    "--action=change",
                    "--settle",
                    "--subsystem-match=input",
                    "--subsystem-match=hidraw",
                ],
                timeout=120,
            )
        else:
            host.run(
                ["udevadm", "trigger", "--action=change", "--settle"],
                timeout=120,
            )
        return True
    except HostError:
        return False


def _restorecon(host: Host) -> None:
    """Restaura el contexto SELinux del directorio de reglas, si aplica."""
    if not host.which("restorecon"):
        return
    try:
        host.run(["restorecon", "-F", RULES_DIR], timeout=60)
    except HostError:
        pass


def _install_as_root(
    host: Host, files: dict[str, str], trigger: str
) -> InstallResult:
    installed: list[str] = []
    try:
        os.makedirs(RULES_DIR, exist_ok=True)
        for filename, content in files.items():
            validate_rule_filename(filename)
            target = os.path.join(RULES_DIR, filename)
            temporary = os.path.join(RULES_DIR, f".{filename}.tmp")
            with open(temporary, "w", encoding="utf-8") as handle:
                handle.write(content)
            os.chmod(temporary, 0o644)
            os.replace(temporary, target)
            installed.append(filename)
    except OSError as exc:
        raise HostError(
            tr(
                "No se pudo escribir en {directory}: {error}",
                directory=RULES_DIR,
                error=exc,
            )
        ) from exc
    _restorecon(host)
    reloaded = _run_udevadm_local(host, trigger)
    warning = None if reloaded else tr(
        "La regla se instaló, pero no se pudo ejecutar udevadm para recargarla."
    )
    return InstallResult(
        filenames=tuple(installed),
        used_pkexec=False,
        reloaded=reloaded,
        trigger=trigger,
        warning=warning,
    )


_HELPER_NAME = "privileged-helper"


def _helper_source() -> str:
    """Lee el script estático que se ejecuta con pkexec."""
    data = resources.files(__package__).joinpath("data")
    return data.joinpath(_HELPER_NAME).read_text(encoding="utf-8")


def _helper_arguments(
    rules_dir: str,
    trigger: str,
    stage: Path,
    install_files: dict[str, str],
    remove_filenames: Sequence[str],
    hid_changes: Sequence[HidBindingChange],
    usb_rebinds: Sequence[UsbRebind],
) -> list[str]:
    """Traduce operaciones ya validadas a argumentos del helper."""
    arguments = [rules_dir, trigger]
    for filename in remove_filenames:
        validate_rule_filename(filename)
        arguments.extend(["remove", filename])
    for filename in install_files:
        validate_rule_filename(filename)
        arguments.extend(["install", str(stage / filename), filename])
    for change in hid_changes:
        change.validate()
        if change.bound:
            arguments.extend(
                [
                    "hid-bind",
                    change.vendor_id.upper(),
                    change.product_id.upper(),
                    change.driver or "hid-generic",
                ]
            )
        else:
            arguments.extend(
                [
                    "hid-unbind",
                    change.vendor_id.upper(),
                    change.product_id.upper(),
                ]
            )
    for rebind in usb_rebinds:
        rebind.validate()
        arguments.extend(["usb-rebind", rebind.driver, rebind.interface])
    return arguments


def _run_privileged_helper(
    host: Host,
    *,
    install_files: dict[str, str],
    remove_filenames: Sequence[str],
    filenames: tuple[str, ...],
    hid_changes: Sequence[HidBindingChange] = (),
    usb_rebinds: Sequence[UsbRebind] = (),
    trigger: str,
    cancelled: str,
    unauthorized: str,
    failed: str,
    warning_text: str | None = None,
) -> InstallResult:
    """Ejecuta el helper estático una sola vez, con autenticación polkit."""
    pkexec = host.which("pkexec")
    if not pkexec:
        raise HostError(
            tr(
                "No se encontró pkexec. Instalá polkit (en Fedora: sudo dnf install "
                "polkit) o ejecutá la aplicación como root."
            )
        )

    try:
        stage = host.stage_files(
            {_HELPER_NAME: _helper_source(), **install_files}
        )
    except OSError as exc:
        raise HostError(
            tr("No se pudo preparar el archivo temporal: {error}", error=exc)
        ) from exc
    try:
        helper = stage / _HELPER_NAME
        host.make_executable(helper)
        arguments = _helper_arguments(
            RULES_DIR,
            trigger,
            stage,
            install_files,
            remove_filenames,
            hid_changes,
            usb_rebinds,
        )
        result = host.run(
            [pkexec, str(helper), *arguments],
            timeout=600,
        )
        if result.returncode != 0:
            detail = (result.stderr or result.stdout).strip()
            suffix = f"\n{detail}" if detail else ""
            if result.returncode == _POLKIT_CANCELLED:
                raise HostError(tr(cancelled))
            if result.returncode == _POLKIT_NOT_AUTHORIZED:
                raise HostError(tr(unauthorized) + suffix)
            if result.returncode == _POLKIT_ERROR:
                raise HostError(
                    tr("pkexec no pudo iniciar la autenticación.") + suffix
                )
            raise HostError(
                tr(failed, code=result.returncode) + suffix
            )
        reloaded = host.which("udevadm") is not None
        warning = None
        if not reloaded and warning_text:
            warning = tr(warning_text)
        return InstallResult(
            filenames=filenames,
            used_pkexec=True,
            reloaded=reloaded,
            trigger=trigger,
            warning=warning,
        )
    finally:
        host.cleanup_stage(stage)


def _install_with_pkexec(
    host: Host, files: dict[str, str], trigger: str
) -> InstallResult:
    return _run_privileged_helper(
        host,
        install_files=files,
        remove_filenames=(),
        filenames=tuple(files),
        trigger=trigger,
        cancelled="Autenticación cancelada. No se instaló nada.",
        unauthorized="polkit no autorizó la operación. No se instaló nada.",
        failed="La instalación falló (código {code}).",
        warning_text=(
            "La regla se instaló, pero no se encontró udevadm para recargarla."
        ),
    )


def install_rule_files(
    host: Host,
    files: dict[str, str],
    *,
    trigger: str = "change",
) -> InstallResult:
    """Instala uno o más archivos en ``/etc/udev/rules.d``.

    ``files`` es un diccionario ``nombre_de_archivo -> contenido``.  Los
    nombres se validan antes de pasarlos a root.
    """
    if not files:
        raise ValueError(tr("No hay reglas para instalar."))
    if trigger not in {"change", "add"}:
        raise ValueError(
            tr("Trigger de udev no válido: {trigger!r}", trigger=trigger)
        )
    for filename in files:
        validate_rule_filename(filename)

    if os.geteuid() == 0 and not host.in_flatpak:
        return _install_as_root(host, files, trigger)
    return _install_with_pkexec(host, files, trigger)


def _apply_as_root(
    host: Host,
    install_files: dict[str, str],
    remove_filenames: list[str],
    hid_changes: Sequence[HidBindingChange],
    usb_rebinds: Sequence[UsbRebind],
    trigger: str,
) -> InstallResult:
    installed: list[str] = []
    try:
        os.makedirs(RULES_DIR, exist_ok=True)
        for filename in remove_filenames:
            validate_rule_filename(filename)
            try:
                os.unlink(os.path.join(RULES_DIR, filename))
            except FileNotFoundError:
                pass
        for filename, content in install_files.items():
            validate_rule_filename(filename)
            target = os.path.join(RULES_DIR, filename)
            temporary = os.path.join(RULES_DIR, f".{filename}.tmp")
            with open(temporary, "w", encoding="utf-8") as handle:
                handle.write(content)
            os.chmod(temporary, 0o644)
            os.replace(temporary, target)
            installed.append(filename)
    except OSError as exc:
        raise HostError(
            tr(
                "No se pudo escribir en {directory}: {error}",
                directory=RULES_DIR,
                error=exc,
            )
        ) from exc
    _restorecon(host)
    try:
        _apply_hid_bindings(hid_changes)
        _apply_usb_rebinds(usb_rebinds)
    except OSError as exc:
        raise HostError(
            tr(
                "No se pudo cambiar el estado de los dispositivos HID/USB: "
                "{error}",
                error=exc,
            )
        ) from exc
    reloaded = _run_udevadm_local(host, trigger)
    return InstallResult(
        filenames=tuple(installed),
        used_pkexec=False,
        reloaded=reloaded,
        trigger=trigger,
        warning=None
        if reloaded
        else tr("La regla se instaló, pero no se pudo ejecutar udevadm para recargarla."),
    )


def _apply_with_pkexec(
    host: Host,
    install_files: dict[str, str],
    remove_filenames: list[str],
    hid_changes: Sequence[HidBindingChange],
    usb_rebinds: Sequence[UsbRebind],
    trigger: str,
) -> InstallResult:
    return _run_privileged_helper(
        host,
        install_files=install_files,
        remove_filenames=remove_filenames,
        filenames=tuple(install_files),
        hid_changes=hid_changes,
        usb_rebinds=usb_rebinds,
        trigger=trigger,
        cancelled="Autenticación cancelada. No se cambió nada.",
        unauthorized="polkit no autorizó la operación. No se cambió nada.",
        failed="No se pudieron aplicar los cambios (código {code}).",
        warning_text=(
            "La regla se instaló, pero no se encontró udevadm para recargarla."
        ),
    )


def apply_rule_changes(
    host: Host,
    install_files: dict[str, str],
    remove_filenames: list[str],
    *,
    hid_changes: Sequence[HidBindingChange] = (),
    usb_rebinds: Sequence[UsbRebind] = (),
    trigger: str = "change",
) -> InstallResult:
    """Aplica reglas, bindings HID y rebinds USB en una autenticación."""
    if (
        not install_files
        and not remove_filenames
        and not hid_changes
        and not usb_rebinds
    ):
        raise ValueError(tr("No hay cambios para aplicar."))
    if trigger not in {"change", "add"}:
        raise ValueError(
            tr("Trigger de udev no válido: {trigger!r}", trigger=trigger)
        )
    for filename in install_files:
        validate_rule_filename(filename)
    for filename in remove_filenames:
        validate_rule_filename(filename)
    for change in hid_changes:
        change.validate()
    for rebind in usb_rebinds:
        rebind.validate()

    if os.geteuid() == 0 and not host.in_flatpak:
        return _apply_as_root(
            host,
            install_files,
            remove_filenames,
            hid_changes,
            usb_rebinds,
            trigger,
        )
    return _apply_with_pkexec(
        host,
        install_files,
        remove_filenames,
        hid_changes,
        usb_rebinds,
        trigger,
    )


def _remove_as_root(host: Host, filenames: list[str]) -> InstallResult:
    removed: list[str] = []
    for filename in filenames:
        validate_rule_filename(filename)
        target = os.path.join(RULES_DIR, filename)
        try:
            os.unlink(target)
            removed.append(filename)
        except FileNotFoundError:
            continue
        except OSError as exc:
            raise HostError(
                tr(
                    "No se pudo eliminar {path}: {error}",
                    path=target,
                    error=exc,
                )
            ) from exc
    reloaded = _run_udevadm_local(host, "change")
    return InstallResult(
        filenames=tuple(removed),
        used_pkexec=False,
        reloaded=reloaded,
        warning=None if reloaded else tr("No se pudo ejecutar udevadm."),
    )


def _remove_with_pkexec(host: Host, filenames: list[str]) -> InstallResult:
    return _run_privileged_helper(
        host,
        install_files={},
        remove_filenames=filenames,
        filenames=tuple(filenames),
        trigger="change",
        cancelled="Autenticación cancelada. No se eliminó nada.",
        unauthorized="polkit no autorizó la operación. No se eliminó nada.",
        failed="No se pudieron eliminar las reglas (código {code}).",
    )


def remove_rule_files(host: Host, filenames: list[str]) -> InstallResult:
    """Elimina reglas de ``/etc/udev/rules.d`` y recarga udev."""
    if not filenames:
        raise ValueError(tr("No hay reglas para eliminar."))
    for filename in filenames:
        validate_rule_filename(filename)
    if os.geteuid() == 0 and not host.in_flatpak:
        return _remove_as_root(host, filenames)
    return _remove_with_pkexec(host, filenames)
