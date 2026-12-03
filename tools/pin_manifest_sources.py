#!/usr/bin/env python3
"""Pin the external rule ZIPs downloaded by the Flatpak manifest.

The application has no updater and never uses the network:
``flatpak-builder`` downloads the ZIP of each upstream project during the
build, verifies its SHA-256, and keeps it inside the installed application.
This development-only tool fetches the current ZIPs, validates the rules they
contain, and rewrites the manifest sources and their checksums so the next
build pins the reviewed versions.

Usage:
  python3 tools/pin_manifest_sources.py
  python3 tools/pin_manifest_sources.py --check
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from udev_rule_generator.presets import (  # noqa: E402
    ALLOWED_HOSTS,
    MAX_ARCHIVE_BYTES,
    PRESETS,
    discover_archive,
)

MANIFEST = ROOT / "io.github.nicobm.UdevRuleGenerator.json"
DEST = "preset-data"
USER_AGENT = "udev-rule-generator-manifest"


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


def zip_entries() -> list[dict]:
    """Build the manifest file sources for every upstream ZIP."""
    entries: list[dict] = []
    for preset in PRESETS:
        data = fetch(preset.url)
        discovery = discover_archive(data, preset)
        if not discovery.files:
            raise RuntimeError(f"No usable rules in {preset.zip_name}")
        entries.append(
            {
                "type": "file",
                "url": preset.url,
                "sha256": hashlib.sha256(data).hexdigest(),
                "dest": DEST,
                "dest-filename": preset.zip_name,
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
    manifest = json.loads(original)
    module = next(
        item
        for item in manifest["modules"]
        if item["name"] == "udev-rule-generator"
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
    updated = json.dumps(manifest, indent=4, ensure_ascii=False) + "\n"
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
