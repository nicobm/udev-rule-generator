# Auditoría de dependencias no-Rust

Fecha: 2027-01-01. Árbol verificado en Linux x86_64 con Rust 1.100.0.
Criterio: todo el código, tests y herramientas del repositorio es Rust; los
datos (`.svg`, `.desktop`, `.xml`, JSON, fixtures, GIF y documentación) no se
consideran dependencias de otro lenguaje. No hay `vendor/`, C/C++, Python,
JavaScript ni scripts de shell en el árbol.

## Resumen

- Código de la aplicación: Rust seguro (`#![forbid(unsafe_code)]` en los tres
  crates y en el binario).
- El workspace no contiene `AGENTS.md`, `port-ledger` ni `verify-ledger`.
- El binario release enlaza solo el runtime estándar de Rust/Linux:
  `libc.so.6`, `libm.so.6`, `libgcc_s.so.1`, `ld-linux-x86-64.so.2`.
- No hay `libwayland-client`, `libxkbcommon`, Vulkan, EGL/OpenGL, GTK,
  libadwaita, fontconfig C, libusb ni `dlopen`/`libloading`/`dlib` activos.
- El grafo de build activo contiene los crates `cc` y `pkg-config` como
  build-dependencies de `wayland-backend` y `wayland-sys`, pero sus ramas C
  están desactivadas por features y **no se ejecutan** (ver más abajo).

## Antes / después

| Componente no-Rust | Origen antes | Acción / motivo | Esfuerzo |
| --- | --- | --- | --- |
| `sh -c` con script de escaneo USB | `src/core/src/power.rs::scan_usb_power` | Eliminado: escaneo directo de sysfs con `std::fs` (`scan_with_reads`), antes solo fallback | bajo |
| `sh -c` dentro de `pkexec` para escribir sysfs | `src/core/src/power.rs::write_sysfs` | Eliminado: `pkexec` ejecuta el helper Rust propio con `--helper-write-sysfs`; valida ruta USB y valor 0/1 | medio |
| `pgrep -x steam` / `pgrep -x steamwebhelper` | `src/core/src/steam.rs` | Eliminado: lectura de `/proc/<pid>/comm` con `Host` | bajo |
| `lsusb -v -s <bus>:<addr>` | `src/core/src/power.rs::hub_port_power_switching` | Se conserva opcional: el Hub Descriptor es una transferencia de control USB (`USBDEVFS_CONTROL`) sin atributo sysfs; requiere ioctl/`unsafe` o un crate USB. Si falta, se degrada a `authorized` | alto |
| `udevadm info/control/trigger/monitor` | `devices.rs`, `privileged.rs`, `monitor.rs`, `gui/app.rs` | Se conserva: es la interfaz del servicio udev; sustituirlo implica netlink uevent, recorrido sysfs y protocolo de control de udev | alto |
| `stdbuf -oL -eL` envolviendo `udevadm monitor` | `src/core/src/monitor.rs` | Se conserva opcional: evita buffering por bloques del pipe; desaparece si el monitor pasa a netlink | medio-alto |
| `pkexec` + helper para reglas/HID/USB y sysfs | `privileged.rs`, `power.rs` | Se conserva: autenticación polkit y elevación de privilegios; no hay sustituto Rust seguro sin servicio privilegiado/setuid | alto |
| `restorecon -F` | `src/core/src/privileged.rs` | Se conserva opcional para SELinux; si no existe no hace nada. Sustituirlo requiere libselinux (C) o reetiquetado propio | alto |
| `cc` como build-dependency | `wayland-backend 0.3.17` (`build.rs`) | Permanece en `Cargo.toml`/lock activo; solo compila `log_shim.c` si se activa la feature `log`, que no está activa. `build.rs` no emite flags ni compila C | alto (requiere sustituir `wayland-client`/`wayland-backend`) |
| `pkg-config` como build-dependency | `wayland-sys 0.31.11` (`build.rs`) | Permanece en `Cargo.toml`/lock activo; solo sondea `wayland-client`/`server`/`cursor`/`egl` si se activan features `client`/`server`/`dlopen`, que no están activas. No se ejecuta `pkg-config` | alto (mismo caso) |
| `memmap2` (vía feature `memmap` de `fontdb`) | `Cargo.lock` / árbol activo | Eliminado con `default-features = false` + features `std`, `fs`, `fontconfig` | bajo |
| Backend Wayland del sistema / `libwayland-client` / `libxkbcommon` | Estado previo al commit `0a76c88` | Ya eliminado en el árbol actual: `wayland-backend` usa backend `rs` puro, teclado con `wayland-keyboard` (`wkb`). Se hicieron explícitos `default-features = false` en los crates Wayland/teclado para evitar reactivar features de sistema | bajo |
| `tiny-skia` feature `png-format` | `src/gui/Cargo.toml` | Desactivada directamente, pero `resvg 0.45.1` depende de `tiny-skia` con sus defaults y la reactiva. `png`/`flate2` activos son Rust puro (`miniz_oxide`, sin zlib C); no queda C | bajo (eliminarla del todo requiere reemplazar `resvg`) |

