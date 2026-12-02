"""Paquetes opcionales de reglas udev descargadas desde sus proyectos.

Las reglas provienen de ``steam-devices`` de Valve y de
``game-devices-udev`` de Fabian Bornschein (fabiscafe), ambos bajo licencia
MIT, y de ``udev-joystick-blacklist`` de Denilson Figueiredo de Sá, de
dominio público.

La aplicación no incluye copias: cada paquete se descarga por HTTPS desde su
origen cuando el usuario activa su interruptor o lo actualiza, se valida y
recién entonces se instala con permisos de administrador.
"""

from __future__ import annotations

import re
import socket
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from typing import Iterable

from . import (
    GAME_DEVICES_URL,
    JOYSTICK_BLACKLIST_URL,
    STEAM_DEVICES_URL,
    __version__,
)
from .i18n import tr

STEAM_RAW = "https://raw.githubusercontent.com/ValveSoftware/steam-devices/master/"
GAME_DEVICES_RAW = (
    "https://codeberg.org/fabiscafe/game-devices-udev/raw/branch/main/src/"
)
JOYSTICK_BLACKLIST_RAW = (
    "https://raw.githubusercontent.com/denilsonsa/udev-joystick-blacklist/"
    "master/after_kernel_4_9/"
)

# Solo se descargan archivos de estos hosts, siempre por HTTPS.
ALLOWED_HOSTS = frozenset({"raw.githubusercontent.com", "codeberg.org"})
MAX_DOWNLOAD_BYTES = 1_000_000
DOWNLOAD_TIMEOUT = 20
DOWNLOAD_WORKERS = 6
USER_AGENT = f"udev-rule-generator/{__version__}"

# Separa la cabecera que agrega la aplicación del texto original. No se
# traduce para poder comparar instalaciones hechas en otro idioma.
BODY_MARKER = "# --- udev-rule-generator: original rules ---"

# Valve's Steam rules need one well-known command.  Everything else that could
# execute a program from a compromised upstream repository is rejected.
_ALLOWED_RUN_LINES = frozenset(
    {
        (
            'KERNEL=="input*", ATTRS{name}=="Lic Pro Controller", '
            'RUN{program}+="/bin/sh -c \'udevadm test-builtin uaccess '
            '/sys/%p/../../hidraw/hidraw*\'"'
        ),
        (
            'ACTION!="remove", KERNEL=="input*", '
            'ATTRS{name}=="Lic Pro Controller", '
            'RUN{program}+="/bin/sh -c \'udevadm test-builtin uaccess '
            '/sys/%p/../../hidraw/hidraw*\'"'
        ),
    }
)
_EXECUTABLE_RULE_KEY = re.compile(
    r"(?:^|,\s*)(?:RUN(?:\{[^}]*\})?|PROGRAM|IMPORT(?:\{[^}]*\})?)"
    r"\s*\+?="
)


class PresetDownloadError(Exception):
    """No se pudo descargar o validar un paquete de reglas externas."""


class PresetOfflineError(PresetDownloadError):
    """No hay conexión a internet o el servidor no responde."""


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
    """Una regla preconfigurada descargable."""

    id: str
    title: str
    description: str
    source: str
    install_name: str
    url: str
    category: str = "steam"
    trigger: str = "change"
    license: str = "MIT"
    upstream: str = STEAM_DEVICES_URL


STEAM: tuple[Preset, ...] = (
    Preset(
        id="steam-input",
        title="Steam Input (Valve)",
        description=tr(
            "Permisos de Valve para Steam Controller, DualShock/DualSense, "
            "mandos de Nintendo y otros dispositivos compatibles con Steam."
        ),
        source="60-steam-input.rules",
        install_name="71-steam-input.rules",
        url=f"{STEAM_RAW}60-steam-input.rules",
    ),
    Preset(
        id="steam-vr",
        title="SteamVR (Valve)",
        description=tr(
            "Permisos de Valve para visores y controladores de SteamVR: "
            "Vive, Valve Index, Bigscreen Beyond y otros."
        ),
        source="60-steam-vr.rules",
        install_name="71-steam-vr.rules",
        url=f"{STEAM_RAW}60-steam-vr.rules",
    ),
)

