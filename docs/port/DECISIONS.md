# ADRs del port a Rust

Decisiones tomadas durante la traducción de `python/` a `src/` (Rust).

## ADR-001: Python queda como referencia, el port vive en `src/`

Status: accepted (2026-12-07) — superseded by ADR-006

Context: el repositorio tenía todo el paquete Python bajo `src/` (`core`,
`gui`, `tests`, `tools`). El pedido fue que el código Rust viva en un
directorio `src/` en la raíz.

Decision: el árbol Python se movió a `python/`; `src/` es ahora un workspace
de Cargo con tres crates:

- `src/core` — `udev-rule-generator-core` (lógica sin GTK).
- `src/cli` — `udev-rule-generator` (interfaz de terminal).
- `src/gui` — `udev-rule-generator-gui` (GTK4/libadwaita).

Consequences: `pyproject.toml`, el manifiesto y las rutas de la documentación
apuntan a `python/`. La implementación original sigue ejecutable y es el oráculo
de las pruebas diferenciales.

## ADR-002: Misma semántica visible, mismos textos

Status: accepted (2026-12-07)

Context: la app tiene interfaz bilingüe (español/inglés) y mensajes de error
que la gente ve y copia en los reportes.

Decision: los textos, el formato de `--help` (incluido el corte de línea de
argparse), los códigos de salida (0, 1, 2, 130) y los archivos JSON
(`devices.json`, `external_rules.json`, copias `.tar.gz`) se conservan byte a
byte siempre que sea posible. La tabla de traducción se genera desde
`agent_tools/i18n-es-en.json` (`agent_tools/tools/gen_i18n.py`).

Consequences: `agent_tools/test_build.py` compara stdout/stderr/código de
salida de la CLI de Rust contra las salidas grabadas del original, con
comandos del host falsos.

## ADR-003: GTK4 + libadwaita con `gtk4-rs`/`libadwaita-rs`

Status: accepted (2026-12-07)

Context: la GUI original es GTK4/libadwaita (PyGObject). Cambiar de toolkit
cambiaría el aspecto, los diálogos de polkit y la integración con GNOME.

Decision: el port usa los bindings oficiales `gtk4` 0.9 y `libadwaita` 0.7
(feature `v1_5`). Se mantienen las acciones de la aplicación, el menú, los
toasts, las notificaciones, la detección por `udevadm monitor`, los diálogos de
dispositivos ocultos/reglas/test y la exportación/importación de copias.

Consequences: compilar requiere las cabeceras `gtk4-devel` y
`libadwaita-devel`. El arrastre para reordenar tarjetas y algunos efectos de
hover de la versión Python se simplificaron: el orden guardado se respeta al
listar, pero no hay animación de arrastre.

## ADR-004: El manifiesto Flatpak instala binarios ya compilados

Status: accepted (2026-12-07) — superseded by ADR-006 (las rutas de datos cambiaron)

Context: compilar Rust dentro de `flatpak-builder` exigiría vendorizar todas
las dependencias de Cargo o depender de una extensión del SDK, y el sandbox no
tiene red.

Decision: `build.py` compila el workspace en el host/Toolbx (`cargo build
--release`), copia los binarios a `build-bin/` y el manifiesto los instala en
`/app/bin`. Los datos que la app necesita en tiempo de ejecución (ZIPs de
reglas, `privileged-helper`, iconos) se siguen instalando desde `python/` y
`preset-data/`.

Consequences: el build del Flatpak necesita `cargo`, `gcc` y las cabeceras GTK
en el Toolbx; `build.py` las instala con `dnf`. No hace falta `cargo vendor`.

## ADR-005: Errores como `Result<_, String>` en la lógica

Status: accepted (2026-12-07)

Context: Python usa excepciones (`ValueError`, `HostError`, `BackupError`,
`OSError`) y la CLI las convierte a `error: …` con código 1.

Decision: las funciones del crate `core` devuelven `Result<T, String>` con el
mensaje ya traducido (o `Result<T, HostError>` donde el tipo importa). La CLI
decide el código de salida; los errores de argumentos siguen siendo código 2
con la línea de uso.

Consequences: los mensajes no cambian y el flujo de la GUI puede mostrar el
texto tal cual en un `Adw.AlertDialog`.

## ADR-006: Solo quedan `build.py` y `agent_tools/` de Python

Status: accepted (2026-12-07) — reemplaza ADR-001

Context: el port está terminado y verificado. Mantener la implementación
Python completa duplicaba el código y confundía sobre cuál es la aplicación.
El pedido fue conservar únicamente `build.py` (instalador Flatpak) y los
scripts de prueba/herramientas de Python.

Decision: se eliminó `python/` (core, gui y pyproject). Quedan:

- `build.py` en la raíz.
- `agent_tools/test_build.py` con las salidas grabadas en
  `agent_tools/golden/cli.json`, los fixtures, la tabla `i18n-es-en.json` y
  las herramientas (`gen_i18n.py`, `pin_manifest_sources.py`).
- `agent_tools/tests/` con la suite Python original como referencia (no
  ejecutable sin el código retirado).
- `data/` con lo que la app necesita en ejecución: `privileged-helper`,
  iconos, `.desktop` y metainfo.

El manifiesto pasó a YAML (`io.github.nicobm.UdevRuleGenerator.yml`).

Consequences: `tests/test_build.py` ya no compara contra Python en vivo;
compara contra las salidas grabadas, que fueron verificadas contra el original
antes de borrarlo. `agent_tools/tools/gen_i18n.py` genera la tabla de Rust
desde el JSON conservado.
