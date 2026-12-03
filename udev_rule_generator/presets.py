"""Paquetes opcionales de reglas udev incluidas como archivos ZIP.

Las reglas provienen de ``steam-devices`` de Valve y de
``game-devices-udev`` de Fabian Bornschein (fabiscafe), ambos bajo licencia
MIT, y de ``udev-joystick-blacklist`` de Denilson Figueiredo de Sá, de
dominio público.

La aplicación no usa la red.  El manifiesto Flatpak descarga el ZIP de cada
proyecto durante la compilación, lo fija con una suma SHA-256 y lo incluye en
el paquete.  Al activar un paquete, la aplicación abre el ZIP, descubre cada
archivo ``.rules`` y lo copia a ``/etc/udev/rules.d``; al desactivarlo, borra
esos archivos.  El mismo botón permite elegir otro ZIP descargado del
repositorio y descubrir sus reglas de la misma manera.
"""

from __future__ import annotations

import io
import re
import tarfile
import zipfile
from dataclasses import dataclass
from importlib import resources
from pathlib import Path
from typing import Iterable

from . import (
    GAME_DEVICES_URL,
    JOYSTICK_BLACKLIST_URL,
    STEAM_DEVICES_URL,
    __version__,
)
from .i18n import tr
from .rules import validate_rule_filename

# ZIPs de versiones estables: una etiqueta de release o, si el proyecto no
# publica etiquetas, un commit fijo.  El manifiesto los fija con SHA-256.
STEAM_ZIP = (
    "https://github.com/ValveSoftware/steam-devices/"
    "archive/refs/tags/v1.0.0.61.zip"
)
GAME_DEVICES_ZIP = (
    "https://codeberg.org/fabiscafe/game-devices-udev/archive/1.1.zip"
)
JOYSTICK_BLACKLIST_ZIP = (
    "https://github.com/denilsonsa/udev-joystick-blacklist/"
    "archive/1c5c9ccb69ea4ae42251aaa4c5a40a54766e6551.zip"
)

# Hosts que el manifiesto Flatpak puede usar para descargar los ZIP.
ALLOWED_HOSTS = frozenset({"github.com", "codeberg.org", "codeload.github.com"})
MAX_RULE_BYTES = 1_000_000
MAX_ARCHIVE_BYTES = 50_000_000
_PACKAGE = "udev_rule_generator"

# Separa la cabecera que agrega la aplicación del texto original. No se
# traduce para poder comparar instalaciones hechas en otro idioma.
BODY_MARKER = "# --- udev-rule-generator: original rules ---"

# Valve's Steam rules need one well-known command.  Everything else that could
# execute a program from a compromised upstream repository is rejected.
_ALLOWED_RUN_LINES = frozenset(
    {
        (
            'KERNEL=="input*", '
            'ATTRS{name}=="'
            'Lic Pro Controller", '
            'RUN{program}+="/bin/sh -c '
            '\'udevadm test-builtin '
            'uaccess '
            '/sys/%p/../../hidraw/hidraw*\'"'
        ),
        (
            'ACTION!="remove", '
            'KERNEL=="input*", '
            'ATTRS{name}=="'
            'Lic Pro Controller", '
            'RUN{program}+="/bin/sh -c '
            '\'udevadm test-builtin '
            'uaccess '
            '/sys/%p/../../hidraw/hidraw*\'"'
        ),
    }
)
_EXECUTABLE_RULE_KEY = re.compile(
    r"(?:^|,\s*)(?:RUN(?:\{[^}]*\})?|PROGRAM|IMPORT(?:\{[^}]*\})?)"
    r"\s*\+?="
)
_PRIORITY_PREFIX = re.compile(r"^\d+-")


def validate_rule_text(text: str, *, filename: str = "") -> str:
    """Reject rules that can execute unexpected commands through udev."""
    if "\x00" in text:
        raise ValueError(
            tr(
                "La regla {filename!r} contiene datos binarios no permitidos.",
                filename=filename,
            )
        )
    for line_number, line in enumerate(text.splitlines(), start=1):
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if stripped in _ALLOWED_RUN_LINES:
            continue
        if _EXECUTABLE_RULE_KEY.search(stripped):
            raise ValueError(
                tr(
                    "La regla {filename!r} contiene una directiva ejecutable "
                    "no permitida en la línea {line}.",
                    filename=filename,
                    line=line_number,
                )
            )
    return text


