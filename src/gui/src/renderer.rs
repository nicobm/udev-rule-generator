//! Elige un renderizador de GTK que funcione en el equipo actual.
//!
//! Port de `gui/renderer.py`.  En una máquina virtual se fija lavapipe y
//! `GSK_RENDERER=vulkan`; si no está disponible, se fuerza Cairo antes de
//! crear la primera ventana.

use std::path::{Path, PathBuf};

use udev_rule_generator_core::tr;

const SOFTWARE_DRM_DRIVERS: &[&str] = &[
    "bochs",
    "cirrus",
    "efifb",
    "qxl",
    "simpledrm",
    "vboxvideo",
    "vesafb",
    "vkms",
];

const VIRTUAL_DRM_DRIVERS: &[&str] = &[
    "bochs",
    "cirrus",
    "efifb",
    "qxl",
    "simpledrm",
    "vboxvideo",
    "vesafb",
    "vkms",
    "virtio-pci",
    "virtio_gpu",
    "vmwgfx",
];

const LAVAPIPE_DIRS: &[&str] = &[
    "/usr/share/vulkan/icd.d",
    "/usr/lib/x86_64-linux-gnu/GL/vulkan/icd.d",
    "/usr/lib/aarch64-linux-gnu/GL/vulkan/icd.d",
    "/app/share/vulkan/icd.d",
    "/run/host/usr/share/vulkan/icd.d",
];

fn log(message: &str) {
    eprintln!("{message}");
}

fn drm_drivers(root: &Path) -> Vec<String> {
    let mut drivers = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return drivers;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("card") {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(entry.path().join("device/uevent")) else {
            continue;
        };
        for line in contents.lines() {
            if let Some(value) = line.strip_prefix("DRIVER=") {
                let driver = value.trim();
                if !driver.is_empty() && !drivers.iter().any(|item| item == driver) {
                    drivers.push(driver.to_string());
                }
            }
        }
    }
    drivers
}

fn has_render_node(dev_root: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dev_root) else {
        return false;
    };
    entries
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().starts_with("renderD"))
}

/// Indica si el equipo tiene una GPU con nodo de render utilizable.
pub fn hardware_acceleration_possible(drm_root: &Path, dev_root: &Path) -> bool {
    let drivers = drm_drivers(drm_root);
    if drivers.is_empty()
        || drivers.iter().all(|driver| {
            SOFTWARE_DRM_DRIVERS
                .iter()
                .any(|software| software == driver)
        })
    {
        return false;
    }
    has_render_node(dev_root)
}

fn only_virtual_gpus(drm_root: &Path) -> bool {
    let drivers = drm_drivers(drm_root);
    drivers.is_empty()
        || drivers.iter().all(|driver| {
            VIRTUAL_DRM_DRIVERS
                .iter()
                .any(|virtual_driver| virtual_driver == driver)
        })
}

fn lavapipe_icd() -> Option<PathBuf> {
    for directory in LAVAPIPE_DIRS {
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        let mut matches: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                name.starts_with("lvp_icd.") && name.ends_with(".json")
            })
            .collect();
        matches.sort();
        if let Some(first) = matches.into_iter().next() {
            return Some(first);
        }
    }
    None
}

fn force_vulkan() -> bool {
    let Some(icd) = lavapipe_icd() else {
        return false;
    };
    if std::env::var_os("VK_ICD_FILENAMES").is_none() {
        std::env::set_var("VK_ICD_FILENAMES", icd);
    }
    std::env::set_var("GSK_RENDERER", "vulkan");
    log(&tr!(
        "Usando Vulkan por software (lavapipe) para la interfaz."
    ));
    true
}

fn force_cairo() {
    std::env::set_var("GSK_RENDERER", "cairo");
}

/// Elige Vulkan por software o Cairo antes de iniciar GTK.
pub fn select_software_renderer() -> bool {
    if std::env::var_os("GSK_RENDERER").is_some() {
        return false;
    }
    let drm_root = Path::new("/sys/class/drm");
    let dev_root = Path::new("/dev/dri");
    if only_virtual_gpus(drm_root) {
        if force_vulkan() {
            return true;
        }
        force_cairo();
        return true;
    }
    if hardware_acceleration_possible(drm_root, dev_root) {
        return false;
    }
    force_cairo();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_drm_root_has_no_drivers() {
        assert!(drm_drivers(Path::new("/no/existe")).is_empty());
        assert!(!has_render_node(Path::new("/no/existe")));
        assert!(only_virtual_gpus(Path::new("/no/existe")));
    }
}
