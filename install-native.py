#!/usr/bin/env python3
"""Instala la app en el usuario actual, sin root.

- Instala el paquete Python con pip --user (comandos udev-rule-generator y
  udev-rule-generator-gui en ~/.local/bin).
- Instala el .desktop y el icono para que GNOME muestre nombre e icono en
  las notificaciones.

Las reglas udev se siguen instalando después con pkexec cuando uses la app.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
APP_ID = "io.github.nicobm.UdevRuleGenerator"
DATA_HOME = Path(
    os.environ.get("XDG_DATA_HOME") or (Path.home() / ".local/share")
)
BIN_HOME = Path(
    os.environ.get("XDG_BIN_HOME") or (Path.home() / ".local/bin")
)


def install_file(source: Path, destination: Path) -> None:
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, destination)
    os.chmod(destination, 0o644)


def main() -> int:
    python3 = shutil.which("python3")
    if python3 is None:
        print("error: no se encontró python3.", file=sys.stderr)
        return 1

    pip_check = subprocess.run(
        [python3, "-m", "pip", "--version"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=False,
    )
    if pip_check.returncode != 0:
        print(
            "error: falta pip. En Fedora: sudo dnf install python3-pip",
            file=sys.stderr,
        )
        return 1

    print("Instalando el paquete Python en ~/.local...")
    subprocess.run(
        [python3, "-m", "pip", "install", "--user", str(ROOT)],
        check=True,
    )

    install_file(
        ROOT / "gui" / "data" / f"{APP_ID}.desktop",
        DATA_HOME / "applications" / f"{APP_ID}.desktop",
    )
    install_file(
        ROOT / "gui" / "data" / "icons" / "hicolor" / "scalable"
        / "apps" / f"{APP_ID}.svg",
        DATA_HOME / "icons" / "hicolor" / "scalable" / "apps"
        / f"{APP_ID}.svg",
    )

    if shutil.which("update-desktop-database"):
        subprocess.run(
            ["update-desktop-database", str(DATA_HOME / "applications")],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=False,
        )
    if shutil.which("gtk-update-icon-cache"):
        subprocess.run(
            [
                "gtk-update-icon-cache",
                "-f",
                "-t",
                str(DATA_HOME / "icons" / "hicolor"),
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=False,
        )

    print()
    print("Listo.")
    print("  GUI: udev-rule-generator-gui")
    print("  CLI: udev-rule-generator")
    print()
    print(f"Asegurate de que {BIN_HOME} esté en el PATH de tu sesión.")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.returncode)
    except KeyboardInterrupt:
        raise SystemExit(130)
