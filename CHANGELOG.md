# Changelog

## Unreleased

- Replaces the `libcosmic`/iced GUI with a pure-Rust Wayland client
  (`wayland-client`, `calloop`, `tiny-skia`, `resvg`, `ab_glyph`, `wayland-keyboard`).
  Removes `libcosmic`, `iced`, `winit`, `smithay-client-toolkit`, `xkbcommon`
  and `xkbcommon-dl`; the GUI no longer links or loads `libxkbcommon` and has
  no vendored crates. Views, toasts, dialogs, keyboard shortcuts, file
  dialogs, notifications and theme watching are preserved.
- Detects `no_new_privs` and non-setuid `pkexec` before invoking polkit, and
  explains how to launch the application from a normal desktop session when
  pkexec cannot be trusted.
- Restores the embedded gamepad and cool-face icons instead of relying on
  icon-theme names that may be missing on non-GNOME desktops.
- Falls back to the installed desktop icon theme (for example Adwaita or
  Breeze) when the COSMIC icon theme is unavailable, restoring the header,
  window-control, and action icons on LXQt and other desktops.
- Replaces the external `curl` downloader with a Rust HTTP client
  (`ureq` + `rustls-pure`) and replaces `notify-send` with D-Bus notifications
  using `zbus`.
- Adds the missing edit-alias and hide-device actions to connected and ignored
  device rows, persisting hidden records for devices without a saved rule.
- Removes the fixed 720px content width so the device list and panels expand
  with the application window when it is resized.
- Downloads missing optional preset ZIPs on demand from the three pinned
  upstream URLs when they are enabled from the GUI or CLI, validates them, and
  keeps pending switches unchanged if applying fails.
- Enforces a Wayland-only GUI and enables the `libcosmic` `wgpu` renderer:
  Vulkan is preferred and falls back to OpenGL/GLES. The GUI refuses to start
  without `WAYLAND_DISPLAY` or `WAYLAND_SOCKET`, and GUI startup errors are
  reported instead of silently ignored.
- Adds a rootless `udev-rule-generator install` subcommand that installs both
  binaries, the `.desktop` launcher, icons, and metainfo under `~/.local`
  without `sudo`. Preset ZIPs are now also discovered in the XDG user data
  directory.
- Follows the system light/dark color scheme on non-COSMIC desktops instead of
  defaulting to the dark COSMIC theme. Theme changes are detected from the XDG
  desktop portal, LXQt palette settings, and GTK/KDE configuration.
- Replaces the GTK4/libadwaita GUI with a COSMIC (`libcosmic`/iced)
  interface written in Rust, split into app, logic, views, and devtest
  modules. The GUI crate forbids unsafe code.
- Removes the sandboxed distribution and all host-bridging code. The
  application now runs natively, executes system commands directly, and
  accesses local files without an indirection layer.
- Drops the direct `libc` dependency and replaces `unsafe` calls with safe
  Rust for timestamps, error text, effective UID lookup, and udev monitor
  polling.
- Moves the whole application under `src/`: `core` (formerly
  `udev_rule_generator`), `gui`, `tools`, and `tests`. `docs` stays at the
  repository root. Development tools, tests, and documentation use the new
  layout.
- Detects an in-kernel `uinput` by checking `/dev/uinput` and
  `/dev/input/uinput` in addition to `/sys/module` and `/proc/modules`. This
  fixes the red **steam-devices** warning on systems built with
  `CONFIG_INPUT_UINPUT=y`, where the module never appears in the module lists.
- Bumps the backup format to version 2. Every archive now records its creation
  date, application version, and supported metadata features. Import rejects
  archives that cannot restore aliases, icons, colors, and custom order instead
  of silently falling back to defaults.
- Runs privileged operations through a static helper instead of building
  `sh -c` scripts at runtime. The helper only receives validated actions
  (install/remove rules, HID bind/unbind, USB rebind) and is executed once
  with `pkexec`.
- Centralizes external command execution in `Host`, so the privilege module
  no longer calls `subprocess` directly.
- Wraps long udev ID patterns in `known.py` so heuristic scanners do not
  mistake them for obfuscated strings.
- Adds `SECURITY.md` and updates the authentication documentation.

## 1.19.0 - 2026-12-03

- The GUI and the CLI have no runtime network access: they cannot open
  sockets, resolve hosts, or download anything at runtime.
- The stable release ZIP of every external rule project is pinned: steam-devices
  1.0.0.61, game-devices-udev 1.1, and a fixed udev-joystick-blacklist commit.
  The ZIPs are retained inside the installed application.
- Removes the external-rule updater. The application only copies the rules it
  discovers inside a ZIP to `/etc/udev/rules.d` and deletes them when the
  package is disabled.
- Discovers every `.rules` file in a ZIP or TAR.GZ without a hardcoded file
  list, applies the package prefix (`71-` or `65-`), skips rules with
  executable directives other than the reviewed Valve `udevadm` command, and
  keeps the deepest copy when an archive contains several variants of the same
  rule.
- Replaces the refresh button next to each **External rules** row with a
  folder button that appears when hovering the card. Versions are not
  hardcoded: it accepts a ZIP or TAR.GZ from
  the project, including newer releases and bare version names such as
  `1.2.zip`. The app rejects archives that belong to another package and
  verifies the project root or characteristic `.rules` names before
  installing. It then installs or replaces the rules immediately. The chosen
  archive is retained in the user configuration.
## 1.18.1 - 2026-12-02

- Shows the upstream project URL of every **External rules** package as a
  blue, underlined link that opens in the system browser.

