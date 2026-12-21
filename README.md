# udev-rule-generator

Detects joysticks and gamepads on Linux and generates udev rules to enable them.

Linux tool written in Rust with a COSMIC (`libcosmic`/iced) desktop GUI and a CLI for scripting or headless use. It detects connected controllers, creates narrow permission rules (`MODE="0660"`, `TAG+="uaccess"`), and only writes to `/etc/udev/rules.d` after you select a rule and authenticate through polkit. It never installs rules automatically and stores no password. The repository and main CLI package are `udev-rule-generator`; the workspace also has `udev-rule-generator-core`, `udev-rule-generator-gui`, and `udev-rule-generator-tools`.

## Background

Many distributions lack udev rules for some controllers or omit rule sets such as `steam-devices`, `game-devices-udev`, and `udev-joystick-blacklist`. This tool detects the connected device and generates a narrow rule that can be enabled, disabled, or hidden later, even while disconnected. Saved devices support aliases, icons, colors, and custom ordering.

## Install

Build dependencies: Rust 1.93+, `gcc`/`cc`, `pkg-config`, `libxkbcommon` development files (`libxkbcommon-devel` / `libxkbcommon-dev`), `git`, and network access on the first build.

Runtime dependencies: a Wayland compositor, Vulkan (or OpenGL/EGL fallback), `libxkbcommon`, `udevadm`, `pkexec` with a polkit agent, and D-Bus with an XDG desktop portal backend for file dialogs. The CLI does not need Wayland or `libxkbcommon`.

```bash
cargo build --release --workspace
cargo run --release -p udev-rule-generator -- install
udev-rule-generator-gui
```

The install command places the binaries, desktop entry, icon, and metainfo under `~/.local`; make sure `~/.local/bin` is in `PATH`.

## Usage

```bash
udev-rule-generator --gui          # or: udev-rule-generator-gui
udev-rule-generator                # interactive CLI
udev-rule-generator --list
udev-rule-generator --device 1 --dry-run
udev-rule-generator --device 045e:02fd --yes
udev-rule-generator --presets steam
udev-rule-generator --installed
```

Manage saved devices with `--known`, `--enable-known`, `--disable-known`, `--alias`, `--export`, `--import`, and `--remove RULE_NAME.rules`. Press `Esc` to close the GUI.

## External Rule Packages

Optional pinned packages can be downloaded on demand and stored in `~/.local/share/udev-rule-generator/presets`:

- [steam-devices](https://github.com/ValveSoftware/steam-devices/) (`71-steam-*.rules`)
- [game-devices-udev](https://codeberg.org/fabiscafe/game-devices-udev) (`71-*-gdu.rules`)
- [udev-joystick-blacklist](https://github.com/denilsonsa/udev-joystick-blacklist) (`65-these-are-not-joysticks.rules`)

Set `UDEV_RULE_GENERATOR_NO_DOWNLOAD=1` to disable downloads. Rules with executable `RUN`, `PROGRAM`, or `IMPORT` directives are skipped.

## Technologies

- Rust Edition 2021 workspace (MSRV 1.93), `#![forbid(unsafe_code)]` in application crates.
- Wayland-only COSMIC GUI via `libcosmic`/iced; `wgpu` with Vulkan preferred and OpenGL fallback.
- `pkexec --helper` for privileged writes; pure-Rust HTTP/TLS (`ureq`, `rustls`) for presets.
- Saved registry in `$XDG_CONFIG_HOME/udev-rule-generator/devices.json`.

## Thanks

- **ValveSoftware/steam-devices**, **fabiscafe/game-devices-udev**, and **denilsonsa/udev-joystick-blacklist** for the optional rule packages.
- Developed with AI assistance from **DeepSeek**.

## Contributing

Questions and pull requests are welcome in [GitHub Issues](https://github.com/nicobm/udev-rule-generator/issues). Keep the workspace safe Rust, avoid adding automatic rule installation, and run formatting, Clippy, workspace tests, and the golden tool checks before opening a PR.

## License

MIT. See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). © 2026 Nicolás (nicobm). `steam-devices` and `game-devices-udev` are MIT; `udev-joystick-blacklist` is public domain.
