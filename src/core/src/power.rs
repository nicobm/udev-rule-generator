//! Conexión y desconexión lógica de dispositivos USB.
//!
//! Port de `core/power.py`.  Linux expone `authorized` en cada dispositivo USB
//! y, desde el kernel 6.0, un atributo `disable` por puerto.

use std::path::{Path, PathBuf};

use regex::Regex;

use crate::host::{CommandResult, Host};
use crate::tr;

pub const USB_DEVICES_DIR: &str = "/sys/bus/usb/devices";

const POLKIT_CANCELLED: i32 = 126;
const POLKIT_NOT_AUTHORIZED: i32 = 127;
const POLKIT_ERROR: i32 = 125;

fn hex4() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| Regex::new(r"^[0-9a-f]{4}$").expect("regex válida"))
}

fn usb_sysname_regex() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| Regex::new(r"^[0-9]+-[0-9.]+$").expect("regex válida"))
}

fn usb_in_devpath() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"(?:^|/)([0-9]+-[0-9.]+):[0-9]+\.[0-9]+(?:/|$)").expect("regex válida")
    })
}

/// Un dispositivo USB y su estado de autorización en el bus.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsbPowerDevice {
    pub sysname: String,
    pub vendor_id: String,
    pub product_id: String,
    pub serial: String,
    pub product: String,
    pub authorized: bool,
}

impl UsbPowerDevice {
    pub fn identifier(&self) -> String {
        if !self.vendor_id.is_empty() && !self.product_id.is_empty() {
            format!("{}:{}", self.vendor_id, self.product_id)
        } else {
            tr!("VID/PID desconocido")
        }
    }

    pub fn label(&self) -> String {
        if !self.product.is_empty() {
            self.product.clone()
        } else {
            self.identifier()
        }
    }
}

/// Extrae el nombre sysfs del dispositivo USB desde un `DEVPATH`.
pub fn usb_sysname_from_devpaths(devpaths: &[String]) -> String {
    for path in devpaths {
        if let Some(captures) = usb_in_devpath().captures(path) {
            return captures[1].to_string();
        }
    }
    String::new()
}

fn read_attr(host: &Host, path: &Path) -> String {
    host.read_text(path)
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn scan_with_reads(host: &Host, directory: &str) -> Vec<UsbPowerDevice> {
    let mut devices = Vec::new();
    for sysname in host.list_dir(Path::new(directory)) {
        if !usb_sysname_regex().is_match(&sysname) {
            continue;
        }
        let base = Path::new(directory).join(&sysname);
        let vendor_id = read_attr(host, &base.join("idVendor")).to_lowercase();
        let product_id = read_attr(host, &base.join("idProduct")).to_lowercase();
        if !hex4().is_match(&vendor_id) || !hex4().is_match(&product_id) {
            continue;
        }
        let authorized = read_attr(host, &base.join("authorized"));
        if authorized != "0" && authorized != "1" {
            continue;
        }
        devices.push(UsbPowerDevice {
            sysname: sysname.clone(),
            vendor_id,
            product_id,
            serial: read_attr(host, &base.join("serial")),
            product: read_attr(host, &base.join("product")),
            authorized: authorized == "1",
        });
    }
    devices.sort_by(|left, right| left.sysname.cmp(&right.sysname));
    devices
}

const USB_SCAN_SCRIPT: &str = r#"
for dev in "$1"/*; do
  [ -d "$dev" ] || continue
  name=${dev##*/}
  case "$name" in
    *:*) continue ;;
    usb*) continue ;;
  esac
  [ -r "$dev/idVendor" ] || continue
  [ -r "$dev/idProduct" ] || continue
  [ -r "$dev/authorized" ] || continue
  vendor=$(cat "$dev/idVendor" 2>/dev/null || true)
  product=$(cat "$dev/idProduct" 2>/dev/null || true)
  authorized=$(cat "$dev/authorized" 2>/dev/null || true)
  serial=$(cat "$dev/serial" 2>/dev/null || true)
  product_name=$(cat "$dev/product" 2>/dev/null || true)
  printf '%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$name" "$vendor" "$product" "$authorized" "$serial" "$product_name"
done
"#;