## 1.18.0 - 2026-12-02

- Downloads each external rule package from its upstream project when its
  switch is turned on. The repository no longer ships copies of the rules.
- Adds **Update external rules** to the main menu, which refreshes only the
  packages whose switch is on, and a refresh icon next to each **External
  rules** switch that updates that package alone.
- Skips the authentication prompt when the downloaded rules are identical to
  the installed ones, and installs every changed file in a single prompt
  otherwise.
- Detects a missing internet connection, reports which package could not be
  downloaded, and puts the switch back in its previous state. The CLI reports
  the same error.

## 1.17.7 - 2026-12-02

- Embeds the GUI stylesheet in `gui/style.py` and drops `gui/style.css`, so the
  repository contains only Python code.
- Warns with a dialog when an external rule package cannot be read or the
  change cannot be applied, and turns that switch back to the installed state
  instead of leaving the failed change pending.
- Reports a missing bundled rule file with a clear error in the CLI instead of
  a traceback.

## 1.17.6 - 2026-12-01

- Uses Vulkan with Mesa's lavapipe in virtual machines instead of forcing the
  Cairo renderer, and falls back to Cairo only when lavapipe is unavailable.
- Closes the main window with `Esc`.
- Renames the Python launchers with a `.py` extension. The installed command
  names do not change.
- Fixes the AppStream and desktop metadata: the description is translated per
  paragraph and list item, and the desktop entry uses a single main category
  with the `HardwareSettings` subcategory, as `appstreamcli` and
  `desktop-file-validate` require.

## 1.17.5 - 2026-11-30

- Keeps the default GTK renderer on real GPUs when the runtime OpenGL probe
  fails. GTK can still use Vulkan there, and GSK falls back to Cairo on its own
  if no GPU renderer works.
- Restricts that probe to virtual GPUs (qxl, virtio-gpu/virtio-pci, vmwgfx, and
  software framebuffers), where the forced Cairo fallback is still needed.
- Avoids a false positive on Mesa 26.3: it no longer exposes OpenGL ES 1.x EGL
  configurations, and GTK 4.22 requests them implicitly, so `prepare_gl()`
  fails on machines that are fully accelerated. The bare-metal desktop now
  keeps Vulkan instead of switching to software rendering.
- Logs the real OpenGL error when the probe fails.

## 1.17.4 - 2026-11-30

- Fixes the GUI not starting in virtual machines whose virtual GPU has no
  usable 3D acceleration (for example `qxl` under GNOME Boxes/SPICE). GTK4
  tried Vulkan/Zink and EGL first, printed Mesa warnings, and the window never
  appeared.
- Detects the absence of a usable DRM driver or render node before starting
  GTK, and falls back to the Cairo renderer automatically. It also probes
  OpenGL at runtime for virtual GPUs that expose a render node but cannot
  create a context.
- Keeps hardware acceleration on machines with a real GPU and respects an
  explicit `GSK_RENDERER` chosen by the user.
- Documents the automatic fallback and the `GSK_RENDERER` override in the
  README.

## 1.17.3 - 2026-11-27

- Includes the three **External rules** switches (`steam-devices`,
  `game-devices-udev`, and `udev-joystick-blacklist`) in the master switch.
  Turning the master off now also stages their switches off, and the master is
  ON only when they are all ON too.
- Delays the first master reveal until both device detection and installed-rule
  metadata have settled, so the external switches do not cause a new startup
  animation.

## 1.17.2 - 2026-11-27

- Hides the master switch until the first detection pass has finished building
  every row, including **Ignorados**. This removes the startup animation where
  the switch briefly appeared ON and then animated to its real state.

## 1.17.1 - 2026-11-27

- Restores the original **Ignorados** switch semantics: ON means ignored and
  disabled (`js` node released), OFF means enabled.
- The master switch still includes the **Ignorados** rows and mirrors their raw
  position, so it is ON only when every switch is ON. An enabled ignored device
  shows OFF and therefore also turns the master switch OFF.

## 1.17.0 - 2026-11-27

- Makes the master switch include the **Ignorados** rows as well, so it is ON
  only when every visible device switch is ON and toggles the whole list.
- Flips the **Ignorados** switch semantics to match the rest of the interface:
  ON means the device is enabled (HID driver bound) and OFF means it is
  ignored (driver unbound and `js` node released).
- Updates the group description and documentation to match the new switch
  behavior.

## 1.16.0 - 2026-11-27

- Finalizes the per-device **Connect/Disconnect** button with a single,
  reversible USB operation and one polkit authentication per action.
- Removes the experimental GIP, USB reset, and input-open attempts used to try
  to wake an Xbox controller whose firmware is already off. Those operations
  could not fix controllers on hubs without VBUS switching and made the
  connect flow unnecessarily complex.
- Keeps `port/disable` only for hubs that report per-port power switching and
  falls back to `authorized` everywhere else, so the device can always be
  reconnected.
- Documents the hardware limitation: a battery-powered Xbox controller whose
  firmware is off may require `xone`, the physical Xbox button, or a real VBUS
  power cycle to turn on its LED.

## 1.15.3 - 2026-11-27

- Discovers the actual interrupt OUT endpoint of the controller instead of
  hardcoding endpoint `0x01`. Xbox Series controllers (`045e:0b12`) use
  endpoint `0x02`, so the GIP power-on and LED packets were being sent to the
  wrong endpoint and silently failing.

## 1.15.2 - 2026-11-27

