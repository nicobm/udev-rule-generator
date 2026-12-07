# Mapa del port a Rust

Estado: **completo**. La app nativa es el workspace de `src/`. La implementación
Python se retiró; quedan `build.py` y `agent_tools/` (tests, goldens y tools).

## Unidades

| Unidad | Crate / archivo | Estado | Verificación |
| --- | --- | --- | --- |
| i18n (detección + tabla es→en) | `src/core/src/i18n.rs`, `i18n_data.rs` | hecho | tests Rust + `--help` idéntico en ambos idiomas |
| host (subprocess, Flatpak, staging) | `src/core/src/host.rs` | hecho | tests Rust, CLI diferencial |
| devices (udevadm/proc, agrupación) | `src/core/src/devices.rs` | hecho | tests Rust, `--list`/`--json` diferencial |
| rules (generación/validación) | `src/core/src/rules.rs` | hecho | tests Rust, `--device --dry-run` diferencial |
| userconfig / installed / steam / uinput | `src/core/src/{userconfig,installed,steam,uinput}.rs` | hecho | tests Rust |
| presets (ZIP/TAR.GZ, descubrimiento) | `src/core/src/presets.rs` | hecho | tests Rust (ZIP en memoria) |
| external (archivos retenidos) | `src/core/src/external.rs` | hecho | tests Rust |
| privileged (pkexec + helper) | `src/core/src/privileged.rs` | hecho | tests Rust, instalación con pkexec falso |
| known (devices.json, fusión, reconciliación) | `src/core/src/known.rs` | hecho | tests Rust, ida/vuelta con la CLI |
| backup (.tar.gz export/import) | `src/core/src/backup.rs` | hecho | tests Rust, diferencial export/import |
| power (authorized / port disable) | `src/core/src/power.rs` | hecho | tests Rust |
| monitor (udevadm monitor) | `src/core/src/monitor.rs` | hecho | tests Rust |
| CLI (argumentos, menús, acciones) | `src/core/src/cli.rs` | hecho | goldens + 36 pruebas nativas |
| GUI (ventana, tarjetas, presets, diálogos) | `src/gui/src/*.rs` | hecho | arranque manual + `cargo test` |
| empaquetado Flatpak | `build.py`, manifiesto YAML | adaptado | build de binarios + instalación de datos |

## Verificación

- `cargo test --workspace` — 63 tests (57 core + 6 GUI).
- `cargo clippy --workspace --all-targets -- -D warnings`.
- `cargo fmt --all -- --check`.
- `python3 -m pytest agent_tools -q` — pruebas nativas contra los goldens,
  capturas reales y apertura de cada diálogo.
- `agent_tools/tests/` conserva la suite original como referencia.

## Fuera de alcance

- Reordenar tarjetas con arrastre animado en la GUI (el orden guardado se
  respeta, sin la animación de la versión Python).
- Compilar el Flatpak en CI (no hay `flatpak-builder` en este entorno).