Nota: `target/release/udev-rule-generator-gui` antes de esta tarea era un
artefacto obsoleto (fecha 2026-12-28) que enlazaba `libxkbcommon.so.0`; no
correspondía al `Cargo.lock` ni al árbol actual. Tras `cargo clean` y rebuild
release, `ldd` solo muestra runtime estándar.

## Build-time activo (Linux)

`cargo tree -e features -i cc` y `-i pkg-config` muestran la cadena:

- `cc v1.15.0` <- build-dependency de `wayland-backend v0.3.17`
- `pkg-config v0.3.34` <- build-dependency de `wayland-sys v0.31.11`

Evidencia de que no se ejecutan en la configuración actual:

- `wayland-backend` tiene solo `feature "default"` (sin `log`); su `build.rs`
  únicamente llama a `cc::Build` dentro de `if CARGO_FEATURE_LOG`.
- `wayland-sys` tiene solo `feature "default"` (sin `client`, `server`,
  `cursor`, `egl` ni `dlopen`); su `build.rs` retorna sin hacer nada.
- Los `run/stdout` de ambos build scripts solo contienen, como mucho,
  `cargo:rustc-check-cfg=cfg(coverage)` y
  `cargo:rustc-check-cfg=cfg(unstable_coverage)`.
- No hay archivos `.o`, `.a`, `cargo:rustc-link-lib` ni
  `cargo:rustc-link-search` generados por ellos en `target/release/build`.
- `ldd` y `readelf -d` del binario no muestran `libwayland-client` ni otras
  librerías C además del runtime estándar.

Los demás build scripts del árbol activo son Rust puro (`ahash`, `crc32fast`,
`getrandom`, `libc`, `libm`, `proc-macro2`, `quote`, `rustix`, `rustversion`,
`serde`, `serde_core`, `slotmap`, `thiserror`, `typeid`, `wayland-client`,
`zerocopy`). No hay `cmake` ni `bindgen`.

## Runtime y crates con FFI interna

- Runtime estándar Linux (no eliminable en la práctica): `libc.so.6`,
  `libm.so.6`, `libgcc_s.so.1`, `ld-linux-x86-64.so.2`.
- Crates que envuelven el runtime estándar: `libc` (transitivo de `getrandom`,
  `zbus`, `tokio`, `mio`, `socket2`, `zocket`), `rustix` (syscalls Linux sin
  feature `use-libc`), `libm` (Rust puro, aunque `std` enlace `libm`).
- `wayland-backend` contiene código FFI del backend `sys` en su fuente, pero
  las features `client_system`/`server_system`/`dlopen` no están activas: se
  compila únicamente el backend `rs` en Rust puro. `wayland-sys` se compila
  sin features y no enlaza librerías.
- `wayland-keyboard`/`wkb` es Rust puro; no usa `libxkbcommon`.
- `fontdb` usa `fontconfig-parser` (Rust puro), no `libfontconfig`; ya no usa
  `memmap2`.