- Sends the Xbox GIP power-on and LED packets directly through libusb when
  connecting a controller, in the same single polkit operation. If libusb is
  unavailable or the transfer fails, it falls back to `USBDEVFS_RESET`.
- This targets the known xpad state where the controller is enumerated but its
  firmware stays off and the LED does not light up.

## 1.15.1 - 2026-11-27

- Opens the controller's `event`/`js` node for a few seconds when a USB
  joystick is detected. The `xpad` driver sends its GIP power-on and LED
  initialization packets from the input-open callback, so this can turn on an
  Xbox controller that was enumerated but still powered off.

## 1.15.0 - 2026-11-27

- Detects Steam running natively. While Steam is running, the
  application suppresses its own connection toasts and GNOME notifications so
  Steam is the only source of controller connection messages.
- When Steam is not running, controller connections and disconnections produce
  a single GNOME notification. Connection events no longer generate an in-app
  toast.

## 1.14.9 - 2026-11-27

- Performs a `USBDEVFS_RESET` when connecting a controller, in the same single
  polkit operation that enables USB. This restarts controllers that enumerate
  while powered off, so Xbox pads turn on their LED and become usable again,
  equivalent to unplugging and replugging the cable.

## 1.14.8 - 2026-11-27

- Aligns the device state and power button with Steam's semantics: the badge
  is now **Connected** or **Disconnected**, and the hover button and dialogs
  say **Connect** / **Disconnect**.
- Removes the state tag entirely for devices that are not physically connected
  over USB. **Disconnected** is only shown when the USB device is present but
  no active `js` node is available.
- Removes the driver reinitialization on connect, which caused a second polkit
  prompt and did not reliably turn on battery-powered Xbox controllers. A
  single authentication is used again.

## 1.14.7 - 2026-11-27

- Renames the green device badge to **On** and adds an orange **Off** badge
  for saved devices that are connected over USB but powered off. Devices with
  no USB connection keep the gray **Disconnected** badge.
- Reinitializes the `xpad`/`xone` driver when turning a controller on, so Xbox
  controllers receive the GIP power-on packet again and actually turn on
  instead of only re-enumerating over USB.

## 1.14.6 - 2026-11-27

- Adds a gray **Disconnected** badge to saved devices that are not currently
  detected. When a previous `js` node is known it shows
  `Disconnected · js0`; otherwise it shows only **Disconnected**. The last
  known node is stored in `devices.json`.

## 1.14.5 - 2026-11-27

- Checks whether the parent hub reports per-port power switching before using
  `port/disable`. On hubs that do not support it, turning the port off can
  disconnect the device but cannot re-enumerate it, so the power button now
  falls back to the reversible `authorized` attribute instead.
- Adds a test for the hub capability check and keeps `port/disable` only for
  hubs that can actually power the port back on.

## 1.14.4 - 2026-11-27

- Uses the kernel's `port/disable` interface (Linux 6.0+) to turn the USB port
  off and on instead of only deauthorizing the device. This prevents another
  program such as Steam from reconnecting the controller immediately and cuts
  VBUS when the hub supports per-port power switching. Falls back to
  `authorized` on older kernels.
- Explains in the confirmation dialog that battery-powered controllers may keep
  their LED on even when the USB port is off.

## 1.14.3 - 2026-11-27

- Shows the USB power button only while the device is present. A deauthorized
  controller (`authorized=0`) is still present in sysfs, so the button remains
  available to turn it back on. Physically disconnected and non-USB devices no
  longer show a disabled power button.

## 1.14.2 - 2026-11-27

- Makes the USB power button more reliable: it reads the device's
  `authorized` attribute directly when the bulk USB scan misses it, trusts the
  live USB path of a connected controller, and keeps the button visible but
  disabled for saved USB devices that are not connected.
- Makes the power icon follow the theme foreground color so it stays visible
  in dark themes.

## 1.14.0 - 2026-11-27

- Adds a per-device USB power button to the left of the hide (eye) button. It
  appears on card hover like the other controls, asks for confirmation, and
  turns the controller off or on by toggling its USB `authorized` attribute.
- Adds a confirmation dialog before hiding a saved device with the eye button.
- Hides controllers without a reliable VID/PID from **Manage devices**. Missing,
  malformed, or `0000` identifiers are treated as malfunctioning hardware.
- Remembers each device's USB sysfs path so it can be turned back on after it
  disappears from the bus.

## 1.13.10 - 2026-11-26

- Nudges the master device switch a few pixels to the right so it aligns with
  the row switches.

## 1.13.9 - 2026-11-26

- Moves the master device switch from the window header to the **Gestionar
  dispositivos** group header, above the first card and aligned with the row
  switches.

## 1.13.8 - 2026-11-26

- Adds a master switch in the header to enable or disable every device rule at
  once, staging the same changes as the individual row switches.

## 1.13.7 - 2026-11-26

- Shows the alias pencil/X and hide buttons only while hovering a device
  card; the drag handle remains visible. The card hover background stays off.

## 1.13.6 - 2026-11-26

- Uses the `after_kernel_4_9` 0000 variant of udev-joystick-blacklist, which is
  the recommended one for kernels 4.9 and newer. The pre-4.9 file and the
  `-rm` variants are not installed.

## 1.13.5 - 2026-11-26

- Removes the extra snapshot note from the udev-joystick-blacklist tooltip; it
  now only shows the installed-file count.

## 1.13.4 - 2026-11-26

- Gives every device, ignored, hidden, and external-rule card the same minimum
  height, matching the main device and external-rule cards.

## 1.13.3 - 2026-11-26

