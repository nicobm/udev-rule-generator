#!/usr/bin/env python3
"""Lanzador del CLI dentro del Flatpak."""

from __future__ import annotations

import os
import sys

BASE = "/app/lib/udev-rule-generator"


def main() -> None:
    old = os.environ.get("PYTHONPATH", "")
    os.environ["PYTHONPATH"] = BASE + (os.pathsep + old if old else "")
    python = sys.executable or "python3"
    os.execvp(python, [python, "-m", "udev_rule_generator", *sys.argv[1:]])


if __name__ == "__main__":
    main()
