#!/usr/bin/env python3
"""Fija los ZIP de reglas externas que descarga el manifiesto Flatpak.

La aplicación no tiene actualizador y nunca usa la red: ``flatpak-builder``
descarga el ZIP de cada proyecto durante la compilación, verifica su SHA-256 y
lo deja dentro de la aplicación instalada. Esta herramienta (solo para
mantenedores) baja los ZIP actuales, valida las reglas que contienen y
reescribe las fuentes y sus sumas en el manifiesto YAML.

Uso:
    python3 agent_tools/tools/pin_manifest_sources.py
    python3 agent_tools/tools/pin_manifest_sources.py --check
"""

from __future__ import annotations

import argparse
import hashlib
import io
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = ROOT / "io.github.nicobm.UdevRuleGenerator.yml"
DEST = "preset-data"
USER_AGENT = "udev-rule-generator-manifest"
MAX_ARCHIVE_BYTES = 50_000_000

ALLOWED_HOSTS = frozenset({"github.com", "codeberg.org", "codeload.github.com"})

PRESETS = (
    {
        "id": "steam-devices",
        "url": (
            "https://github.com/ValveSoftware/steam-devices/"
            "archive/refs/tags/v1.0.0.61.zip"
        ),
        "zip_name": "steam-devices.zip",
        "prefix": "steam-devices",
        "markers": ("steam-input.rules", "steam-vr.rules"),
    },
    {
        "id": "game-devices-udev",
        "url": (
            "https://codeberg.org/fabiscafe/game-devices-udev/"
            "archive/1.1.zip"
        ),
        "zip_name": "game-devices-udev.zip",
        "prefix": "game-devices-udev",
        "markers": ("-gdu.rules", "uinput-dev-early-creation.rules"),
    },
    {
        "id": "joystick-blacklist",
        "url": (
            "https://github.com/denilsonsa/udev-joystick-blacklist/"
            "archive/1c5c9ccb69ea4ae42251aaa4c5a40a54766e6551.zip"
        ),
        "zip_name": "udev-joystick-blacklist.zip",
        "prefix": "udev-joystick-blacklist",
        "markers": ("these-are-not-joysticks",),
    },
)

ALLOWED_RUN_LINES = frozenset(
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
EXECUTABLE_RULE_KEY = re.compile(
    r"(?:^|,\s*)(?:RUN(?:\{[^}]*\})?|PROGRAM|IMPORT(?:\{[^}]*\})?)\s*\+?="
)


def fetch(url: str) -> bytes:
    """Download a ZIP from an allowlisted HTTPS host."""
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme != "https" or parsed.hostname not in ALLOWED_HOSTS:
        raise RuntimeError(f"Unexpected source host: {url}")
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(request, timeout=90) as response:
        final_url = urllib.parse.urlparse(response.geturl())
        if (
            final_url.scheme != "https"
            or final_url.hostname not in ALLOWED_HOSTS
        ):
            raise RuntimeError(f"Unexpected final URL: {response.geturl()}")
        if response.status != 200:
            raise RuntimeError(f"HTTP {response.status} for {url}")
        data = response.read(MAX_ARCHIVE_BYTES + 1)
    if len(data) > MAX_ARCHIVE_BYTES:
        raise RuntimeError(f"File too large: {url}")
    return data


def validate_archive(data: bytes, preset: dict) -> None:
    """Acepta el ZIP solo si trae reglas del paquete y ninguna ejecutable."""
    try:
        archive = zipfile.ZipFile(io.BytesIO(data))
    except zipfile.BadZipFile as exc:
        raise RuntimeError(f"Not a ZIP: {preset['zip_name']}") from exc
    rules = [
        info
        for info in archive.infolist()
        if not info.is_dir() and info.filename.endswith(".rules")
    ]
    if not rules:
        raise RuntimeError(f"No .rules files in {preset['zip_name']}")
    names = [Path(info.filename).name.casefold() for info in rules]
    if not any(
        marker.casefold() in name
        for marker in preset["markers"]
        for name in names
    ) and not any(
        name.startswith(preset["prefix"].casefold()) for name in names
    ):
        roots = {
            info.filename.split("/", 1)[0].casefold()
            for info in archive.infolist()
            if "/" in info.filename
        }
        if not any(
            root.startswith(preset["prefix"].casefold()) for root in roots
        ):
            raise RuntimeError(
                f"Archive does not look like {preset['id']}"
            )
    for info in rules:
        if info.file_size > 1_000_000:
            raise RuntimeError(f"Rule too large: {info.filename}")
        text = archive.read(info).decode("utf-8", errors="replace")
        for line in text.splitlines():
            stripped = line.strip()
            if (
                not stripped
                or stripped.startswith("#")
                or stripped in ALLOWED_RUN_LINES
            ):
                continue
            if EXECUTABLE_RULE_KEY.search(stripped):
                raise RuntimeError(
                    f"Executable rule in {info.filename}: {stripped}"
                )


def zip_entries() -> list[dict]:
    """Build the manifest file sources for every upstream ZIP."""
    entries: list[dict] = []
    for preset in PRESETS:
        data = fetch(preset["url"])
        validate_archive(data, preset)
        entries.append(
            {
                "type": "file",
                "url": preset["url"],
                "sha256": hashlib.sha256(data).hexdigest(),
                "dest": DEST,
                "dest-filename": preset["zip_name"],
            }
        )
    return entries


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="only report whether the manifest is current; write nothing",
    )
    args = parser.parse_args()

    original = MANIFEST.read_text(encoding="utf-8")
    manifest = yaml.safe_load(original)
    module = next(
        item
        for item in manifest["modules"]
        if item.get("name") == "udev-rule-generator"
    )
    directory_sources = [
        source
        for source in module["sources"]
        if source.get("dest") != DEST
    ]
    try:
        entries = zip_entries()
    except (
        urllib.error.URLError,
        TimeoutError,
        RuntimeError,
        OSError,
        ValueError,
    ) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    module["sources"] = [*directory_sources, *entries]
    updated = yaml.safe_dump(
        manifest,
        sort_keys=False,
        allow_unicode=True,
        default_flow_style=False,
        indent=2,
        width=4096,
    )
    if updated == original:
        print(f"{MANIFEST.name} is up to date ({len(entries)} sources).")
        return 0
    if args.check:
        print(
            f"{MANIFEST.name} differs from upstream; "
            "run without --check to update it.",
            file=sys.stderr,
        )
        return 1

    MANIFEST.write_text(updated, encoding="utf-8")
    print(f"Updated {MANIFEST.name} ({len(entries)} sources).")
    print("Review the diff before committing.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