- `tiny-skia`, `resvg`, `usvg`, `ab_glyph` renderizan por CPU en Rust puro.
- `zbus`/`ashpd`/`tokio` hablan D-Bus por sockets Unix en Rust; no usan
  `dbus-send` ni `gsettings` ni `notify-send`.
- No hay `extern "C"`, `#[link]`, `dlopen` ni `libloading` en `src/` ni
  `tools/`.

## Procesos externos restantes

Se invocan con `std::process::Command` desde `host.rs`, `monitor.rs`,
`privileged.rs` y `power.rs`:

- `udevadm info --export-db`, `udevadm info --attribute-walk`,
  `udevadm info --query=property`: detección/consulta udev.
- `udevadm control --reload-rules` y `udevadm trigger --settle ...`: recarga
  acotada a `input`, `hidraw`, `usb`, `hid` (nunca `net`).
- `udevadm monitor --udev --property --subsystem-match=input`, opcionalmente
  con `stdbuf -oL -eL`: eventos de conexión.
- `pkexec <helper> --helper ...` y `pkexec <helper> --helper-write-sysfs`:
  autenticación polkit para reglas/HID/USB/sysfs.
- `restorecon -F /etc/udev/rules.d` solo si `restorecon` existe.
- `lsusb -v -s <bus>:<addr>` solo si existe.

No quedan `sh -c`, `pgrep`, `git`, `curl`, `gsettings`, `dbus-send`,
`fc-list`, `fc-match` ni `ldconfig` en el código.

## Plan de esfuerzo alto (fuera de este cambio)

El runtime ya enlaza solo el runtime estándar y usa CPU + `wl_shm`; no quedan
`winit`, `wgpu`, Vulkan, EGL/GL, `libwayland-client` ni `libxkbcommon`. Si se
quiere llevar el mínimo al extremo:

1. **Eliminar `cc`/`pkg-config` del grafo de build**: requiere reemplazar
   `wayland-client`/`wayland-backend`/`calloop-wayland-source` por un cliente
   Wayland propio en Rust puro (wire protocol + `SCM_RIGHTS` sobre
   `UnixStream`, `wl_shm`, `xdg_wm_base`, `wl_seat`), o esperar una versión
   upstream de `wayland-backend` con `cc` opcional. No se permite `[patch]` ni
   vendoring. Esfuerzo alto.
2. **Input directo por evdev** en vez de `wl_keyboard` + `wkb`: hilo lector de
   `/dev/input/event*` con permisos `uaccess`/logind, y tablas de teclado
   propias. `wkb` ya es Rust puro; el cambio es de compatibilidad/seguridad de
   entrada, esfuerzo alto.
3. **Monitor uevent por netlink** (`rustix` socket netlink, sin `udevadm
   monitor` ni `stdbuf`): filtrar `SUBSYSTEM=input`, mapear `DEVPATH` a
   propiedades leyendo sysfs. Esfuerzo medio-alto; `udevadm info/trigger`
   seguiría siendo necesario para la semántica completa de udev.
4. **Detección de power switching del hub sin `lsusb`**: obtener el Hub
   Descriptor por `USBDEVFS_CONTROL` desde un crate Rust puro (con su propio
   `unsafe` encapsulado) o parsear un descriptor expuesto por sysfs si el
   kernel lo ofrece. Esfuerzo medio-alto.
5. **Privilegios sin `pkexec`**: servicio D-Bus/polkit o helper setuid propio;
   esfuerzo y riesgo de seguridad altos; no recomendado sin auditoría.
6. **Pruebas visuales/headless**: ya existen tests Rust headless que rasterizan
   los SVG embebidos (`gfx::tests::renders_embedded_svg_icon_without_display`)
   y generan un framebuffer BGRA (`software_pixmap_produces_bgra_frame`); el
   binario arranca en una sesión Wayland headless y entra en el event loop.
   Para el reemplazo de protocolo: mock de compositor Wayland por socket Unix
   en Rust, comparación de hashes del framebuffer a tamaño/tema fijos y test de
   eventos sintéticos de puntero/teclado.