- Fixes the card hover override: it no longer removes the card border, and the
  hover background is now suppressed with a selector specific enough to win
  over libadwaita.
- Removes the "click to enable or disable" tooltips from device cards and the
  new switch tooltips.

## 1.13.2 - 2026-11-26

- Removes the hover highlight from device, external-rule, and hidden-device
  cards.
- Keeps the alias, hide, and drag controls always visible instead of
  revealing them only while hovering a row.

## 1.13.1 - 2026-11-26

- Clicking anywhere on a saved, connected, or ignored device card now toggles
  its switch. The installed rule file is no longer opened from the row.
- The external rule tooltips count installed files instead of rule entries and
  clarify that udev-joystick-blacklist installs the single 0000 snapshot.

## 1.13.0 - 2026-11-26

- Adds the optional **udev-joystick-blacklist** package as a third external
  rule package in **External rules** and in `--presets`.
- It installs `65-these-are-not-joysticks.rules`, which prevents keyboards,
  mice, tablets, LED controllers, and other non-joystick devices from being
  exposed as `/dev/input/js*`. The rules are public domain.

## 1.12.0 - 2026-11-26

- Adds the **Ignorados** section for devices that the kernel exposes with a
  `js` node but udev does not classify as joysticks.
- Enabling the switch unbinds the device's HID driver and releases its `js`
  node; disabling it binds the driver again.
- Active USB controllers are rebound after an ignore, so their `js` numbers
  compact to `js0`, `js1`, … without gaps.
- Persists the ignored state and the HID driver in `devices.json`, and
  rebinds ignored devices before clearing all data.
- Ignorable devices no longer send "joystick connected" notifications.
- After a reboot, udev binds the device again until its switch is enabled;
  boot-time persistence is not included yet.

## 1.11.10 - 2026-11-26

- Prevents target rows from showing hover or focus outlines while a device
  card is being dragged.

## 1.11.9 - 2026-11-26

- Drives live reordering from the drag preview timer as well as drop-target
  motion, so crossing another card's midpoint reliably moves the displaced
  card immediately.

## 1.11.8 - 2026-11-26

- Keeps the accent border visible on the held card by drawing a real border
  instead of an inset shadow hidden by the card snapshot.

## 1.11.7 - 2026-11-26

- Uses a static snapshot of the source card so the original can be hidden
  during drag without making the preview transparent.
- Reorders rows live as the pointer crosses the midpoint of another card, and
  animates the displaced card into place.
- Stretches the drag snapshot to the full row width instead of shrinking it.

## 1.11.6 - 2026-11-26

- While dragging, the source card is masked by an opaque placeholder so only
  the moving card is visible.
- Animates the displaced destination row with a fast 160 ms eased transition
  when the order changes.

## 1.11.5 - 2026-11-26

- Keeps the dragged card fully opaque.
- Removes the background box around the three-dot drag handle so it aligns
  cleanly with the row.

## 1.11.4 - 2026-11-26

- Replaces the native drag icon with an overlay preview fixed to the vertical
  rail, avoiding the bouncing and horizontal drift.
- Keeps the drag handle layout width unchanged while providing a larger
  invisible hit area, so the rest of the row no longer shifts to the right.

## 1.11.3 - 2026-11-26

- Fixes the drag-start crash caused by platform differences in GTK pointer
  coordinate tuples.
- Enlarges the three-dot drag handle to a `52×52` hit area.

## 1.11.2 - 2026-11-26

- Outlines the held device card during drag and drop.
- Locks the drag preview to the vertical rail so it only follows the pointer
  up and down.

## 1.11.1 - 2026-11-26

- Shows the complete device card as the drag preview instead of a transparent
  text-only ghost.
- Enlarges the three-dot drag handle hit area for easier grab and drop.

## 1.11.0 - 2026-11-26

- Adds a three-dot drag handle to every device row. Drag it to reorder
  devices; the handle is dim and becomes more visible on row hover.
- Persists the custom device order in `devices.json` and `.tar.gz` backups.

## 1.10.3 - 2026-11-26

- Requires a real input interface before treating a udev entry as a joystick.
  The USB device parent also carries `ID_INPUT_JOYSTICK=1`, which made the
  Switch Pro Controller appear twice.

## 1.10.2 - 2026-11-26

- Drops duplicate joystick interfaces that have the same VID:PID and name but
  no `js` node. This fixes controllers such as the Switch Pro Controller
  appearing twice.

## 1.10.1 - 2026-11-26

- Prevents a saved device row from opening its installed rule while the alias
  editor or alias-delete confirmation is active.

## 1.10.0 - 2026-11-26

- Adds the selected production icon set: controller, joystick, input gaming,
  Nintendo Switch, PlayStation, Xbox, Steam, cool face, and D-pad.

## 1.9.1 - 2026-11-26

- Adds a set of Bootstrap Icons gaming and device symbols to the TEST-only
  emoji catalog, including controller, joystick, headset, VR, console-brand,
  and hardware icons.

## 1.9.0 - 2026-11-26

- Uses white as the default device color again.
- Adds a development-only **View emoji** menu entry when `TEST=1`. It shows
  the catalog of symbolic icon candidates available for future choices.

## 1.8.1 - 2026-11-26

- Uses only the light GNOME Terminal palette colors, without duplicate dark
  variants, and makes all color swatches the same size.
- Asks for confirmation before removing a device alias.

## 1.8.0 - 2026-11-26

- Adds the 16-color GNOME Terminal palette to the device icon selector. The
  chosen color fills the icon square, with the symbolic icon inside.
