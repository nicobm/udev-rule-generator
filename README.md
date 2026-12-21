# udev-rule-generator

Detects joysticks and gamepads on Linux and generates udev rules to enable them.

A Linux tool written in Rust with a COSMIC (`libcosmic`/iced) desktop interface that detects joysticks and gamepads and creates udev rules to **enable** them. Each saved device has exactly two states: its rule is enabled or disabled. The COSMIC desktop application is the primary interface; the terminal interface exposes the same operations for scripting and headless use.

The repository and main CLI package are named `udev-rule-generator`; the workspace also contains the `udev-rule-generator-core`, `udev-rule-generator-gui`, and `udev-rule-generator-tools` crates.

The app **never installs rules automatically**. It only writes to `/etc/udev/rules.d` after you choose a rule and authenticate through the system polkit dialog. No password is stored.

## Table of Contents

- [Background](#background)
- [Install](#install)
- [Usage](#usage)
- [Project Layout](#project-layout)
- [External Rule Packages](#external-rule-packages)
- [Authentication & Files Created](#authentication--files-created)
- [Development & Testing](#development--testing)
- [Troubleshooting](#troubleshooting)
- [Maintainers](#maintainers)
- [Thanks](#thanks)
- [Contributing](#contributing)
- [License](#license)

## Background

![udev-rule-generator demo](docs/demo.gif)

**Demo recorded with udev-rule-generator v1.11.10.** It shows the application detecting controllers, editing aliases, changing icons and colors, and reordering device cards with drag and drop.

### What it solves

Controller support on Linux depends on udev rules that grant the active user access to each device. Many distributions do not ship rules for every controller, and some do not package rule sets such as [`game-devices-udev`](https://codeberg.org/fabiscafe/game-devices-udev), [`steam-devices`](https://github.com/ValveSoftware/steam-devices), or [`udev-joystick-blacklist`](https://github.com/denilsonsa/udev-joystick-blacklist) at all — especially on immutable systems.

Copying broad rules from the internet is fragile. `udev-rule-generator` detects the controller that is actually connected, generates a narrow rule for it, and installs only that rule after polkit authentication. Saved devices can be enabled, disabled, or hidden later even when disconnected.

### Features

- USB and Bluetooth controller detection with `udevadm` (filtering out auxiliary motion sensors, touchpads, accelerometers, gyroscopes, and magnetometers).
- Device list with name, bus, VID:PID, serial, and `/dev/input/*` nodes.
- Permission rules with `MODE="0660"` and `TAG+="uaccess"`, using the `10-` prefix and `--dry-run` preview.
- Optional rule packages (`steam-devices`, `game-devices-udev`, and `udev-joystick-blacklist`) downloaded on demand from their pinned URLs when enabled (all disabled by default).
- Saved devices registry (`devices.json`) with custom ordering, aliases, icons, and colors.
- Per-device USB connect/disconnect button via the kernel `port/disable` interface (Linux 6.0+) or `authorized` attribute.
- Automatic language detection for English (US/UK) and Spanish.
- Automatic light/dark theme detection from the XDG desktop portal, with local fallbacks for LXQt palettes and GTK/KDE settings.
- Wayland-only COSMIC GUI (requires `WAYLAND_DISPLAY` or `WAYLAND_SOCKET`) rendered with `wgpu`: Vulkan preferred, with OpenGL/GLES fallback.
- 100% Rust workspace (no Python dependencies at runtime or build time), with unsafe code forbidden in every workspace crate. The current COSMIC/Wayland stack still links the C library `libxkbcommon`; see [Dependencies](#dependencies).

---

### Technologies Used

- **Language:** 100% pure Rust (Edition 2021, MSRV 1.93), including all developer and verification tools in [`tools/`](tools/).
- **GUI:** Wayland-only COSMIC interface via `libcosmic` (iced), without GTK, GLib, or libadwaita bindings in the application crates. Rendering uses `wgpu` with Vulkan preferred and OpenGL/GLES fallback. `src/gui` declares `#![forbid(unsafe_code)]`. The underlying Wayland stack links `libxkbcommon` (a C library); see Dependencies.
- **Privilege Elevation:** `pkexec` invoking the Rust binary in `--helper` mode — no shell helper scripts.
- **Packaging:** native Cargo build; binaries and desktop assets are installed for the current user under `~/.local` without root privileges.

---

## Install

### Dependencies

### System dependencies (build)

| Dependency | Why it is needed | Fedora package | Debian/Ubuntu package |
| --- | --- | --- | --- |
| Rust 1.93+ (`rustc`, `cargo`) | Toolchain used by the workspace (`rust-version = "1.93"`) | `rust` and `cargo`, or install with `rustup` | `rustc` and `cargo`, or install with `rustup` |
| C compiler/linker (`cc`, usually `gcc`) | Links the final Rust binaries | `gcc` | `gcc` |
| `pkg-config` | Lets the build scripts locate `xkbcommon` | `pkgconf-pkg-config` | `pkg-config` |
| `libxkbcommon` development files | Required by the `libcosmic`/iced Wayland keyboard stack (`xkbcommon` and `smithay-client-toolkit` crates) | `libxkbcommon-devel` | `libxkbcommon-dev` |
| `git` | Cargo fetches the pinned `libcosmic` git dependency from GitHub | `git` | `git` |
| Network access on the first build | Cargo downloads crates from crates.io and `libcosmic` from GitHub; later builds use the local Cargo cache and `Cargo.lock` | — | — |

On Fedora, the native packages can be installed with:

```bash
sudo dnf install gcc pkgconf-pkg-config libxkbcommon-devel git
```

Install Rust 1.93 or newer separately with `rustup` if the distribution package is older.

### System dependencies (runtime)

| Dependency | Why it is needed | Fedora package | Debian/Ubuntu package |
| --- | --- | --- | --- |
| Wayland session/compositor | Displays the COSMIC GUI window | COSMIC session | COSMIC session or another Wayland compositor |
| Vulkan runtime/driver, with OpenGL/EGL fallback | Renders the GUI; Vulkan is tried first, then OpenGL/GLES | `vulkan-loader`, `mesa-vulkan-drivers`, `mesa-libEGL` | `libvulkan1`, `mesa-vulkan-drivers`, `libegl1` |
| `libxkbcommon.so.0` | Shared library linked by the GUI binary for keyboard handling | `libxkbcommon` | `libxkbcommon0` |
| `udevadm` | Detects controllers, monitors udev events, and reloads rules | `systemd-udev` | `udev` |
| `pkexec` + polkit agent | Shows the administrator authentication dialog for privileged operations | `polkit` | `polkitd` / `policykit-1` |
| D-Bus session bus + XDG desktop portal with a file-chooser backend | Provides the native open/save file dialogs through `xdg-portal` | `dbus-broker`/`dbus-daemon` and `xdg-desktop-portal` + a backend such as `xdg-desktop-portal-cosmic` | `dbus` and `xdg-desktop-portal` + a backend such as `xdg-desktop-portal-cosmic` |

The CLI does not use Wayland, `libxkbcommon`, or desktop notifications, but it still uses `udevadm` and `pkexec` for device detection and rule installation. Desktop notifications are sent by the GUI directly over D-Bus.

### Cargo dependencies (direct)

The compiled binaries embed their Rust dependencies, so **Cargo is not required to run an installed binary**. Cargo is needed to build from source or to run with `cargo run`; `Cargo.lock` pins every direct and transitive crate, including the exact `libcosmic` git revision.

| Workspace crate | Direct Cargo dependencies |
| --- | --- |
| `udev-rule-generator-core` | `serde_json`, `regex`, `unicode-normalization`, `sha2`, `sha1`, `tar`, `flate2`, `zip`, `indexmap`, `textwrap`, `ureq`, `rustls`, `rustls-pure`; dev-dependency: `tempfile` |
| `udev-rule-generator` (CLI) | `udev-rule-generator-core` |
| `udev-rule-generator-gui` (GUI) | `udev-rule-generator-core`, `indexmap`, `zbus`, `libcosmic` (git, features `wgpu`, `tokio`, `wayland`, `xdg-portal`); dev-dependency: `tempfile` |
| `udev-rule-generator-tools` | `serde_json` |

Workspace-level dependency versions are declared in [`Cargo.toml`](Cargo.toml) and resolved in [`Cargo.lock`](Cargo.lock).

### Note on C libraries

Although all application and tool crates are written in Rust, and `src/gui` denies unsafe code with `#![forbid(unsafe_code)]`, the current `libcosmic` → `iced_winit` → `xkbcommon`/`smithay-client-toolkit` Wayland stack links the C library **`libxkbcommon`**. Because of that, the GUI needs `libxkbcommon-devel` at build time and `libxkbcommon.so.0` at runtime. This is not a direct dependency of this repository's code, but it is a real transitive dependency of the built GUI binary. Removing it would require changing or replacing the Wayland/COSMIC stack; the CLI binary does not link it.

---

### Build and Install

Build the workspace natively with Cargo:

```bash
cargo build --release --workspace
```

Install the binaries, `.desktop` launcher, icons, and metainfo for the current
user (no `sudo` required):

```bash
cargo run --release -p udev-rule-generator -- install
```

That installs:

- `~/.local/bin/udev-rule-generator`
- `~/.local/bin/udev-rule-generator-gui`
- `~/.local/share/applications/io.github.nicobm.UdevRuleGenerator.desktop`
- `~/.local/share/metainfo/io.github.nicobm.UdevRuleGenerator.metainfo.xml`
- `~/.local/share/icons/hicolor/scalable/{apps,actions}/*.svg`

Make sure `~/.local/bin` is in your `PATH`, then run `udev-rule-generator-gui`
or open **udev-rule-generator** from the applications menu.

Alternatively, use `cargo install` for the binaries and then install the desktop
assets with the same command:

```bash
cargo install --locked --path src/cli --root ~/.local
cargo install --locked --path src/gui --root ~/.local
~/.local/bin/udev-rule-generator install
```

`cargo install` alone only installs binaries; the `install` subcommand is what
installs the `.desktop` file, icons, and metainfo needed for the application
menu entry.

The optional upstream rule packages are downloaded on demand when enabled; see [External Rule Packages](#external-rule-packages).

## Usage

### GUI

```bash
udev-rule-generator --gui
# or directly:
udev-rule-generator-gui
```

Press `Esc` to close the main window. Hovering a device card reveals the alias editor (pencil/X), hide button (eye), and USB connect/disconnect button (when applicable). The left square opens icon/color customization, and the three-dot handle reorders cards via drag and drop.

### CLI

Interactive mode:

```bash
udev-rule-generator
```

Non-interactive commands:

```bash
# List detected and saved controllers
udev-rule-generator --list

# Preview generated rule without writing
udev-rule-generator --device 1 --dry-run

# Install an enable rule for 045e:02fd (Xbox One)
udev-rule-generator --device 045e:02fd --yes

# Install an external rule package (steam, game-devices, blacklist, or all)
udev-rule-generator --presets steam

# Manage saved devices, aliases, backups, and installed rules
udev-rule-generator --known
udev-rule-generator --enable-known 045e:02fd --yes
udev-rule-generator --disable-known 045e:02fd --yes
udev-rule-generator --hide-known 045e:02fd
udev-rule-generator --unhide-known 045e:02fd
udev-rule-generator --alias 045e:02fd "Xbox rojo"
udev-rule-generator --unalias "Xbox rojo"
udev-rule-generator --export backup.tar.gz
udev-rule-generator --import backup.tar.gz --yes
udev-rule-generator --installed
udev-rule-generator --remove 10-udev-rule-generator-gamepad-045e-02fd-xbox-wireless-controller.rules
```

---

## Project Layout

```text
udev-rule-generator/
├── Cargo.toml                         # Cargo workspace
├── Cargo.lock                         # Pinned dependency lockfile
├── CHANGELOG.md
├── LICENSE                            # MIT license
├── SECURITY.md                        # Security & privilege boundary notes
├── THIRD_PARTY_NOTICES.md             # Third-party preset licenses
├── VERSION
├── data/                              # GUI icons, .desktop, and metainfo XML
├── docs/                              # Demo recording and port notes (docs/port/)
├── tools/                             # Pure-Rust maintainer & test tools
│   ├── Cargo.toml
│   ├── fixtures/                      # udevadm test fixtures
│   ├── golden/                        # Recorded CLI golden outputs
│   ├── i18n-es-en.json                # Spanish-to-English translation table
│   └── src/bin/
│       ├── gen_i18n.rs                # Generates src/core/src/i18n_data.rs
│       └── test_build.rs              # Native CLI golden & helper test runner
└── src/
    ├── core/                          # udev-rule-generator-core: detection, rules, presets, backup
    ├── cli/                           # udev-rule-generator: terminal interface & --helper
    └── gui/                           # udev-rule-generator-gui: COSMIC interface
```

---

## External Rule Packages

Three optional rule packages are downloaded on demand from their pinned upstream URLs when you enable them in the GUI or run `--presets`, and stored inside `~/.local/share/udev-rule-generator/presets`:

- **[steam-devices](https://github.com/ValveSoftware/steam-devices/)** (`71-steam-input.rules`, `71-steam-vr.rules`) — Valve permissions for Steam Input and SteamVR (`uinput`).
- **[game-devices-udev](https://codeberg.org/fabiscafe/game-devices-udev)** (`71-*-gdu.rules`, `71-uinput-dev-early-creation.rules`) — Fabian Bornschein's community controller rules.
- **[udev-joystick-blacklist](https://github.com/denilsonsa/udev-joystick-blacklist)** (`65-these-are-not-joysticks.rules`) — blocks keyboards, mice, tablets, and LED controllers exposed as `/dev/input/js*`.

The application downloads missing archives with a Rust HTTP client and pure-Rust TLS (`ureq`, `rustls`, `rustls-pure`) and validates each archive before using it. These three downloads are the **only** network access the application performs. Set `UDEV_RULE_GENERATOR_NO_DOWNLOAD=1` to disable on-demand downloads and use only previously installed preset ZIPs.

Rules containing executable `RUN`, `PROGRAM`, or `IMPORT` directives (other than the reviewed Valve `udevadm` command) are skipped.

---

## Authentication & Files Created

When writing to `/etc/udev/rules.d`, the app copies its Rust CLI binary to a temporary directory and runs it via `pkexec --helper`. See [`SECURITY.md`](SECURITY.md) for the threat model.

Files created:
- `/etc/udev/rules.d/10-udev-rule-generator-gamepad-<vid>-<pid>-<name>.rules` (generated rules)
- `/etc/udev/rules.d/{71-steam-*,71-*-gdu.rules,65-these-are-not-joysticks.rules}` (presets)
- `$XDG_CONFIG_HOME/udev-rule-generator/devices.json` (saved devices, aliases, order, icons)

---

## Development & Testing

```bash
cargo build --workspace
cargo test --workspace
cargo run -p udev-rule-generator -- --list
cargo run -p udev-rule-generator-gui
```

Run the golden CLI and helper verification suite:

```bash
cargo run -p udev-rule-generator-tools --bin test-build
```

Regenerate `src/core/src/i18n_data.rs` from `tools/i18n-es-en.json`:

```bash
cargo run -p udev-rule-generator-tools --bin gen-i18n
```

---

## Troubleshooting

- **No joystick appears:**
  ```bash
  udevadm info --export-db | grep -i -B5 -A20 joystick
  ls -l /dev/input/js* /dev/input/event*
  ```
  Reconnect the controller.
- **The password dialog does not appear:** Launch the application from the desktop menu or a normal terminal, not from a sandbox, container, or toolbox. Check `pkexec true` and verify `ls -l /usr/bin/pkexec` shows the setuid bit (`-rwsr-xr-x`). Also make sure a polkit agent is running (for LXQt, `lxqt-policykit-agent`). An error containing `Only trusted callers can use CheckAuthorization()` means `pkexec` is running untrusted, usually because of `no_new_privs` or a sandboxed launch environment.
- **The rule does not apply:**
  ```bash
  sudo udevadm control --reload-rules
  sudo udevadm trigger
  ```
  Then reconnect the controller. Inspect with `udevadm test /sys/class/input/js0`.
- **Undo a rule:** Run `--installed` and `--remove RULE_NAME.rules`, or `sudo rm /etc/udev/rules.d/RULE_NAME.rules && sudo udevadm control --reload-rules && sudo udevadm trigger`.

---

## Maintainers

- [nicobm](https://github.com/nicobm)

## Thanks

- **ValveSoftware/steam-devices**, **fabiscafe/game-devices-udev**, and **denilsonsa/udev-joystick-blacklist** for the optional upstream udev rule packages.
- Developed with AI assistance from **DeepSeek**.

## Contributing

Questions and bug reports are welcome in [GitHub Issues](https://github.com/nicobm/udev-rule-generator/issues). Pull requests are accepted; keep the workspace safe Rust, avoid adding automatic rule installation or root helpers, and make sure formatting, Clippy, workspace tests, and the golden tool checks pass before opening one.

## License

The project code is licensed under the **MIT License** ([`LICENSE`](LICENSE), © 2026 Nicolás (nicobm)). `steam-devices` and `game-devices-udev` are MIT; `udev-joystick-blacklist` is public domain. See [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
