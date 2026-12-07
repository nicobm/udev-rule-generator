# Glosario del port

| Término (original) | Significado | Nombre en Rust |
| --- | --- | --- |
| `Joystick` | mando detectado, agrupado por dispositivo físico | `devices::Joystick` |
| `ProcInput` | bloque de `/proc/bus/input/devices` | `devices::ProcInput` |
| `HidDevice` | dispositivo del subsistema HID y su driver | `devices::HidDevice` |
| `Detection` | resultado de una pasada de detección | `devices::Detection` |
| `UsbPowerDevice` | dispositivo USB y su `authorized` | `power::UsbPowerDevice` |
| `RuleSpec` | regla lista para previsualizar/instalar | `rules::RuleSpec` |
| `RuleAction` | única acción: habilitar | `rules::RuleAction` |
| `InstalledRule` | regla administrada en `/etc/udev/rules.d` | `installed::InstalledRule` |
| `KnownDevice` | metadata + última regla de un mando guardado | `known::KnownDevice` |
| `KnownDevices` | registro persistente (`devices.json`) | `known::KnownDevices` |
| `Preset` | paquete externo de reglas (ZIP/TAR.GZ) | `presets::Preset` |
| `RuleDiscovery` | reglas descubiertas dentro de un archivo | `presets::RuleDiscovery` |
| `ExternalRules` | archivos elegidos por el usuario y retenidos | `external::ExternalRules` |
| `InstallResult` | resultado de instalar/eliminar reglas | `privileged::InstallResult` |
| `HidBindingChange` | unbind/bind de un HID | `privileged::HidBindingChange` |
| `UsbRebind` | reasociación de una interfaz USB | `privileged::UsbRebind` |
| `Host` | capa sobre `subprocess` consciente de Flatpak | `host::Host` |
| `CommandResult` | salida de un comando | `host::CommandResult` |
| `HostError` | error al ejecutar un comando | `host::HostError` |
| `UdevMonitor` | `udevadm monitor` con callbacks | `monitor::UdevMonitor` |
| `BackupInfo` | resumen de una copia exportada | `backup::BackupInfo` |
| `ImportResult` | resumen de una copia importada | `backup::ImportResult` |
| `tr()` | traducir español→inglés | `i18n::tr` / macro `tr!` |
| `LANGUAGE` | idioma activo | `i18n::Language` + `i18n::language()` |
| `Colors` | colores ANSI de la CLI | `cli::Colors` |
| `CliDevice` | mando conectado o guardado para la CLI | `cli::CliDevice` |
| `DeviceManager` | lista de tarjetas de la GUI | `gui::window::Ui` (métodos de filas) |
| `Application` | `Adw.Application` con acciones | `gui::run` + `gui::add_actions` |
| `STYLESHEET` | CSS embebido | `gui::style::STYLESHEET` |
