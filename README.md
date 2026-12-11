# udev-rule-generator

A Linux tool written in Rust (GTK4/libadwaita) that detects joysticks and gamepads and creates udev rules to **enable** them. Each saved device has exactly two states: its rule is enabled or disabled. The GTK4/libadwaita desktop application is the primary interface; the terminal interface exposes the same operations for scripting and headless use.

The app **never installs rules automatically**. It only writes to `/etc/udev/rules.d` after you choose a rule and authenticate through the GNOME polkit dialog. No password is stored.

## How to build

Build and install the Flatpak:

```bash
flatpak-builder --user --install --force-clean build-dir flatpak/io.github.nicobm.UdevRuleGenerator.yml
flatpak run io.github.nicobm.UdevRuleGenerator
```

Or build natively with Cargo:

```bash
cargo build --release
```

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

**Demo recorded with udev-rule-generator v1.11.10.** It shows the GTK4 application detecting controllers, editing aliases, changing icons and colors, and reordering device cards with drag and drop.

### What it solves

Controller support on Linux depends on udev rules that grant the active user access to each device. Many distributions do not ship rules for every controller, and some do not package rule sets such as [`game-devices-udev`](https://codeberg.org/fabiscafe/game-devices-udev), [`steam-devices`](https://github.com/ValveSoftware/steam-devices), or [`udev-joystick-blacklist`](https://github.com/denilsonsa/udev-joystick-blacklist) at all — especially on immutable systems like Fedora Silverblue.

Copying broad rules from the internet is fragile. `udev-rule-generator` detects the controller that is actually connected, generates a narrow rule for it, and installs only that rule after polkit authentication. Saved devices can be enabled, disabled, or hidden later even when disconnected.

### Features

- USB and Bluetooth controller detection with `udevadm` (filtering out auxiliary motion sensors, touchpads, accelerometers, gyroscopes, and magnetometers).
- Device list with name, bus, VID:PID, serial, and `/dev/input/*` nodes.
- Permission rules with `MODE="0660"` and `TAG+="uaccess"`, using the `10-` prefix and `--dry-run` preview.
- Optional bundled rule packages: `steam-devices`, `game-devices-udev`, and `udev-joystick-blacklist` (all disabled by default).
- Saved devices registry (`devices.json`) with custom ordering, aliases, icons, and colors.
- Per-device USB connect/disconnect button via the kernel `port/disable` interface (Linux 6.0+) or `authorized` attribute.
- Automatic language detection for English (US/UK) and Spanish.
- 100% pure Rust workspace (no Python dependencies at runtime or build time).

---

## 2. Technologies Used

- **Language:** 100% pure Rust (Edition 2021, MSRV 1.85), including all developer and verification tools in [`tools/`](tools/).
- **GUI:** GTK4 + libadwaita (`gtk4-rs`, `libadwaita`).
- **Privilege Elevation:** `pkexec` (and `flatpak-spawn --host pkexec` inside Flatpak) invoking the Rust binary in `--helper` mode — no shell helper scripts.
- **Packaging:** Flatpak (`org.gnome.Platform//51`, `org.gnome.Sdk//51`, `org.freedesktop.Sdk.Extension.rust-stable`).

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
├── flatpak/
│   └── io.github.nicobm.UdevRuleGenerator.yml
├── tools/                             # Pure-Rust maintainer & test tools
│   ├── Cargo.toml
│   ├── fixtures/                      # udevadm test fixtures
│   ├── golden/                        # Recorded CLI golden outputs
│   ├── i18n-es-en.json                # Spanish-to-English translation table
│   └── src/bin/
│       ├── gen_i18n.rs                # Generates src/core/src/i18n_data.rs
│       ├── pin_manifest_sources.rs    # Pins upstream preset ZIPs & SHA-256
│       └── test_build.rs              # Native CLI golden & helper test runner
└── src/
    ├── core/                          # udev-rule-generator-core: detection, rules, presets, backup
    ├── cli/                           # udev-rule-generator: terminal interface & --helper
    └── gui/                           # udev-rule-generator-gui: GTK4/libadwaita interface
```

---

## 4. System Dependencies

- **Flatpak build:** `flatpak`, `flatpak-builder`, `org.gnome.Platform//51`, `org.gnome.Sdk//51`, and `org.freedesktop.Sdk.Extension.rust-stable`.
- **Native Cargo build:** Rust 1.85+, `gcc`, `pkg-config`, `gtk4-devel`, and `libadwaita-devel`.
- **Runtime:** Wayland, `udevadm`, `pkexec` (polkit agent).

---

## 5. Usage (GUI & CLI)

### GUI

```bash
flatpak run io.github.nicobm.UdevRuleGenerator
```

Press `Esc` to close the main window. Hovering a device card reveals the alias editor (pencil/X), hide button (eye), and USB connect/disconnect button (when applicable). The left square opens icon/color customization, and the three-dot handle reorders cards via drag and drop.

### CLI

Interactive mode:

```bash
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator
```

Non-interactive commands:

```bash
# List detected and saved controllers
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --list

# Preview generated rule without writing
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --device 1 --dry-run

# Install an enable rule for 045e:02fd (Xbox One)
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --device 045e:02fd --yes

# Install an external rule package (steam, game-devices, blacklist, or all)
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --presets steam

# Manage saved devices, aliases, backups, and installed rules
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --known
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --enable-known 045e:02fd --yes
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --disable-known 045e:02fd --yes
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --hide-known 045e:02fd
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --unhide-known 045e:02fd
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --alias 045e:02fd "Xbox rojo"
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --unalias "Xbox rojo"
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --export backup.tar.gz
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --import backup.tar.gz --yes
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --installed
flatpak run --command=udev-rule-generator io.github.nicobm.UdevRuleGenerator --remove 10-udev-rule-generator-gamepad-045e-02fd-xbox-wireless-controller.rules
```

---

## 6. External Rule Packages

Three optional rule packages are downloaded during Flatpak build, verified by SHA-256, and stored inside `/app/lib/udev-rule-generator/core/data/presets`:

- **[steam-devices](https://github.com/ValveSoftware/steam-devices/)** (`71-steam-input.rules`, `71-steam-vr.rules`) — Valve permissions for Steam Input and SteamVR (`uinput`).
- **[game-devices-udev](https://codeberg.org/fabiscafe/game-devices-udev)** (`71-*-gdu.rules`, `71-uinput-dev-early-creation.rules`) — Fabian Bornschein's community controller rules.
- **[udev-joystick-blacklist](https://github.com/denilsonsa/udev-joystick-blacklist)** (`65-these-are-not-joysticks.rules`) — blocks keyboards, mice, tablets, and LED controllers exposed as `/dev/input/js*`.

The installed Flatpak has **no network access**. Rules containing executable `RUN`, `PROGRAM`, or `IMPORT` directives (other than the reviewed Valve `udevadm` command) are skipped.

---

## 7. Authentication & Files Created

When writing to `/etc/udev/rules.d`, the app copies its Rust CLI binary to a temporary directory and runs it via `pkexec --helper` (through `flatpak-spawn --host` inside Flatpak). See [`SECURITY.md`](SECURITY.md) for the threat model.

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

Update pinned preset ZIP checksums in `flatpak/io.github.nicobm.UdevRuleGenerator.yml`:

```bash
cargo run -p udev-rule-generator-tools --bin pin-manifest-sources
```

---

## 9. Troubleshooting

- **No joystick appears:**
  ```bash
  udevadm info --export-db | grep -i -B5 -A20 joystick
  ls -l /dev/input/js* /dev/input/event*
  ```
  Reconnect the controller. In Flatpak, verify `org.freedesktop.Flatpak` permission is present.
- **The password dialog does not appear:** Check `pkexec true`. If `pkexec` is missing, install polkit on the host.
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