- Stores icon colors per device and includes them in `.tar.gz` backups.
- Moves the active `js` node from the subtitle into the **Connected** tag,
  for example `Connected · js0`.

## 1.7.0 - 2026-11-26

- Adds a square icon selector to every device row. It offers monochrome
  symbolic gamepad and joystick icons and stores the choice per device.
- Includes device icons in `devices.json` and in `.tar.gz` backups.

## 1.6.0 - 2026-11-26

- Importing a backup now only restores devices, aliases, and their metadata.
  It does not install or activate rules and no longer asks for administrator
  authentication. Imported devices start disabled and can be enabled later.

## 1.5.2 - 2026-11-26

- Pressing Escape while editing a device alias closes the inline field without
  saving or changing the alias.

## 1.5.1 - 2026-11-26

- Removes the "No saved rule" text from connected-device subtitles. The
  subtitle now only shows bus, VID:PID, and active input nodes.

## 1.5.0 - 2026-11-26

- Adds **Delete all data** to the header menu. It removes saved devices,
  aliases, hidden-device state, and the rules generated by this application.
  Steam-devices and game-devices-udev rules are kept.
- Requires confirmation before deleting anything.

## 1.4.2 - 2026-11-26

- Escapes device names in toast notifications. Names containing `&` no longer
  trigger Pango markup warnings when hiding or unhiding a device.

## 1.4.1 - 2026-11-26

- Shows the hide, alias-edit, and alias-delete buttons only while hovering a
  device row. The controls keep their space so the title and badges do not
  move.
- Moves the hide button to the left of the connected badge for a consistent
  layout.

## 1.4.0 - 2026-11-26

- Adds **Export** and **Import** actions to the header menu.
- Export creates a `.tar.gz` with the saved devices, aliases, hidden state,
  and the rules generated by this application. Steam-devices and
  game-devices-udev rules are not included.
- Import merges the backed-up devices and aliases and installs the included
  generated rules with the normal polkit authentication.
- Adds equivalent `--export` and `--import` CLI options.

## 1.3.8 - 2026-11-26

- Uses `object-select-symbolic` for the alias save tick. The previous
  `emblem-ok-symbolic` icon is not present in current Adwaita icon themes.

## 1.3.7 - 2026-11-26

- Places the grey alias pencil immediately to the right of the device name
  instead of at the far right of the row.

## 1.3.6 - 2026-11-26

- Adds per-device aliases. The pencil next to each name opens an inline field
  with the original name as a light placeholder. The first typed character
  turns the pencil into a save tick; after saving, a grey X removes the alias.
- Aliases are stored in `devices.json` for connected devices even when they do
  not have a saved rule yet.
- Adds equivalent `--alias` and `--unalias` CLI options.

## 1.3.5 - 2026-11-26

- Filters auxiliary input interfaces such as motion sensors, touchpads,
  accelerometers, gyroscopes, and magnetometers from the detected-controller
  list.

## 1.3.4 - 2026-11-26

- Escapes device names before passing them to libadwaita rows. Names containing
  `&`, `<`, or `>` no longer disappear or trigger Pango markup warnings.

## 1.3.3 - 2026-11-26

- Removes the clipped status icon next to the Test buttons action in the
  Rules test dialog.

## 1.3.2 - 2026-11-26

- Stops axis jitter from filling the interactive test log. Buttons are logged
  as transitions; axis values are updated in a separate compact line at a
  throttled rate.

## 1.3.1 - 2026-11-26

- Includes the device name in the "Rule not installed" prompt shown when
  clicking a disabled saved device.

## 1.3.0 - 2026-11-26

- Adds an interactive **Test buttons** action to the Rules test dialog. It
  reads evdev events from the connected device and shows pressed buttons and
  axis values in real time.

## 1.2.0 - 2026-11-26

- Adds a **Rules test** dialog to the header menu. It checks every connected
  controller with `udevadm info` and reports `ID_INPUT_JOYSTICK`, `uaccess`,
  the active input node, and the saved rule state.

## 1.1.9 - 2026-11-26

- Clicking a disabled saved device now shows a prompt to enable the rule
  instead of using only a hover tooltip.

## 1.1.8 - 2026-11-26

- Disables the rule-opening action for devices whose rule is not installed.
  Disabled devices are no longer clickable and show an explanatory tooltip.

## 1.1.7 - 2026-11-26

- Clicking a saved device opens its installed rule with the default system
  text editor, without root privileges.

## 1.1.6 - 2026-11-26

- Removes the repeated "Hidden devices" group heading inside the hidden
  devices window. The window title is enough.

## 1.1.5 - 2026-11-26

- Shows how many preset rules are installed when hovering over the
  steam-devices and game-devices-udev switches.

## 1.1.4 - 2026-11-26

- Shows the active `js` node (for example `js0`) in the subtitle of connected
  saved devices and connected devices without a saved rule.

## 1.1.3 - 2026-11-26

- Fixes game-devices-udev installation names: they now use the required `71-`
  prefix, matching the upstream Meson default and the udev filename
  validation.

## 1.1.2 - 2026-11-26

- Replaces the steam-devices description with a red warning when uinput is
  unavailable, instead of adding a separate message below the group.

## 1.1.1 - 2026-11-26

- Shows a red warning when the uinput kernel module is unavailable, explaining
  why the steam-devices switch is disabled.
- Keeps the steam-devices switch grey and non-interactive in that state.

## 1.1.0 - 2026-11-26

- Adds the optional **game-devices-udev** package from Fabian Bornschein
  (fabiscafe) below steam-devices in **External rules**.
