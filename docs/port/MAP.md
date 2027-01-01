# Mapa del port a Rust

Estado: **completo**. La app nativa es el workspace de `src/` (solo Rust).
La implementación Python y los scripts de prueba antiguos se retiraron; la
tabla i18n y su generador viven en `tools/` (`i18n-es-en.json` y
`tools/src/bin/gen_i18n.rs`).

## Unidades

| Unidad | Crate / archivo | Estado | Verificación |
| --- | --- | --- | --- |
| i18n (detección + tabla es→en) | `src/core/src/i18n.rs`, `i18n_data.rs` | hecho | tests Rust + `--help` idéntico en ambos idiomas |
| host (subprocess, staging) | `src/core/src/host.rs` | hecho | tests Rust |
| devices (udevadm/proc, agrupación) | `src/core/src/devices.rs` | hecho | tests Rust, `--list`/`--json` diferencial |
| rules (generación/validación) | `src/core/src/rules.rs` | hecho | tests Rust, `--device --dry-run` diferencial |
| userconfig / installed / steam / uinput | `src/core/src/{userconfig,installed,steam,uinput}.rs` | hecho | tests Rust |
| presets (ZIP/TAR.GZ, descubrimiento) | `src/core/src/presets.rs` | hecho | tests Rust (ZIP en memoria) |
| external (archivos retenidos) | `src/core/src/external.rs` | hecho | tests Rust |
| privileged (pkexec + helper) | `src/core/src/privileged.rs` | hecho | tests Rust, instalación con pkexec falso |
| known (devices.json, fusión, reconciliación) | `src/core/src/known.rs` | hecho | tests Rust |
| backup (.tar.gz export/import) | `src/core/src/backup.rs` | hecho | tests Rust, diferencial export/import |
| power (authorized / port disable) | `src/core/src/power.rs` | hecho | tests Rust |
| monitor (udevadm monitor) | `src/core/src/monitor.rs` | hecho | tests Rust |
| GUI (ventana, tarjetas, presets, diálogos) | `src/gui/src/*.rs` | hecho | arranque Wayland + tests headless de SVG/framebuffer + `cargo test` |

## Verificación

- `cargo test --workspace` — 87 tests (72 core + 15 GUI).
- `cargo clippy --workspace --all-targets -- -D warnings`.
- `cargo build --release --workspace`.
- `cargo fmt` no está instalado en el entorno de verificación.
- `docs/port/DEPENDENCIES.md` registra la auditoría de dependencias no-Rust.

## Fuera de alcance

- Reordenar tarjetas con arrastre animado en la GUI (el orden guardado se
  respeta, sin la animación de la versión Python).
