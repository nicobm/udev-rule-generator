# udev-rule-generator

A Linux tool written in Rust with a COSMIC (`libcosmic`/iced) desktop interface that detects joysticks and gamepads and creates udev rules to **enable** them. Each saved device has exactly two states: its rule is enabled or disabled. The COSMIC desktop application is the primary interface; the terminal interface exposes the same operations for scripting and headless use.

The app **never installs rules automatically**. It only writes to `/etc/udev/rules.d` after you choose a rule and authenticate through the system polkit dialog. No password is stored.

## How to build and install

Build the workspace natively with Cargo:

```bash
cargo build --release --workspace
```

Install the binaries and desktop assets into the system:

```bash
sudo install -d \
  /usr/local/bin \
  /usr/local/share/applications \
  /usr/local/share/metainfo \
  /usr/local/share/icons/hicolor/scalable/apps \
  /usr/local/share/icons/hicolor/scalable/actions

sudo install -m755 \
  target/release/udev-rule-generator \
  target/release/udev-rule-generator-gui \
  /usr/local/bin/

sudo install -m644 \
  data/gui/io.github.nicobm.UdevRuleGenerator.desktop \
  /usr/local/share/applications/

sudo install -m644 \
  data/gui/io.github.nicobm.UdevRuleGenerator.metainfo.xml \
  /usr/local/share/metainfo/

sudo install -m644 \
  data/gui/icons/hicolor/scalable/apps/io.github.nicobm.UdevRuleGenerator.svg \
  /usr/local/share/icons/hicolor/scalable/apps/

sudo install -m644 \
  data/gui/icons/hicolor/scalable/actions/*.svg \
  /usr/local/share/icons/hicolor/scalable/actions/
```