_GAME_DEVICE_RULES = (
    "8bitdo-gdu.rules",
    "alpha_imaging_technology_co-gdu.rules",
    "astro_gaming-gdu.rules",
    "betop-gdu.rules",
    "bigscreen-gdu.rules",
    "cypress_semiconductor_corp-gdu.rules",
    "google-gdu.rules",
    "hori-gdu.rules",
    "htc-gdu.rules",
    "logitech-gdu.rules",
    "mad_catz-gdu.rules",
    "microsoft-gdu.rules",
    "nacon-gdu.rules",
    "nintendo-gdu.rules",
    "nvidia-gdu.rules",
    "pdp-gdu.rules",
    "personal_communication_systems_inc-gdu.rules",
    "pid_codes-gdu.rules",
    "powera-gdu.rules",
    "raspberry_pi_ltd-gdu.rules",
    "razer-gdu.rules",
    "saitek-gdu.rules",
    "sony-gdu.rules",
    "thrustmaster-gdu.rules",
    "uinput-dev-early-creation.rules",
    "valve-gdu.rules",
    "vkb_sim-gdu.rules",
    "zeroplus_technology_corporation-gdu.rules",
)

GAME_DEVICES: tuple[Preset, ...] = tuple(
    Preset(
        id=source.removesuffix("-gdu.rules").removesuffix(".rules"),
        title=source.removesuffix("-gdu.rules").removesuffix(".rules")
        .replace("_", " ")
        .title(),
        description="",
        source=source,
        install_name=f"71-{source}",
        url=f"{GAME_DEVICES_RAW}{source}",
        category="game-devices",
        trigger="add",
        upstream=GAME_DEVICES_URL,
    )
    for source in _GAME_DEVICE_RULES
)

JOYSTICK_BLACKLIST: tuple[Preset, ...] = (
    Preset(
        id="joystick-blacklist",
        title="udev-joystick-blacklist",
        description=tr(
            "Evita que teclados, ratones, tabletas y controladores de LED "
            "que el kernel expone como joysticks aparezcan como mandos."
        ),
        source="51-these-are-not-joysticks.rules",
        install_name="65-these-are-not-joysticks.rules",
        url=f"{JOYSTICK_BLACKLIST_RAW}51-these-are-not-joysticks.rules",
        category="joystick-blacklist",
        trigger="change",
        license="Public domain",
        upstream=JOYSTICK_BLACKLIST_URL,
    ),
)

PRESETS: tuple[Preset, ...] = STEAM + GAME_DEVICES + JOYSTICK_BLACKLIST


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


def preset_filenames(presets: Iterable[Preset]) -> set[str]:
    """Devuelve los nombres finales sin descargar las reglas."""
    return {preset.install_name for preset in presets}


def _check_url(url: str, *, name: str) -> None:
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme != "https" or parsed.hostname not in ALLOWED_HOSTS:
        raise PresetDownloadError(
            tr(
                "El origen de {name} no es un servidor HTTPS permitido.",
                name=name,
            )
        )


def _offline(exc: BaseException) -> bool:
    reason = getattr(exc, "reason", exc)
    return isinstance(
        reason,
        (
            socket.gaierror,
            socket.timeout,
            TimeoutError,
            ConnectionError,
        ),
    )


