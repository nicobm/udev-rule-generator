# Handoff

## Dónde está el port

- Workspace de Cargo en la raíz: `src/core`, `src/cli`, `src/gui`.
- Python retirado: solo quedan `build.py` y `agent_tools/` (tests, goldens y tools).
- `docs/port/MAP.md` tiene el estado por unidad; `DECISIONS.md` los ADR;
  `GLOSSARY.md` los nombres; `RULES.md` los acuerdos.

## Pruebas

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
python3 -m pytest agent_tools -q
```

`agent_tools/test_build.py` compila el workspace y compara la CLI de Rust
contra las salidas grabadas en `agent_tools/golden/cli.json`, en 32 pruebas
(goldens del CLI, capturas reales y apertura de cada diálogo) con `udevadm`,
`pkexec`, `lsusb`, `pgrep` y `flatpak` falsos.

## Pendientes conocidos

- La GUI se probó arrancando el binario en la sesión gráfica; falta pulir el
  arrastre animado de tarjetas (la versión Python lo tiene, el port solo
  respeta el orden guardado).
- El Flatpak no se pudo construir en este entorno (`flatpak-builder` no está
  instalado): `build.py` compila los binarios y el manifiesto los empaqueta,
  pero falta validarlo con `python3 build.py` en una máquina con Flatpak.
- `rustfmt`/`clippy` se instalaron con `rustup component add`; en un entorno
  nuevo hacen falta esos componentes.