@dataclass(frozen=True)
class Preset:
    """Un paquete de reglas externas incluido como archivo."""

    id: str
    title: str
    description: str
    zip_name: str
    prefix: str
    url: str
    archive_prefix: str = ""
    archive_markers: tuple[str, ...] = ()
    category: str = "steam"
    trigger: str = "change"
    license: str = "MIT"
    upstream: str = STEAM_DEVICES_URL


STEAM: tuple[Preset, ...] = (
    Preset(
        id="steam-devices",
        title="steam-devices",
        description=tr(
            "Permisos de Valve para Steam Controller, DualShock/DualSense, "
            "mandos de Nintendo y otros dispositivos compatibles con Steam."
        ),
        zip_name="steam-devices.zip",
        prefix="71-",
        url=STEAM_ZIP,
        archive_prefix="steam-devices",
        archive_markers=("steam-input.rules", "steam-vr.rules"),
    ),
)

GAME_DEVICES: tuple[Preset, ...] = (
    Preset(
        id="game-devices-udev",
        title="game-devices-udev",
        description=tr(
            "Reglas de la comunidad para mandos que el kernel o la regla "
            "generada por la aplicación no cubren."
        ),
        zip_name="game-devices-udev.zip",
        prefix="71-",
        url=GAME_DEVICES_ZIP,
        archive_prefix="game-devices-udev",
        archive_markers=(
            "-gdu.rules",
            "uinput-dev-early-creation.rules",
        ),
        category="game-devices",
        trigger="add",
        upstream=GAME_DEVICES_URL,
    ),
)

JOYSTICK_BLACKLIST: tuple[Preset, ...] = (
    Preset(
        id="joystick-blacklist",
        title="udev-joystick-blacklist",
        description=tr(
            "Evita que teclados, ratones, tabletas y controladores de LED "
            "que el kernel expone como joysticks aparezcan como mandos."
        ),
        zip_name="udev-joystick-blacklist.zip",
        prefix="65-",
        url=JOYSTICK_BLACKLIST_ZIP,
        archive_prefix="udev-joystick-blacklist",
        archive_markers=("these-are-not-joysticks",),
        category="joystick-blacklist",
        trigger="change",
        license="Public domain",
        upstream=JOYSTICK_BLACKLIST_URL,
    ),
)

PRESETS: tuple[Preset, ...] = STEAM + GAME_DEVICES + JOYSTICK_BLACKLIST


@dataclass(frozen=True)
class RuleDiscovery:
    """Reglas descubiertas dentro de un archivo, listas para instalar."""

    files: dict[str, str]
    skipped: tuple[tuple[str, str], ...] = ()

    @property
    def names(self) -> tuple[str, ...]:
        return tuple(self.files)


def get_preset(preset_id: str) -> Preset:
    """Busca una regla por id; lanza ``KeyError`` si no existe."""
    for preset in PRESETS:
        if preset.id == preset_id:
            return preset
    raise KeyError(
        tr("No existe la regla preconfigurada {id!r}.", id=preset_id)
    )


def select_presets(selection: str) -> list[Preset]:
    """Resuelve paquetes y alias de reglas preconfiguradas."""
    selection = selection.strip()
    result: list[Preset] = []
    for item in selection.split(","):
        item = item.strip().casefold()
        if not item:
            continue
        if item in {"steam", "valve", "steam-devices"}:
            selected = STEAM
        elif item in {
            "game-devices-udev",
            "game-devices",
            "fabiscafe",
            "gdu",
        }:
            selected = GAME_DEVICES
        elif item in {
            "joystick-blacklist",
            "udev-joystick-blacklist",
            "blacklist",
            "denilsonsa",
        }:
            selected = JOYSTICK_BLACKLIST
        elif item == "all":
            selected = PRESETS
        else:
            raise ValueError(
                tr(
                    "Selección no válida: {selection!r}. Usá steam, "
                    "game-devices-udev, udev-joystick-blacklist o all.",
                    selection=item,
                )
            )
        for preset in selected:
            if preset not in result:
                result.append(preset)
    if not result:
        raise ValueError(
            tr("No se seleccionó ninguna regla preconfigurada.")
        )
    return result


def _preset_dir():
    return (
        resources.files(_PACKAGE)
        .joinpath("data")
        .joinpath("presets")
    )


def read_bundled_zip(preset: Preset) -> bytes:
    """Devuelve el ZIP incluido en la aplicación."""
    path = _preset_dir().joinpath(preset.zip_name)
    try:
        return path.read_bytes()
    except OSError as exc:
        raise OSError(
            tr(
                "No se pudo leer el archivo incluido {name}: {error}",
                name=preset.zip_name,
                error=exc.strerror or exc,
            )
        ) from exc


