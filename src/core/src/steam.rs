//! Detección de Steam en el host, tanto nativo como Flatpak.
//!
//! Port de `core/steam.py`.

use crate::host::Host;

const FLATPAK_STEAM: &str = "com.valvesoftware.Steam";
const STEAM_PROCESSES: &[&str] = &["steam", "steamwebhelper"];

/// Indica si Steam está corriendo de forma nativa o dentro de Flatpak.
pub fn steam_running(host: &Host) -> bool {
    for process in STEAM_PROCESSES {
        let argv = vec![
            "pgrep".to_string(),
            "-x".to_string(),
            (*process).to_string(),
        ];
        let Ok(result) = host.run(&argv, None, 10.0, false) else {
            continue;
        };
        if result.ok() && !result.stdout.trim().is_empty() {
            return true;
        }
    }

    let argv = vec!["flatpak".to_string(), "ps".to_string()];
    let Ok(result) = host.run(&argv, None, 20.0, false) else {
        return false;
    };
    result.ok()
        && result
            .stdout
            .to_lowercase()
            .contains(&FLATPAK_STEAM.to_lowercase())
}
