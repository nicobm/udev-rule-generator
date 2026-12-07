#!/usr/bin/env python3
"""Genera `src/core/src/i18n_data.rs` desde `agent_tools/i18n-es-en.json`.

La tabla es el mapa español→inglés que tenía la implementación original.
Se conserva como JSON para poder regenerar el archivo de Rust sin depender
de que exista el código Python de la aplicación.

Uso:
    python3 agent_tools/tools/gen_i18n.py
"""

from __future__ import annotations

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "agent_tools" / "i18n-es-en.json"
OUT = ROOT / "src" / "core" / "src" / "i18n_data.rs"


def main() -> int:
    table = json.loads(SOURCE.read_text(encoding="utf-8"))
    entries = sorted(table.items())
    lines = [
        "// Generado por agent_tools/tools/gen_i18n.py. No editar a mano.",
        "",
        "pub static EN: &[(&str, &str)] = &[",
    ]
    for es, en in entries:
        lines.append(
            f"    ({json.dumps(es, ensure_ascii=False)}, "
            f"{json.dumps(en, ensure_ascii=False)}),"
        )
    lines.append("];")
    lines.append("")
    OUT.write_text("\n".join(lines), encoding="utf-8")
    print(f"{len(entries)} entradas -> {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