- Adds game-devices-udev to the CLI with `--presets game-devices-udev` and
  `--presets all`.
- Disables the steam-devices switch when the `uinput` kernel module is not
  available.
- Adds `TEST_UINPUT_OFF=1` to test the disabled Steam state in the GUI.
- Bundles reviewed snapshots and validates their filenames and executable
  directives.

## 1.0.0 - 2026-11-26

First production release.

- Primary GTK4/libadwaita GUI with a matching CLI for scripts and headless
  systems.
- Per-device udev rules to enable controllers, with only **enabled** and
  **disabled** saved states.
- Shows connected and saved-but-disconnected controllers in both interfaces.
- Hide/restore saved devices without losing their metadata.
- Optional Valve steam-devices rules with strict `.rules` and executable
  directive validation.
- English and Spanish localization across the GUI, CLI, dialogs, and errors.

## 0.20.1 - 2026-11-26

- Makes `--list` include all saved devices, including disconnected ones, and
  lets `--device` select them to install their enable rule.
- Fixes reopening the hidden-devices window by creating a fresh window instead
  of presenting a destroyed one.
- Adds the current saved/disconnected state to the CLI list and JSON output.

## 0.20.0 - 2026-11-26

- Removes the ignore action and ignore rules entirely. A saved device has only
  two states: **enabled** (its rule is installed) or **disabled** (no rule).
- Updates the CLI and documentation to use enable/disable language and removes
  `--action`.
- Makes `--list` include saved devices that are currently disconnected, so
  their rules can be enabled without plugging them in.
- Fixes a hidden-devices window freeze caused by reusing a destroyed window.
- Validates Steam preset updates: only allowlisted `.rules` files and the
  license are accepted, and every executable udev directive must match the
  reviewed Valve command allowlist.

## 0.19.0 - 2026-11-26

- Removes the **Ignorar dispositivos** section and all fake-joystick
  capability detection. The main window now has only **Gestionar
  dispositivos** and **Reglas externas**.
- Adds an eye button to saved devices. Hidden devices are removed from the
  installed rules when necessary and moved to **Hidden devices** in the header
  menu, where they can be shown again.
- Adds `--hide-known` and `--unhide-known` to the CLI so it follows the GUI.
- Stops printing the redundant default allow label in `--known`.
- Makes the steam-devices subtitle describe the actual udev rules.

## 0.18.3 - 2026-11-26

- Adds a trash button to saved rows in **Ignorar dispositivos**. It removes
  the saved record and, when the ignore rule is active, removes the rule in
  the same operation.

## 0.18.2 - 2026-11-26

- Merges joysticks found only in `/proc` with the `udevadm` results, so a
  `/dev/input/js*` node still appears when udev does not mark it with
  `ID_INPUT_JOYSTICK`.
- Shows probable fake devices in **Ignorar dispositivos** even when they have
  an old saved allow rule. Enabling ignore removes that allow rule in the same
  batch, so the two rules cannot conflict.
- Falls back to `/sys/class/input/*/device/capabilities/{key,abs}` when
  `/proc/bus/input/devices` does not expose the capability bitmaps.

## 0.18.1 - 2026-11-26

- Replaces the hardcoded fake-joystick checks with generic evdev capability
  detection. The app reads the `B: KEY` and `B: ABS` bitmaps from
  `/proc/bus/input/devices` and flags devices that declare axes and keys but
  no buttons typical of a real gamepad, joystick, wheel or flight stick.
- Device names, vendor names, and VID:PID values are no longer used for this
  detection.
- `Joystick` now carries the parsed key and absolute-axis capabilities, both
  from `udevadm` and from the `/proc` fallback.

## 0.18.0 - 2026-11-26

- Removes the bundled vendor preset library and the CLI `all` / `all,steam`
  selections. Only the Valve steam-devices package remains.
- Moves the steam-devices switch and description into the main window. The
  presets dialog and its menu action are removed.
- Adds an **Ignorar dispositivos** section for probable fake joysticks and
  integrates its switch into the Apply changes batch.
- Steam and ignore toggles participate in the same Apply changes batch.

## 0.17.0 - 2026-11-26

- Adds a pending-changes bar with **Apply changes**. Toggling several devices
  now uses a single pkexec authentication for all installs and removals.
- Adds `apply_rule_changes()` to install and remove rules in one root
  operation.
- Replaces the GUI ThreadPoolExecutor with daemon threads so Ctrl+C returns to
  the shell prompt instead of hanging at shutdown.

## 0.16.0 - 2026-11-26

- New generated rule filenames include the application name:
  `10-udev-rule-generator-gamepad-<vid>-<pid>-<name>.rules` and
  `99-udev-rule-generator-ignore-<vid>-<pid>-<name>.rules`.
- Existing rules keep their old filenames until they are disabled and enabled
  again or reinstalled.

## 0.15.0 - 2026-11-26

- Removes the Enable all switch and the redundant “connected controllers have
  a green tag” description.
- Fixes the About dialog crash caused by the missing `Gtk.License.MIT` enum.
- Documents that the app uses pkexec/polkit, not sudo, and never stores the
  password.

## 0.14.0 - 2026-11-26

- Removes hidden devices and the hidden-devices menu entry. The hamburger menu
  now only contains About.
- Removes the Configure joystick dialog and its pencil action. A connected
  controller without a saved rule gets an off switch; enabling it creates the
  default allow rule.
- Removes the action label and the saved-device count tags from each row.
- Fixes the About dialog by keeping a reference while it is open and adding a
  fallback information dialog.
- Removes the hidden-device store and dialog modules.

