//! Estado del módulo uinput del kernel.
//!
//! Port de `core/uinput.py`.

use std::path::Path;

use crate::host::Host;

/// Directorios donde el kernel puede exponer el nodo de carácter de uinput.
const DEVICE_DIRS: &[&str] = &["/dev", "/dev/input"];

/// Devuelve si uinput está cargado o compilado en el kernel.
pub fn uinput_available(host: &Host) -> bool {
    if let Ok(value) = std::env::var("TEST_UINPUT_OFF") {
        if matches!(
            value.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ) {
            return false;
        }
    }

    let mut directories: Vec<&str> = vec!["/sys/module"];
    directories.extend_from_slice(DEVICE_DIRS);
    for directory in directories {
        if host
            .list_dir(Path::new(directory))
            .iter()
            .any(|entry| entry == "uinput")
        {
            return true;
        }
    }

    let Ok(modules) = host.read_text(Path::new("/proc/modules")) else {
        // Sin acceso a /proc/modules no podemos afirmar que falte.
        return true;
    };
    modules
        .lines()
        .filter(|line| !line.trim().is_empty())
        .any(|line| line.split_whitespace().next() == Some("uinput"))
}
