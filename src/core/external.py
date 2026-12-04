"""Archivos externos elegidos por el usuario y sus reglas instaladas.

La aplicación no descarga nada.  Cuando el usuario elige un ZIP o TAR.GZ con
el botón de carpeta, una copia queda retenida en el directorio de
configuración para poder reinstalar o desinstalar sus reglas más adelante sin
volver a abrir el selector de archivos.
"""

from __future__ import annotations

import json
import os
from pathlib import Path
from typing import Iterable

from .presets import Preset
from .userconfig import default_config_dir

STATE_FILE = "external_rules.json"
CACHE_DIR = "rulesets"
STATE_VERSION = 1


class ExternalRules:
    """Registro persistente de los archivos externos y sus reglas."""

    def __init__(self, config_dir: Path | None = None) -> None:
        self.config_dir = config_dir or default_config_dir()
        self.state_file = self.config_dir / STATE_FILE
        self.cache_dir = self.config_dir / CACHE_DIR
        self._packages = self._load()

    def _load(self) -> dict[str, dict[str, object]]:
        try:
            raw = json.loads(self.state_file.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return {}
        if not isinstance(raw, dict):
            return {}
        packages = raw.get("packages")
        if not isinstance(packages, dict):
            return {}
        return {
            key: value
            for key, value in packages.items()
            if isinstance(key, str) and isinstance(value, dict)
        }

    def _save(self) -> None:
        self.config_dir.mkdir(parents=True, exist_ok=True)
        payload = {
            "version": STATE_VERSION,
            "packages": self._packages,
        }
        temporary = self.state_file.with_suffix(".json.tmp")
        temporary.write_text(
            json.dumps(payload, indent=2, ensure_ascii=False) + "\n",
            encoding="utf-8",
        )
        os.replace(temporary, self.state_file)

    def archive_bytes(self, preset: Preset) -> bytes | None:
        """Devuelve el archivo retenido para el paquete, si existe."""
        entry = self._packages.get(preset.id)
        if not entry:
            return None
        relative = entry.get("archive")
        if not isinstance(relative, str):
            return None
        root = self.config_dir.resolve()
        path = (self.config_dir / relative).resolve()
        if root not in path.parents:
            return None
        try:
            return path.read_bytes()
        except OSError:
            return None

    def filenames(self, preset: Preset) -> list[str] | None:
        """Nombres instalados del último archivo usado, si se conocen."""
        entry = self._packages.get(preset.id)
        if not entry:
            return None
        names = entry.get("rules")
        if not isinstance(names, list):
            return None
        return [name for name in names if isinstance(name, str)]

    def store(
        self,
        preset: Preset,
        data: bytes,
        filenames: Iterable[str],
        *,
        suffix: str = ".archive",
    ) -> None:
        """Retiene el archivo elegido y registra los nombres instalados."""
        self.cache_dir.mkdir(parents=True, exist_ok=True)
        target = self.cache_dir / f"{preset.id}{suffix}"
        temporary = target.with_name(f"{target.name}.tmp")
        temporary.write_bytes(data)
        os.replace(temporary, target)
        self._packages[preset.id] = {
            "archive": str(target.relative_to(self.config_dir)),
            "rules": list(filenames),
        }
        self._save()
