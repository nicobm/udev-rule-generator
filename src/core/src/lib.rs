//! udev-rule-generator: reglas udev para joysticks y gamepads.
//!
//! Port a Rust de la aplicación original en Python.  El paquete no depende de
//! bibliotecas externas: toda la detección se hace con `udevadm` y los
//! archivos de `/proc`/`/sys`, y la instalación usa `pkexec` para mostrar el
//! diálogo de polkit.

#![forbid(unsafe_code)]

pub mod backup;
pub mod cli;
pub mod devices;
pub mod external;
pub mod host;
pub mod i18n;
pub mod installed;
pub mod known;
pub mod monitor;
pub mod power;
pub mod presets;
pub mod privileged;
pub mod pycompat;
pub mod rules;
pub mod steam;
pub mod uinput;
pub mod userconfig;

use indexmap::IndexMap;
use std::sync::OnceLock;

/// Lanzador de la GUI que registra el binario que la incluye.
pub type GuiLauncher = fn() -> Result<i32, String>;

static GUI_LAUNCHER: OnceLock<GuiLauncher> = OnceLock::new();

pub fn set_gui_launcher(launcher: GuiLauncher) {
    let _ = GUI_LAUNCHER.set(launcher);
}

pub fn gui_launcher() -> Option<GuiLauncher> {
    GUI_LAUNCHER.get().copied()
}

pub const __VERSION: &str = "1.19.0";

pub const APP_ID: &str = "io.github.nicobm.UdevRuleGenerator";
pub const APP_NAME: &str = "udev-rule-generator";
pub const APP_SUMMARY: &str = "Habilita joysticks y gamepads con reglas udev";
pub const PROJECT_URL: &str = "https://github.com/nicobm/udev-rule-generator";
pub const ISSUE_URL: &str = "https://github.com/nicobm/udev-rule-generator/issues";
pub const STEAM_DEVICES_URL: &str = "https://github.com/ValveSoftware/steam-devices";
pub const GAME_DEVICES_URL: &str = "https://codeberg.org/fabiscafe/game-devices-udev";
pub const JOYSTICK_BLACKLIST_URL: &str = "https://github.com/denilsonsa/udev-joystick-blacklist";
pub const RULES_DIR: &str = "/etc/udev/rules.d";

pub fn version() -> &'static str {
    __VERSION
}

/// Devuelve la versión con el nombre de la aplicación.
pub fn version_string() -> String {
    format!("{} {}", crate::tr!(APP_NAME), __VERSION)
}

/// Mapa ordenado nombre de archivo -> contenido, como el `dict` de Python.
pub type FileMap = IndexMap<String, String>;

/// Mapa ordenado string -> string.
pub type StringMap = IndexMap<String, String>;

#[cfg(test)]
mod tests {
    #[test]
    fn version_string_contains_name_and_version() {
        let text = super::version_string();
        assert!(text.contains("udev-rule-generator"));
        assert!(text.contains("1.19.0"));
    }
}
