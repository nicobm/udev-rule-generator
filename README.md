# udev-rule-generator

Detects joysticks and gamepads on Linux and generates udev rules to enable them.

Linux tool written in Rust with a Wayland desktop GUI implemented entirely in Rust. It detects connected controllers, creates narrow permission rules (`MODE="0660"`, `TAG+="uaccess"`), and only writes to `/etc/udev/rules.d` after you select a rule and authenticate through polkit. It never installs rules automatically and stores no password. The workspace has `udev-rule-generator-core`, `udev-rule-generator-gui`, and `udev-rule-generator-tools`.

## Background

Many distributions lack udev rules for some controllers or omit rule sets such as `steam-devices`, `game-devices-udev`, and `udev-joystick-blacklist`. This tool detects the connected device and generates a narrow rule that can be enabled, disabled, or hidden later, even while disconnected. Saved devices support aliases, icons, colors, and custom ordering.

## Install

Build dependencies: Rust 1.93+, `git`, and network access on the first build. No `pkg-config` or C development headers are needed.

Runtime dependencies: a Wayland compositor, `udevadm`, `pkexec` with a polkit agent, and D-Bus with an XDG desktop portal backend for file dialogs and notifications. The GUI uses the pure-Rust software renderer, so it does not require Vulkan, OpenGL or any C library.

```bash
cargo build --release --workspace
cargo run --release -p udev-rule-generator-gui
```

The desktop entry, icon, and metainfo are in `data/gui`.

## Usage

```bash
udev-rule-generator-gui
```

Everything is managed from the GUI. Press `Esc` to close it.

## External Rule Packages

Optional packages can be loaded from local ZIP or TAR.GZ files chosen in the GUI and are stored in `~/.local/share/udev-rule-generator/presets`:

- [steam-devices](https://github.com/ValveSoftware/steam-devices/) (`71-steam-*.rules`)
- [game-devices-udev](https://codeberg.org/fabiscafe/game-devices-udev) (`71-*-gdu.rules`)
- [udev-joystick-blacklist](https://github.com/denilsonsa/udev-joystick-blacklist) (`65-these-are-not-joysticks.rules`)

Rules with executable `RUN`, `PROGRAM`, or `IMPORT` directives are skipped.

## Technologies

- Rust Edition 2024 workspace (MSRV 1.93), `#![forbid(unsafe_code)]` in application crates.
- `udev-rule-generator-core` has **zero external dependencies**: ordered maps, JSON, SHA-1/SHA-256, NFD accent folding, validation, CRC-32, DEFLATE/GZIP, TAR, and ZIP are implemented in pure Rust on top of `std`.
- `udev-rule-generator-tools` depends only on the core crate.
- Wayland-only GUI written in Rust: a small client built on `wayland-client` + `calloop` (pure-Rust Wayland backend, no libwayland), software rendering with `tiny-skia` + `resvg`, text with `ab_glyph` + `fontdb`, keyboard handling with pure-Rust `wayland-keyboard` (`wkb`, including keymaps, modifiers, compose and dead keys), file dialogs/theme via `ashpd`/`zbus`. No `libcosmic`, `iced`, `winit`, `smithay-client-toolkit`, `xkbcommon` or `libxkbcommon`.
- `pkexec --helper` for privileged writes; no runtime network access.
- Saved registry in `$XDG_CONFIG_HOME/udev-rule-generator/devices.json`.

## Thanks

- **ValveSoftware/steam-devices**, **fabiscafe/game-devices-udev**, and **denilsonsa/udev-joystick-blacklist** for the optional rule packages.
- Developed with AI assistance from **DeepSeek**.

## Contributing

Questions and pull requests are welcome in [GitHub Issues](https://github.com/nicobm/udev-rule-generator/issues). Keep the workspace safe Rust, avoid adding automatic rule installation, and run Clippy and workspace tests before opening a PR.

## License

MIT. See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). © 2026 Nicolás (nicobm). `steam-devices` and `game-devices-udev` are MIT; `udev-joystick-blacklist` is public domain.
