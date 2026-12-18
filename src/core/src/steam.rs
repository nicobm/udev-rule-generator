//! Detección de Steam en el host, nativo.
//!
//! Port de `core/steam.py`.

use crate::host::Host;

const STEAM_PROCESSES: &[&str] = &["steam", "steamwebhelper"];

/// Indica si Steam está corriendo de forma nativa.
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

    false
}