The optional upstream rule packages are installed separately; see [External Rule Packages](#6-external-rule-packages).

## Index

1. [Overview](#1-overview)
2. [Technologies Used](#2-technologies-used)
3. [Project Layout](#3-project-layout)
4. [System Dependencies](#4-system-dependencies)
5. [Usage (GUI & CLI)](#5-usage-gui--cli)
6. [External Rule Packages](#6-external-rule-packages)
7. [Authentication & Files Created](#7-authentication--files-created)
8. [Development & Testing](#8-development--testing)
9. [Troubleshooting](#9-troubleshooting)
10. [License](#10-license)
11. [Credits and Acknowledgments](#11-credits-and-acknowledgments)

---

## 1. Overview

![udev-rule-generator demo](docs/demo.gif)

**Demo recorded with udev-rule-generator v1.11.10.** It shows the application detecting controllers, editing aliases, changing icons and colors, and reordering device cards with drag and drop.

### What it solves

Controller support on Linux depends on udev rules that grant the active user access to each device. Many distributions do not ship rules for every controller, and some do not package rule sets such as [`game-devices-udev`](https://codeberg.org/fabiscafe/game-devices-udev), [`steam-devices`](https://github.com/ValveSoftware/steam-devices), or [`udev-joystick-blacklist`](https://github.com/denilsonsa/udev-joystick-blacklist) at all — especially on immutable systems.

Copying broad rules from the internet is fragile. `udev-rule-generator` detects the controller that is actually connected, generates a narrow rule for it, and installs only that rule after polkit authentication. Saved devices can be enabled, disabled, or hidden later even when disconnected.

### Features

- USB and Bluetooth controller detection with `udevadm` (filtering out auxiliary motion sensors, touchpads, accelerometers, gyroscopes, and magnetometers).
- Device list with name, bus, VID:PID, serial, and `/dev/input/*` nodes.
- Permission rules with `MODE="0660"` and `TAG+="uaccess"`, using the `10-` prefix and `--dry-run` preview.
- Optional bundled rule packages: `steam-devices`, `game-devices-udev`, and `udev-joystick-blacklist` (all disabled by default).
- Saved devices registry (`devices.json`) with custom ordering, aliases, icons, and colors.
- Per-device USB connect/disconnect button via the kernel `port/disable` interface (Linux 6.0+) or `authorized` attribute.
- Automatic language detection for English (US/UK) and Spanish.
- 100% pure Rust workspace (no Python dependencies at runtime or build time), with unsafe code forbidden in the GUI crate.

---

## 2. Technologies Used

- **Language:** 100% pure Rust (Edition 2021, MSRV 1.93), including all developer and verification tools in [`tools/`](tools/).
- **GUI:** COSMIC via `libcosmic` (iced), without GTK, GLib, or libadwaita bindings in the application crates. `src/gui` declares `#![forbid(unsafe_code)]`.
- **Privilege Elevation:** `pkexec` invoking the Rust binary in `--helper` mode — no shell helper scripts.
- **Packaging:** native Cargo build; binaries and desktop assets are installed directly into the system.

---

## 3. Project Layout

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

## 4. System Dependencies

- **Build:** Rust 1.93+ with Cargo, `pkg-config`, and the `xkbcommon` development files required by the Wayland stack used by `libcosmic`.
- **Runtime:** a Wayland graphical session for the COSMIC interface, `udevadm`, `pkexec` with a polkit agent, and `notify-send` for desktop notifications.

---

## 5. Usage (GUI & CLI)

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

## 6. External Rule Packages

Three optional rule packages are downloaded from their pinned upstream URLs during native installation and stored inside `/usr/local/share/udev-rule-generator/presets`:

- **[steam-devices](https://github.com/ValveSoftware/steam-devices/)** (`71-steam-input.rules`, `71-steam-vr.rules`) — Valve permissions for Steam Input and SteamVR (`uinput`).
- **[game-devices-udev](https://codeberg.org/fabiscafe/game-devices-udev)** (`71-*-gdu.rules`, `71-uinput-dev-early-creation.rules`) — Fabian Bornschein's community controller rules.
- **[udev-joystick-blacklist](https://github.com/denilsonsa/udev-joystick-blacklist)** (`65-these-are-not-joysticks.rules`) — blocks keyboards, mice, tablets, and LED controllers exposed as `/dev/input/js*`.

Install the pinned archives with:

```bash
sudo install -d /usr/local/share/udev-rule-generator/presets
sudo curl -fL -o /usr/local/share/udev-rule-generator/presets/steam-devices.zip \
  https://github.com/ValveSoftware/steam-devices/archive/refs/tags/v1.0.0.61.zip
sudo curl -fL -o /usr/local/share/udev-rule-generator/presets/game-devices-udev.zip \
  https://codeberg.org/fabiscafe/game-devices-udev/archive/1.1.zip
sudo curl -fL -o /usr/local/share/udev-rule-generator/presets/udev-joystick-blacklist.zip \
  https://github.com/denilsonsa/udev-joystick-blacklist/archive/1c5c9ccb69ea4ae42251aaa4c5a40a54766e6551.zip
```

The application itself has **no network access**. Rules containing executable `RUN`, `PROGRAM`, or `IMPORT` directives (other than the reviewed Valve `udevadm` command) are skipped.

---

## 7. Authentication & Files Created

When writing to `/etc/udev/rules.d`, the app copies its Rust CLI binary to a temporary directory and runs it via `pkexec --helper`. See [`SECURITY.md`](SECURITY.md) for the threat model.

Files created:
- `/etc/udev/rules.d/10-udev-rule-generator-gamepad-<vid>-<pid>-<name>.rules` (generated rules)
- `/etc/udev/rules.d/{71-steam-*,71-*-gdu.rules,65-these-are-not-joysticks.rules}` (presets)
- `$XDG_CONFIG_HOME/udev-rule-generator/devices.json` (saved devices, aliases, order, icons)

---

## 8. Development & Testing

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

## 9. Troubleshooting

- **No joystick appears:**
  ```bash
  udevadm info --export-db | grep -i -B5 -A20 joystick
  ls -l /dev/input/js* /dev/input/event*
  ```
  Reconnect the controller.
- **The password dialog does not appear:** Check `pkexec true`. If `pkexec` is missing, install polkit.
- **The rule does not apply:**
  ```bash
  sudo udevadm control --reload-rules
  sudo udevadm trigger
  ```
  Then reconnect the controller. Inspect with `udevadm test /sys/class/input/js0`.
- **Undo a rule:** Run `--installed` and `--remove RULE_NAME.rules`, or `sudo rm /etc/udev/rules.d/RULE_NAME.rules && sudo udevadm control --reload-rules && sudo udevadm trigger`.

---

## 10. License

The project code is licensed under the **MIT License** ([`LICENSE`](LICENSE)). `steam-devices` and `game-devices-udev` are MIT; `udev-joystick-blacklist` is public domain. See [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

---

## 11. Credits and Acknowledgments

- **ValveSoftware/steam-devices**, **fabiscafe/game-devices-udev**, and **denilsonsa/udev-joystick-blacklist** for the optional upstream udev rule packages.
- Developed with AI assistance from **DeepSeek V4.1 Flash 1017** using **OpenCode**.