_ARCHIVE_SUFFIXES = (".zip", ".tar.gz", ".tgz")


def matches_zip_name(preset: Preset, filename: str) -> bool:
    """Rechaza archivos de otro paquete o con una extensión no soportada.

    No se fija una versión: ``game-devices-udev-1.2.zip``, ``1.2.zip`` o
    ``v1.2.tar.gz`` son válidos y el contenido del archivo decide si
    realmente pertenecen a este paquete.
    """
    name = Path(filename).name.casefold()
    if not name.endswith(_ARCHIVE_SUFFIXES):
        return False
    for other in PRESETS:
        if not other.archive_prefix:
            continue
        if name.startswith(other.archive_prefix.casefold()):
            return other is preset
    return True


def _archive_entry_names(data: bytes) -> list[str]:
    buffer = io.BytesIO(data)
    if zipfile.is_zipfile(buffer):
        buffer.seek(0)
        try:
            with zipfile.ZipFile(buffer) as archive:
                return [
                    info.filename
                    for info in archive.infolist()
                    if not info.is_dir()
                ]
        except (zipfile.BadZipFile, OSError):
            return []
    try:
        with tarfile.open(fileobj=buffer, mode="r:*") as archive:
            return [
                member.name
                for member in archive.getmembers()
                if member.isfile()
            ]
    except (tarfile.TarError, OSError):
        return []


def archive_matches_preset(data: bytes, preset: Preset) -> bool:
    """Indica si el contenido del archivo corresponde al paquete.

    Se acepta cualquier versión: se reconoce por la carpeta raíz del
    proyecto (``steam-devices-…``, ``game-devices-udev-…``,
    ``udev-joystick-blacklist-…``) o por los nombres característicos de sus
    reglas.  Así un ``1.2.zip`` nuevo sigue funcionando.
    """
    if len(data) > MAX_ARCHIVE_BYTES or not preset.archive_prefix:
        return False
    names = _archive_entry_names(data)
    if not names:
        return False
    prefix = preset.archive_prefix.casefold()
    roots = {
        name.split("/", 1)[0].casefold()
        for name in names
        if "/" in name
    }
    if any(root.startswith(prefix) for root in roots):
        return True
    rules = [
        Path(name).name.casefold()
        for name in names
        if name.casefold().endswith(".rules")
    ]
    markers = {marker.casefold() for marker in preset.archive_markers}
    return any(
        marker in rule
        for marker in markers
        for rule in rules
    )


def target_rule_name(preset: Preset, source: str) -> str:
    """Nombre final de una regla descubierta dentro del archivo."""
    basename = Path(source).name
    basename = _PRIORITY_PREFIX.sub("", basename)
    if not basename.endswith(".rules"):
        basename = f"{basename}.rules"
    name = f"{preset.prefix}{basename}"
    validate_rule_filename(name)
    return name


def build_preset_content(
    preset: Preset,
    text: str,
    *,
    source_name: str | None = None,
) -> str:
    """Añade la cabecera de procedencia al texto de una regla."""
    header = [
        tr("# Instalado por udev-rule-generator {version}", version=__version__),
        tr("# Preconfigurada: {title}", title=preset.title),
        tr(
            "# Origen: {source} ({license})",
            source=preset.upstream,
            license=preset.license,
        ),
        tr(
            "# Archivo original: {source}",
            source=source_name or preset.title,
        ),
        BODY_MARKER,
        "",
    ]
    return "\n".join(header) + text.lstrip("\n")


def _is_rule_name(filename: str) -> bool:
    parts = filename.split("/")
    return filename.endswith(".rules") and "__MACOSX" not in parts