## 0.13.0 - 2026-11-26

- Makes the saved-device manager the main window instead of a separate dialog.
  The saved rules, per-device switches, active/disabled counts, and Enable all
  switch are now the first thing shown.
- Adds connected controllers without a saved rule to the main list, with a
  Configure action and a green Connected tag.
- Opens the device dialog with the stored action preselected.
- Removes the old KnownDialog.

## 0.12.8 - 2026-11-26

- Removes the header refresh button and the empty-state retry button.
  Automatic detection with the udev monitor and the periodic fallback still
  keep the list updated.
- Uses the same separate-card row style in Status and External rules, so their
  borders match the device rows.
- Removes the hardcoded preset file counts and the selection file-count
  summary from the presets dialog.
- Removes the presets window subtitle, the License and source group, and the
  switch subtitles.
- Puts the Valve and fabiscafe repository URLs directly in each preset group
  description.

## 0.12.7 - 2026-11-26

- Uses separate card rows for connected and saved devices, so every row has
  the same shadow and weight.
- Removes the duplicate device-information group from the configuration
  dialog. The main list already shows the device name, VID:PID, bus, and nodes.
- Removes the introductory “What will be installed?” block from the presets
  dialog.
- Refreshing no longer switches to the loading page or flashes a large icon.
  The header refresh button now has a raised square appearance and keeps the
  current view.
- Removes the redundant “N controllers detected” subtitle from the header.

## 0.12.6 - 2026-11-26

- Fixes the saved-rule count: the row now shows a green tag with the number of
  active rules and a gray tag with the number of disabled rules. Each tag is
  hidden when its count is zero.
- The previous total tag made all-disabled devices look installed.
- Renames the Status row and dialog from **Installed rules** to **Manage
  devices** / **Gestionar dispositivos**.
- Removes the gamepad avatar icons from the connected and saved-device rows.

## 0.12.5 - 2026-11-26

- Removes the duplicate close button from all `Adw.Dialog` windows. The
  automatic header-bar close button is kept.
- Renames the allow action to **Habilitar (predeterminado)** / **Enable
  (default)** in the GUI and CLI. The underlying udev action remains `allow`.
- Updates translations, README, and tests for the new label.

## 0.12.4 - 2026-11-26

- Prints a short startup line with the app version and a final `Closing…`
  line when the GUI exits, so running from the terminal is not silent.
- Keeps the messages on stderr and flushes them immediately.

## 0.12.2 - 2026-11-26

- Handles `Ctrl+C` in the GUI without printing a Python traceback. The app
  stops the udev monitor, timers, and worker executor before exiting with
  status 130.
- Calls the same cleanup when quitting from the application menu.

## 0.12.1 - 2026-11-26

- Fixes the empty space between the connected-controller list and the Status /
  External rules sections. The whole page now scrolls as one column.
- Rule detection now requires the `# Generated by` / `# Installed by` marker
  on the first line of each file.
- Documents that each controller has its own file, so
  `cat /etc/udev/rules.d/*` repeats the header once per file.

## 0.12.0 - 2026-11-26

- Reorganizes the main window. The header menu now contains only Hidden
  devices and About.
- The Status section keeps a single **Installed rules** row, which opens the
  saved-device rules with their enable/disable switches. The count tag now
  shows the number of saved devices.
- Adds an **External rules** section with the Presets button for the optional
  Valve and fabiscafe packages.
- Updates the README, metainfo, and translations for the new layout.

## 0.11.0 - 2026-11-26

- Removes the rule preview from the device dialog. The dialog now shows only
  the device data, the action, visibility, and the install button.
- Adds an **Enable all** switch above the Saved devices list. It shows the
  active count and enables only the inactive devices, leaving already active
  rules untouched. Turning it off removes all active saved rules.
- Batch operations install or remove the affected rules through a single
  polkit prompt when possible and save the registry once.

## 0.10.1 - 2026-11-26

- Simplifies generated rule files for human reading. The header is now only
  the app version, a blank line, and `# Device:`; the descriptive comments
  between rule lines were removed.
- Keeps one file per controller, so each file has one `# Device:` block.
- Imported saved devices can still recover the VID:PID and bus from USB
  attributes or Bluetooth `KERNELS` lines when the header does not include
  them.

## 0.10.0 - 2026-11-26

- Adds a JSON registry of **Saved devices** at
  `$XDG_CONFIG_HOME/udev-rule-generator/devices.json`. It stores the device
  metadata and the latest generated rule (content, SHA-256, action, filename,
  and active state), so the rule can be enabled or disabled without connecting
  the controller again.
- Imports existing managed rules into the registry automatically, including
  the rules installed by previous versions.
- Adds the **Saved devices** dialog with one switch per device. Turning a switch
  on installs the saved rule through polkit; turning it off removes it.
- Records successful installs from the GUI and CLI, and marks saved rules as
  inactive when they are removed from Installed rules, `--remove`, or the
  interactive CLI.
- Adds `--known`, `--enable-known ID`, and `--disable-known ID` to the CLI.
- Keeps hidden devices in the existing separate `hidden.json` file.

## 0.9.3 - 2026-11-26

- Adds `tools/update_presets.py`, a development tool that refreshes the bundled
  preset snapshots from codeberg.org/fabiscafe/game-devices-udev and
  github.com/ValveSoftware/steam-devices. The app itself still runs offline and
  never downloads rules at runtime.
- Links the README to the upstream projects and to Fabian Bornschein's
  Codeberg profile.
- Documents how the bundled snapshots are sourced and updated.