/// Lee los dispositivos USB y su estado de autorización.
pub fn scan_usb_power(host: &Host, directory: &str) -> Vec<UsbPowerDevice> {
    let argv = vec![
        "sh".to_string(),
        "-c".to_string(),
        USB_SCAN_SCRIPT.to_string(),
        "udev-rule-generator".to_string(),
        directory.to_string(),
    ];
    let result = match host.run(&argv, None, 20.0, false) {
        Ok(result) => result,
        Err(_) => return scan_with_reads(host, directory),
    };
    if !result.ok() {
        return scan_with_reads(host, directory);
    }

    let mut devices = Vec::new();
    for line in result.stdout.lines() {
        let parts: Vec<&str> = line.splitn(6, '\t').collect();
        if parts.len() != 6 {
            continue;
        }
        let sysname = parts[0].trim().to_string();
        let vendor_id = parts[1].trim().to_lowercase();
        let product_id = parts[2].trim().to_lowercase();
        let authorized = parts[3].trim();
        if !usb_sysname_regex().is_match(&sysname) {
            continue;
        }
        if !hex4().is_match(&vendor_id) || !hex4().is_match(&product_id) {
            continue;
        }
        if authorized != "0" && authorized != "1" {
            continue;
        }
        devices.push(UsbPowerDevice {
            sysname,
            vendor_id,
            product_id,
            serial: parts[4].trim().to_string(),
            product: parts[5].trim().to_string(),
            authorized: authorized == "1",
        });
    }
    devices.sort_by(|left, right| left.sysname.cmp(&right.sysname));
    devices
}

/// Busca el dispositivo USB que corresponde a un mando.
pub fn find_usb_power(
    devices: &[UsbPowerDevice],
    vendor_id: &str,
    product_id: &str,
    serial: &str,
    sysname: &str,
    trust_sysname: bool,
) -> Option<UsbPowerDevice> {
    if !sysname.is_empty() {
        for device in devices {
            if device.sysname != sysname {
                continue;
            }
            if !vendor_id.is_empty() && device.vendor_id != vendor_id.to_lowercase() {
                continue;
            }
            if !product_id.is_empty() && device.product_id != product_id.to_lowercase() {
                continue;
            }
            if !trust_sysname && !serial.is_empty() && device.serial != serial {
                continue;
            }
            return Some(device.clone());
        }
    }
    let vendor_id = vendor_id.to_lowercase();
    let product_id = product_id.to_lowercase();
    let mut candidates: Vec<&UsbPowerDevice> = devices
        .iter()
        .filter(|device| device.vendor_id == vendor_id && device.product_id == product_id)
        .collect();
    if !serial.is_empty() {
        let with_serial: Vec<&UsbPowerDevice> = candidates
            .iter()
            .copied()
            .filter(|device| device.serial == serial)
            .collect();
        if !with_serial.is_empty() {
            candidates = with_serial;
        }
    }
    if candidates.len() == 1 {
        Some(candidates[0].clone())
    } else {
        None
    }
}

fn parent_hub_sysname(sysname: &str) -> String {
    if !usb_sysname_regex().is_match(sysname) {
        return String::new();
    }
    if sysname.contains('.') {
        let parent = sysname
            .rsplit_once('.')
            .map(|(parent, _)| parent)
            .unwrap_or("");
        return parent.to_string();
    }
    let bus = sysname.split_once('-').map(|(bus, _)| bus).unwrap_or("");
    format!("usb{bus}")
}

/// Indica si el hub del dispositivo soporta apagado por puerto.
pub fn hub_port_power_switching(host: &Host, sysname: &str, directory: &str) -> Option<bool> {
    let parent = parent_hub_sysname(sysname);
    if parent.is_empty() {
        return None;
    }
    let base = Path::new(directory).join(&parent);
    let bus = read_attr(host, &base.join("busnum"));
    let address = read_attr(host, &base.join("devnum"));
    if !bus.chars().all(|c| c.is_ascii_digit()) || !address.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let argv = vec![
        "lsusb".to_string(),
        "-v".to_string(),
        "-s".to_string(),
        format!("{bus}:{address}"),
    ];
    let result = host.run(&argv, None, 20.0, false).ok()?;
    if !result.ok() {
        return None;
    }
    let output = &result.stdout;
    if output.contains("Per-port power switching") {
        return Some(true);
    }
    if output.contains("No power switching") || output.contains("Ganged power switching") {
        return Some(false);
    }
    None
}