def _discover_candidates(
    data: bytes,
    preset: Preset,
) -> tuple[dict[str, list[tuple[int, str, str]]], list[tuple[str, str]]]:
    buffer = io.BytesIO(data)
    candidates: dict[str, list[tuple[int, str, str]]] = {}
    skipped: list[tuple[str, str]] = []
    entries = 0

    def skip(filename: str, reason: str) -> None:
        nonlocal entries
        entries += 1
        skipped.append((filename, reason))

    def consider(filename: str, size: int, raw: bytes) -> None:
        nonlocal entries
        entries += 1
        if size > MAX_RULE_BYTES:
            skipped.append(
                (filename, tr("supera el tamaño máximo permitido"))
            )
            return
        try:
            text = raw.decode("utf-8")
        except UnicodeDecodeError as exc:
            skipped.append((filename, str(exc)))
            return
        try:
            validate_rule_text(text, filename=filename)
        except ValueError as exc:
            skipped.append((filename, str(exc)))
            return
        try:
            install_name = target_rule_name(preset, filename)
        except ValueError as exc:
            skipped.append((filename, str(exc)))
            return
        depth = len([part for part in filename.split("/") if part])
        candidates.setdefault(install_name, []).append(
            (depth, filename, text)
        )

    if zipfile.is_zipfile(buffer):
        buffer.seek(0)
        try:
            archive = zipfile.ZipFile(buffer)
        except zipfile.BadZipFile as exc:
            raise ValueError(
                tr(
                    "El archivo {name} no es un ZIP ni un TAR.GZ válido.",
                    name=preset.title,
                )
            ) from exc
        with archive:
            for info in archive.infolist():
                if info.is_dir() or not _is_rule_name(info.filename):
                    continue
                if info.file_size > MAX_RULE_BYTES:
                    consider(info.filename, info.file_size, b"")
                    continue
                try:
                    raw = archive.read(info)
                except (zipfile.BadZipFile, RuntimeError, OSError) as exc:
                    skip(info.filename, str(exc))
                    continue
                consider(info.filename, len(raw), raw)
    else:
        buffer.seek(0)
        try:
            tar_archive = tarfile.open(fileobj=buffer, mode="r:*")
        except tarfile.TarError as exc:
            raise ValueError(
                tr(
                    "El archivo {name} no es un ZIP ni un TAR.GZ válido.",
                    name=preset.title,
                )
            ) from exc
        with tar_archive:
            for member in tar_archive.getmembers():
                if not member.isfile() or not _is_rule_name(member.name):
                    continue
                if member.size > MAX_RULE_BYTES:
                    consider(member.name, member.size, b"")
                    continue
                try:
                    handle = tar_archive.extractfile(member)
                    raw = handle.read() if handle is not None else b""
                except (tarfile.TarError, KeyError, OSError) as exc:
                    skip(member.name, str(exc))
                    continue
                consider(member.name, len(raw), raw)

    if entries == 0:
        raise ValueError(
            tr(
                "El archivo no contiene ningún archivo .rules utilizable."
            )
        )
    return candidates, skipped


def discover_archive(data: bytes, preset: Preset) -> RuleDiscovery:
    """Descubre cada ``.rules`` del ZIP o TAR.GZ y prepara su instalación.

    Las reglas que contienen directivas ejecutables se omiten.  Si un mismo
    nombre final aparece en varias carpetas, se usa la copia más específica
    (la de mayor profundidad), que es la variante recomendada por el
    proyecto; las demás se informan como omitidas.
    """
    if len(data) > MAX_ARCHIVE_BYTES:
        raise ValueError(
            tr(
                "El archivo de {name} es demasiado grande.",
                name=preset.title,
            )
        )
    candidates, skipped = _discover_candidates(data, preset)
    files: dict[str, str] = {}
    for install_name, items in candidates.items():
        items.sort(key=lambda item: (-item[0], item[1]))
        _depth, source, text = items[0]
        files[install_name] = build_preset_content(
            preset, text, source_name=source
        )
        for _other_depth, other_source, _other_text in items[1:]:
            skipped.append(
                (
                    other_source,
                    tr(
                        "otra copia de {name} dentro del archivo",
                        name=install_name,
                    ),
                )
            )
    if not files:
        raise ValueError(
            tr("El archivo no contiene reglas utilizables.")
        )
    return RuleDiscovery(files=files, skipped=tuple(skipped))


def preset_filenames(
    presets: Iterable[Preset],
    *,
    archives: dict[str, bytes] | None = None,
) -> set[str]:
    """Devuelve los nombres finales descubiertos en cada archivo."""
    names: set[str] = set()
    for preset in presets:
        data = (archives or {}).get(preset.id)
        if data is None:
            data = read_bundled_zip(preset)
        names.update(discover_archive(data, preset).names)
    return names


def preset_files(
    presets: Iterable[Preset],
    *,
    archives: dict[str, bytes] | None = None,
) -> dict[str, str]:
    """Prepara un paquete completo a partir de cada archivo.

    Si un archivo no se puede leer, se descarta el paquete completo para no
    instalar reglas a medias.
    """
    files: dict[str, str] = {}
    for preset in presets:
        data = (archives or {}).get(preset.id)
        if data is None:
            data = read_bundled_zip(preset)
        files.update(discover_archive(data, preset).files)
    return files


def presets_trigger(presets: Iterable[Preset]) -> str:
    """``add`` si alguna regla necesita reautorizar USB; ``change`` si no."""
    if any(preset.trigger == "add" for preset in presets):
        return "add"
    return "change"