## 0.9.2 - 2026-11-26

- Generated rules no longer include the transient `# Nodos:`/`# Nodes:` line.
  Rule matching never used that comment; `js*` numbering changes between
  connections anyway.
- Existing rules keep their old comment until they are regenerated or removed.

## 0.9.1 - 2026-11-26

- The language fallback for unsupported locales is now English.  `en_US` and
  `en_GB` use English, `es_*` uses Spanish, and everything else falls back to
  English.
- README, tests, and metadata updated accordingly.

## 0.9.0 - 2026-11-26

- El nombre visible de la aplicación pasa a ser **udev-rule-generator** en
  español, inglés, GNOME, notificaciones y `.desktop`/metainfo.
- Muestra el número de reglas administradas como tag a la derecha de
  “Reglas instaladas”.
- README reescrito en inglés estadounidense.

## 0.8.0 - 2026-11-26

- Elimina el selector “Elegir fabricante” de la GUI.
- `game-devices-udev` se instala completa o no se instala: no hay selección
  por fabricante.
- `steam-devices` se instala como un solo paquete con Steam Input y SteamVR
  juntos; se elimina la separación `steam-input`/`steam-vr` de la interfaz y
  de `--presets`.
- La CLI acepta `--presets steam`, `--presets all` o `--presets all,steam`.
- Actualiza tests, documentación y traducciones.

## 0.7.0 - 2026-11-26

- Elimina la fila “Detección automática” de la sección Estado de la GUI.
- Elimina el preset especial “Microsoft Xbox” de Recomendadas.
- Los presets quedan únicamente con la biblioteca de fabiscafe y
  steam-devices; Microsoft sigue dentro de la biblioteca de fabiscafe.
- Actualiza menús, traducciones, documentación y tests.

## 0.6.0 - 2026-11-26

- Los presets quedan limitados a **game-devices-udev (fabiscafe)** y
  **steam-devices (Valve)**.
- Elimina el preset local de ASRock.
- Restaura `microsoft-gdu.rules` al contenido original de fabiscafe, sin las
  líneas locales de Xbox Velocity Green (`045e:0b12`/`0b13`).
- Actualiza la GUI, la CLI, los tests y la documentación para reflejar que ya
  no existe el preset de ASRock.

## 0.5.0 - 2026-11-26

- Autodetección de idioma: `en_US`/`en_GB` → inglés; cualquier español →
  español; otros locales → español como respaldo.
- Traducciones de GUI, CLI, diálogos, notificaciones, errores y cabeceras de
  reglas generadas.
- Añade nombre/descripción en inglés al `.desktop` y al metainfo.
- Arregla el diálogo de dispositivo: el texto largo del pie ahora se ajusta y
  los botones Cancelar/Instalar quedan visibles.
- Aumenta el tamaño del diálogo de dispositivo.

## 0.4.0 - 2026-11-26

- Centra correctamente el icono dentro del avatar de cada dispositivo.
- Añade “Ocultar este dispositivo” en la ficha de cada mando.
- Los dispositivos ocultos se guardan en
  `$XDG_CONFIG_HOME/udev-rule-generator/hidden.json`.
- Añade “Dispositivos ocultos” al menú, entre Reglas instaladas y Acerca de.
- El diálogo de ocultos permite desocultar cada dispositivo sin tocar sus
  reglas udev.

## 0.3.1 - 2026-11-26

- Añade `--gui` a `udev-rule-generator` para abrir la interfaz gráfica desde
  el mismo comando de terminal.
- Valida que `--gui` no se combine con opciones de CLI incompatibles.

## 0.3.0 - 2026-11-26

- La GUI monitorea `udevadm monitor` y detecta automáticamente mandos al
  conectarlos o desconectarlos.
- Añade un sondeo de respaldo cada 5 segundos por si el monitor no está
  disponible.
- Envía notificaciones de GNOME al conectar un joystick; al hacer clic se abre
  la ventana.
- Rediseña la lista de mandos al estilo de Pika Backup: tarjetas centradas,
  avatar, pills de bus/nodo y filas de estado.
- Añade `monitor.py` y pruebas del parser de eventos udev.

## 0.2.0 - 2026-11-26

- Añade las reglas opcionales de **steam-devices** de Valve: Steam Input y
  SteamVR (`71-steam-input.rules`, `71-steam-vr.rules`).
- Separa explícitamente las fuentes opcionales: ASRock, Steam y SteamVR no
  están en `recommended` ni en `all` y no se activan por defecto en la GUI.
- `all` ahora significa toda la biblioteca de game-devices-udev de fabiscafe.
- Añade `--presets steam`, `steam-input` y `steam-vr`.
- Actualiza la GUI con grupos separados para ASRock y Steam/SteamVR.
- Añade la licencia MIT de steam-devices a los avisos de terceros.

## 0.1.0 - 2026-11-25

- Detección de joysticks USB y Bluetooth con `udevadm` y fallback a
  `/proc`/`/sys`.
- Reglas de permitir con prioridad `10-` e ignorar con `99-`.
- Instalación con `pkexec` y el diálogo de polkit de GNOME.
- Reglas preconfiguradas: Microsoft Xbox (recomendada), ASRock LED
  (opcional, solo hardware específico) y game-devices-udev.
- Listado y eliminación de reglas administradas.
- CLI interactiva y comandos no interactivos (`--list`, `--device`,
  `--presets`, `--installed`, `--remove`).
- GUI GTK4/libadwaita en el directorio `gui/`.
- Pruebas unitarias con fixtures de udev y `/proc`.
