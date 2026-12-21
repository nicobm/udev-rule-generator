# Handoff

## Dónde está el port

- Workspace de Cargo en la raíz: `src/core`, `src/gui`.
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


## Pendientes conocidos

- La GUI se probó arrancando el binario en la sesión gráfica; falta pulir el
  arrastre animado de tarjetas (la versión Python lo tiene, el port solo
  respeta el orden guardado).
- `rustfmt`/`clippy` se instalaron con `rustup component add`; en un entorno
  nuevo hacen falta esos componentes.