/// Devuelve el `disable` del puerto USB que contiene al dispositivo.
pub fn usb_port_disable_path(sysname: &str, directory: &str) -> String {
    if !usb_sysname_regex().is_match(sysname) {
        return String::new();
    }
    let (parent, interface, port_name) = if sysname.contains('.') {
        let (parent, port) = sysname.rsplit_once('.').unwrap_or((sysname, ""));
        (
            parent.to_string(),
            format!("{parent}:1.0"),
            format!("{parent}-port{port}"),
        )
    } else {
        let (bus, port) = sysname.split_once('-').unwrap_or((sysname, ""));
        let parent = format!("usb{bus}");
        (
            parent.clone(),
            format!("{bus}-0:1.0"),
            format!("{parent}-port{port}"),
        )
    };
    let port = if sysname.contains('.') {
        sysname.rsplit_once('.').map(|(_, port)| port).unwrap_or("")
    } else {
        sysname.split_once('-').map(|(_, port)| port).unwrap_or("")
    };
    if !port.chars().all(|c| c.is_ascii_digit()) {
        return String::new();
    }
    format!("{directory}/{parent}/{interface}/{port_name}/disable")
}

/// Indica si el puerto está apagado, o `None` si no se puede consultar.
pub fn read_usb_port_disabled(host: &Host, sysname: &str, directory: &str) -> Option<bool> {
    let path = usb_port_disable_path(sysname, directory);
    if path.is_empty() {
        return None;
    }
    let value = read_attr(host, Path::new(&path));
    match value.as_str() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// Lee un dispositivo USB puntual, sin depender del escaneo por lotes.
pub fn read_usb_power(
    host: &Host,
    sysname: &str,
    vendor_id: &str,
    product_id: &str,
    serial: &str,
    directory: &str,
) -> Option<UsbPowerDevice> {
    if !usb_sysname_regex().is_match(sysname) {
        return None;
    }
    let base = Path::new(directory).join(sysname);
    let found_vendor = read_attr(host, &base.join("idVendor")).to_lowercase();
    let found_product = read_attr(host, &base.join("idProduct")).to_lowercase();
    let authorized = read_attr(host, &base.join("authorized"));
    if !hex4().is_match(&found_vendor) || !hex4().is_match(&found_product) {
        return None;
    }
    if authorized != "0" && authorized != "1" {
        return None;
    }
    if !vendor_id.is_empty() && found_vendor != vendor_id.to_lowercase() {
        return None;
    }
    if !product_id.is_empty() && found_product != product_id.to_lowercase() {
        return None;
    }
    let found_serial = read_attr(host, &base.join("serial"));
    if !serial.is_empty() && found_serial != serial {
        return None;
    }
    Some(UsbPowerDevice {
        sysname: sysname.to_string(),
        vendor_id: found_vendor,
        product_id: found_product,
        serial: found_serial,
        product: read_attr(host, &base.join("product")),
        authorized: authorized == "1",
    })
}

fn pkexec_error_detail(result: &CommandResult) -> String {
    let detail = if !result.stderr.trim().is_empty() {
        result.stderr.trim()
    } else {
        result.stdout.trim()
    };
    let message = if result.returncode == POLKIT_CANCELLED {
        tr!("Autenticación cancelada. No se cambió el estado.")
    } else if result.returncode == POLKIT_NOT_AUTHORIZED {
        tr!("polkit no autorizó el cambio de estado del dispositivo USB.")
    } else if result.returncode == POLKIT_ERROR {
        tr!("pkexec no pudo iniciar la autenticación.")
    } else {
        tr!(
            "No se pudo cambiar el estado del dispositivo USB (código {code}).",
            "code" => result.returncode
        )
    };
    if detail.is_empty() {
        message
    } else {
        format!("{message}\n{detail}")
    }
}

fn write_sysfs(host: &Host, target: &str, value: &str) -> Result<(), String> {
    let euid = unsafe { libc::geteuid() };
    if euid == 0 && !host.in_flatpak() {
        return std::fs::write(target, value).map_err(|error| {
            tr!(
                "No se pudo escribir {path}: {error}",
                "path" => target,
                "error" => error.to_string()
            )
        });
    }

    let Some(pkexec) = host.which("pkexec") else {
        return Err(tr!(
            "No se encontró pkexec. Instalá polkit o ejecutá la aplicación como root."
        ));
    };
    let argv = vec![
        pkexec,
        "sh".to_string(),
        "-c".to_string(),
        "printf \"%s\\n\" \"$1\" > \"$2\"".to_string(),
        "udev-rule-generator".to_string(),
        value.to_string(),
        target.to_string(),
    ];
    let result = host
        .run(&argv, None, 120.0, false)
        .map_err(|error| error.message)?;
    if !result.ok() {
        return Err(pkexec_error_detail(&result));
    }
    Ok(())
}

/// Conecta o desconecta el puerto USB que contiene al dispositivo.
pub fn set_usb_connection(
    host: &Host,
    sysname: &str,
    connected: bool,
    directory: &str,
) -> Result<(), String> {
    if !usb_sysname_regex().is_match(sysname) {
        return Err(tr!(
            "Dispositivo USB no válido: {value!r}",
            "value" => sysname
        ));
    }

    let port_path = usb_port_disable_path(sysname, directory);
    let mut port_disabled = None;
    if !port_path.is_empty() {
        let value = read_attr(host, Path::new(&port_path));
        if value == "0" || value == "1" {
            port_disabled = Some(value == "1");
        }
    }

    if !connected {
        if !port_path.is_empty() && hub_port_power_switching(host, sysname, directory) == Some(true)
        {
            return write_sysfs(host, &port_path, "1");
        }
        let target: PathBuf = Path::new(directory).join(sysname).join("authorized");
        return write_sysfs(host, &target.to_string_lossy(), "0");
    }

    if port_disabled == Some(true) {
        return write_sysfs(host, &port_path, "0");
    }
    let target: PathBuf = Path::new(directory).join(sysname).join("authorized");
    write_sysfs(host, &target.to_string_lossy(), "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_usb_sysname() {
        let devpaths =
            vec!["/devices/pci0000:00/usb1/1-2/1-2:1.0/input/input20/event18".to_string()];
        assert_eq!(usb_sysname_from_devpaths(&devpaths), "1-2");
        assert_eq!(usb_sysname_from_devpaths(&[]), "");
    }

    #[test]
    fn computes_port_disable_paths() {
        assert_eq!(
            usb_port_disable_path("1-2", "/sys/bus/usb/devices"),
            "/sys/bus/usb/devices/usb1/1-0:1.0/usb1-port2/disable"
        );
        assert_eq!(
            usb_port_disable_path("1-2.3", "/sys/bus/usb/devices"),
            "/sys/bus/usb/devices/1-2/1-2:1.0/1-2-port3/disable"
        );
        assert_eq!(usb_port_disable_path("usb1", "/x"), "");
    }

    #[test]
    fn finds_usb_power_device() {
        let devices = vec![
            UsbPowerDevice {
                sysname: "1-2".into(),
                vendor_id: "045e".into(),
                product_id: "0b13".into(),
                serial: "ABC".into(),
                product: "Xbox".into(),
                authorized: true,
            },
            UsbPowerDevice {
                sysname: "1-3".into(),
                vendor_id: "045e".into(),
                product_id: "0b13".into(),
                serial: "XYZ".into(),
                product: "Xbox".into(),
                authorized: true,
            },
        ];
        assert_eq!(
            find_usb_power(&devices, "045E", "0B13", "ABC", "", false).map(|device| device.sysname),
            Some("1-2".to_string())
        );
        assert!(find_usb_power(&devices, "045e", "0b13", "", "", false).is_none());
        assert_eq!(
            find_usb_power(&devices, "045e", "0b13", "ABC", "1-3", true)
                .map(|device| device.sysname),
            Some("1-3".to_string())
        );
    }

    #[test]
    fn parent_hub_of_port_is_bus_root() {
        assert_eq!(parent_hub_sysname("1-2"), "usb1");
        assert_eq!(parent_hub_sysname("1-2.3"), "1-2");
        assert_eq!(parent_hub_sysname("nope"), "");
    }
}