def fetch_preset_text(preset: Preset) -> str:
    """Descarga el texto original de una regla y lo valida."""
    _check_url(preset.url, name=preset.source)
    request = urllib.request.Request(
        preset.url, headers={"User-Agent": USER_AGENT}
    )
    try:
        with urllib.request.urlopen(
            request, timeout=DOWNLOAD_TIMEOUT
        ) as response:
            final_url = urllib.parse.urlparse(response.geturl())
            if (
                final_url.scheme != "https"
                or final_url.hostname not in ALLOWED_HOSTS
            ):
                raise PresetDownloadError(
                    tr(
                        "El servidor redirigió {name} a un origen no "
                        "permitido.",
                        name=preset.source,
                    )
                )
            if response.status != 200:
                raise PresetDownloadError(
                    tr(
                        "El servidor respondió {code} al descargar {name}.",
                        code=response.status,
                        name=preset.source,
                    )
                )
            data = response.read(MAX_DOWNLOAD_BYTES + 1)
    except urllib.error.HTTPError as exc:
        raise PresetDownloadError(
            tr(
                "El servidor respondió {code} al descargar {name}.",
                code=exc.code,
                name=preset.source,
            )
        ) from exc
    except urllib.error.URLError as exc:
        if _offline(exc):
            raise PresetOfflineError(
                tr(
                    "No hay conexión a internet para descargar {name}.",
                    name=preset.source,
                )
            ) from exc
        raise PresetDownloadError(
            tr(
                "No se pudo contactar el servidor para descargar {name}: "
                "{error}",
                name=preset.source,
                error=exc.reason,
            )
        ) from exc
    except (socket.timeout, TimeoutError) as exc:
        raise PresetOfflineError(
            tr(
                "El servidor no respondió a tiempo al descargar {name}.",
                name=preset.source,
            )
        ) from exc
    except OSError as exc:
        if _offline(exc):
            raise PresetOfflineError(
                tr(
                    "No hay conexión a internet para descargar {name}.",
                    name=preset.source,
                )
            ) from exc
        raise PresetDownloadError(
            tr(
                "No se pudo descargar {name}: {error}",
                name=preset.source,
                error=exc,
            )
        ) from exc

    if len(data) > MAX_DOWNLOAD_BYTES:
        raise PresetDownloadError(
            tr(
                "El archivo {name} supera el tamaño máximo permitido.",
                name=preset.source,
            )
        )
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise PresetDownloadError(
            tr(
                "El archivo {name} no es texto UTF-8 válido.",
                name=preset.source,
            )
        ) from exc
    try:
        return validate_rule_text(text, filename=preset.source)
    except ValueError as exc:
        raise PresetDownloadError(str(exc)) from exc


def build_preset_content(preset: Preset, text: str) -> str:
    """Añade la cabecera de procedencia al texto descargado."""
    header = [
        tr("# Instalado por udev-rule-generator {version}", version=__version__),
        tr("# Preconfigurada: {title}", title=preset.title),
        tr(
            "# Origen: {source} ({license})",
            source=preset.upstream,
            license=preset.license,
        ),
        tr("# Archivo original: {source}", source=preset.source),
        BODY_MARKER,
        "",
    ]
    return "\n".join(header) + text.lstrip("\n")


def preset_body(content: str) -> str:
    """Devuelve las reglas sin la cabecera que agrega la aplicación."""
    marker = f"{BODY_MARKER}\n"
    if marker in content:
        return content.split(marker, 1)[1]
    lines = content.splitlines(keepends=True)
    first = lines[0] if lines else ""
    # Instalaciones anteriores a 1.18: cabecera de cuatro líneas sin marca.
    if (
        first.startswith("# Instalado por udev-rule-generator")
        or first.startswith("# Installed by udev-rule-generator")
    ):
        return "".join(lines[4:])
    return content


def preset_is_current(installed: str | None, desired: str) -> bool:
    """Indica si lo instalado ya coincide con lo descargado."""
    if installed is None:
        return False
    return preset_body(installed).strip() == preset_body(desired).strip()


def fetch_preset_group(presets: Iterable[Preset]) -> dict[str, str]:
    """Descarga un paquete completo y lo devuelve listo para instalar.

    Los archivos se piden en paralelo; si alguno falla se descarta el
    paquete completo para no instalar reglas a medias.
    """
    items = list(presets)
    texts: dict[str, str] = {}
    workers = max(1, min(DOWNLOAD_WORKERS, len(items)))
    with ThreadPoolExecutor(max_workers=workers) as pool:
        futures = {
            preset.install_name: pool.submit(fetch_preset_text, preset)
            for preset in items
        }
        for name, future in futures.items():
            texts[name] = future.result()
    return {
        preset.install_name: build_preset_content(
            preset, texts[preset.install_name]
        )
        for preset in items
    }


def presets_trigger(presets: Iterable[Preset]) -> str:
    """``add`` si alguna regla necesita reautorizar USB; ``change`` si no."""
    if any(preset.trigger == "add" for preset in presets):
        return "add"
    return "change"
