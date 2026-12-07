//! Rutas de configuración e identidad estable de los dispositivos.
//!
//! Port de `core/userconfig.py`.

use std::env;
use std::path::PathBuf;

use crate::devices::Joystick;
use crate::tr;

pub fn default_config_dir() -> PathBuf {
    let root = match env::var_os("XDG_CONFIG_HOME") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => {
            let home = env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"));
            home.join(".config")
        }
    };
    root.join("udev-rule-generator")
}

/// Identidad estable entre reconexiones: VID/PID, nombre de entrada y serial.
pub fn device_identity(device: &Joystick) -> String {
    let name = if !device.primary_input_name().is_empty() {
        device.primary_input_name().to_string()
    } else {
        device.display_name()
    };
    [
        device.vendor_id.as_str(),
        device.product_id.as_str(),
        name.as_str(),
        device.serial.as_str(),
    ]
    .join("|")
}

pub fn bus_label(bus: &str) -> String {
    match bus {
        "usb" => "USB".to_string(),
        "bluetooth" => "Bluetooth".to_string(),
        "i2c" => "I2C".to_string(),
        "pci" => "PCI".to_string(),
        "platform" => "Platform".to_string(),
        "" => tr!("Bus desconocido"),
        other => python_title(other),
    }
}

fn python_title(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut previous_is_letter = false;
    for character in value.chars() {
        if character.is_alphabetic() {
            if previous_is_letter {
                out.extend(character.to_lowercase());
            } else {
                out.extend(character.to_uppercase());
            }
            previous_is_letter = true;
        } else {
            out.push(character);
            previous_is_letter = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::make_joystick;

    #[test]
    fn identity_uses_input_name() {
        let mut device = make_joystick("k", "Pad", "045e", "0b13", "usb");
        device.input_names = vec!["Xbox Pad".to_string()];
        device.serial = "ABC".to_string();
        assert_eq!(device_identity(&device), "045e|0b13|Xbox Pad|ABC");
    }

    #[test]
    fn bus_labels() {
        assert_eq!(bus_label("usb"), "USB");
        assert_eq!(bus_label("bluetooth"), "Bluetooth");
        assert_eq!(bus_label("weird"), "Weird");
        assert_eq!(bus_label(""), "Bus desconocido");
    }
}
