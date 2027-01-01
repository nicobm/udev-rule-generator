//! Detección de Steam en el host, nativo.
//!
//! Port de `core/steam.py`.

use std::path::Path;

use crate::host::Host;

const STEAM_PROCESSES: &[&str] = &["steam", "steamwebhelper"];

fn is_steam_process_name(name: &str) -> bool {
    let name = name.trim();
    STEAM_PROCESSES.contains(&name)
}

/// Indica si Steam está corriendo de forma nativa leyendo `/proc/*/comm`.
pub fn steam_running(host: &Host) -> bool {
    for entry in host.list_dir(Path::new("/proc")) {
        if entry.is_empty() || !entry.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let comm = Path::new("/proc").join(&entry).join("comm");
        if let Ok(name) = host.read_text(&comm)
            && is_steam_process_name(&name)
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_steam_process_names() {
        assert!(is_steam_process_name("steam\n"));
        assert!(is_steam_process_name("steamwebhelper"));
        assert!(!is_steam_process_name("steamwebhelper-extra"));
        assert!(!is_steam_process_name("not-steam"));
    }
}
