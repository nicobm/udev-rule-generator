# Handoff

## Dónde está el port

- Workspace de Cargo en la raíz: `src/core`, `src/gui` y `tools`.
- No queda código Python ni scripts de shell: todo el código y los tests son
  Rust. Los datos de la app viven en `data/` y los fixtures/JSON en `tools/`.
- `docs/port/MAP.md` tiene el estado por unidad; `DECISIONS.md` los ADR;
  `GLOSSARY.md` los nombres; `RULES.md` los acuerdos; `DEPENDENCIES.md` la
  auditoría de dependencias no-Rust y el plan de esfuerzo alto.
- No hay `AGENTS.md`, `port-ledger` ni `verify-ledger` en este repositorio.

## Pruebas

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release --workspace
```

`cargo fmt` no está instalado en este entorno; no se ejecutó.

## Pendientes conocidos

- La GUI se probó arrancando el binario release en la sesión Wayland y con
  tests headless de render de SVG y framebuffer BGRA; falta pulir el arrastre
  animado de tarjetas (solo se respeta el orden guardado).
- Para eliminar del todo los build-dependencies transitivas `cc`/`pkg-config`
  de `wayland-backend`/`wayland-sys` haría falta un cliente Wayland propio o
  un cambio upstream; ver `DEPENDENCIES.md`.
- `lsusb`, `pkexec`, `udevadm`, `restorecon` y `stdbuf` siguen siendo procesos
  del sistema documentados en `DEPENDENCIES.md`.
