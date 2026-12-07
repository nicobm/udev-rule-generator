//! Instalación y eliminación de reglas con polkit/pkexec.
//!
//! Port de `core/privileged.py`.  Cuando la aplicación corre como usuario
//! normal, `pkexec` pide la autenticación al agente de polkit de la sesión.

use std::path::{Path, PathBuf};

use regex::Regex;

use crate::devices::Joystick;
use crate::host::Host;
use crate::rules::validate_rule_filename;
use crate::tr;
use crate::userconfig::device_identity;
use crate::{FileMap, RULES_DIR};

const POLKIT_CANCELLED: i32 = 126;
const POLKIT_NOT_AUTHORIZED: i32 = 127;
const POLKIT_ERROR: i32 = 125;

fn hex4() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| Regex::new(r"^[0-9a-f]{4}$").expect("regex válida"))
}

fn driver_name() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| Regex::new(r"^[A-Za-z0-9_-]+$").expect("regex válida"))
}

fn usb_interface() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| Regex::new(r"^[0-9]+-[0-9.]+:[0-9]+\.[0-9]+$").expect("regex válida"))
}

fn usb_interface_in_path() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"(?:^|/)([0-9]+-[0-9.]+:[0-9]+\.[0-9]+)(?:/|$)").expect("regex válida")
    })
}

fn js_node() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| Regex::new(r"^js([0-9]+)$").expect("regex válida"))
}

/// Reasocia una interfaz USB para que el kernel reasigne su jsX.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbRebind {
    pub driver: String,
    pub interface: String,
}

impl UsbRebind {
    pub fn validate(&self) -> Result<(), String> {
        if !driver_name().is_match(&self.driver) {
            return Err(tr!(
                "Driver USB no válido: {value!r}",
                "value" => self.driver.as_str()
            ));
        }
        if !usb_interface().is_match(&self.interface) {
            return Err(tr!(
                "Interfaz USB no válida: {value!r}",
                "value" => self.interface.as_str()
            ));
        }
        Ok(())
    }
}

/// Escribe en sysfs sin interrumpir el resto de los cambios.
fn write_sysfs(path: &Path, value: &str) {
    let _ = std::fs::write(path, format!("{value}\n"));
}

/// Reasocia interfaces USB en orden, para compactar los índices js.
fn apply_usb_rebinds(rebinds: &[UsbRebind]) -> Result<(), String> {
    let base = Path::new("/sys/bus/usb/drivers");
    for rebind in rebinds {
        rebind.validate()?;
        let device = base.join(&rebind.driver).join(&rebind.interface);
        if !device.exists() {
            continue;
        }
        write_sysfs(&base.join(&rebind.driver).join("unbind"), &rebind.interface);
        write_sysfs(&base.join(&rebind.driver).join("bind"), &rebind.interface);
    }
    Ok(())
}

fn js_index(device: &Joystick) -> Option<usize> {
    let mut indices = Vec::new();
    for node in &device.js_devices {
        let base = Path::new(node)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(captures) = js_node().captures(&base) {
            if let Ok(index) = captures[1].parse::<usize>() {
                indices.push(index);
            }
        }
    }
    indices.into_iter().min()
}

/// Calcula los rebinds USB para eliminar huecos en la numeración js.
pub fn usb_rebinds_for_compaction(
    connected: &[Joystick],
    ignored_ids: &std::collections::HashSet<String>,
) -> Vec<UsbRebind> {
    let mut active: Vec<(usize, &Joystick)> = Vec::new();
    for device in connected {
        if ignored_ids.contains(&device_identity(device)) {
            continue;
        }
        if let Some(index) = js_index(device) {
            active.push((index, device));
        }
    }
    active.sort_by_key(|(index, _)| *index);

    let mut rebinds = Vec::new();
    for (rank, (index, device)) in active.iter().enumerate() {
        if *index == rank {
            continue;
        }
        let driver = device
            .properties
            .get("ID_USB_DRIVER")
            .map(|value| value.trim().to_string())
            .unwrap_or_default();
        if driver.is_empty() {
            continue;
        }
        let mut interface = String::new();
        for path in &device.devpaths {
            if let Some(captures) = usb_interface_in_path().captures(path) {
                interface = captures[1].to_string();
                break;
            }
        }
        if interface.is_empty() {
            continue;
        }
        rebinds.push(UsbRebind { driver, interface });
    }
    rebinds
}

/// Unbind/bind de un dispositivo HID para la sección Ignorados.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidBindingChange {
    pub vendor_id: String,
    pub product_id: String,
    pub bound: bool,
    pub driver: String,
}

impl HidBindingChange {
    pub fn validate(&self) -> Result<(), String> {
        if !hex4().is_match(&self.vendor_id) {
            return Err(tr!(
                "VID no válido: {value!r}",
                "value" => self.vendor_id.as_str()
            ));
        }
        if !hex4().is_match(&self.product_id) {
            return Err(tr!(
                "PID no válido: {value!r}",
                "value" => self.product_id.as_str()
            ));
        }
        if !self.driver.is_empty() && !driver_name().is_match(&self.driver) {
            return Err(tr!(
                "Driver HID no válido: {value!r}",
                "value" => self.driver.as_str()
            ));
        }
        Ok(())
    }
}

/// Desvincula o revincula drivers HID según la sección Ignorados.
fn apply_hid_bindings(changes: &[HidBindingChange]) -> Result<(), String> {
    let base = Path::new("/sys/bus/hid");
    for change in changes {
        change.validate()?;
        let pattern = format!(
            "{}:{}",
            change.vendor_id.to_uppercase(),
            change.product_id.to_uppercase()
        );
        let Ok(entries) = std::fs::read_dir(base.join("devices")) else {
            continue;
        };
        let mut devices: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().contains(&pattern))
                    .unwrap_or(false)
            })
            .collect();
        devices.sort();
        for device in devices {
            let driver_link = device.join("driver");
            if change.bound {
                if driver_link.exists() {
                    continue;
                }
                let driver = if change.driver.is_empty() {
                    "hid-generic".to_string()
                } else {
                    change.driver.clone()
                };
                if !driver_name().is_match(&driver) {
                    return Err(tr!(
                        "Driver HID no válido: {value!r}",
                        "value" => driver.clone()
                    ));
                }
                let bind = base.join("drivers").join(&driver).join("bind");
                if !bind.parent().map(|parent| parent.is_dir()).unwrap_or(false) {
                    continue;
                }
                let name = device
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                write_sysfs(&bind, &name);
            } else {
                if !driver_link.exists() {
                    continue;
                }
                let driver = std::fs::read_link(&driver_link)
                    .ok()
                    .and_then(|target| {
                        target
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                    .unwrap_or_default();
                if driver.is_empty() {
                    continue;
                }
                let name = device
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                write_sysfs(&base.join("drivers").join(&driver).join("unbind"), &name);
            }
        }
    }
    Ok(())
}

/// Resultado de una instalación o eliminación.
#[derive(Debug, Clone, Default)]
pub struct InstallResult {
    pub filenames: Vec<String>,
    pub target_dir: String,
    pub used_pkexec: bool,
    pub reloaded: bool,
    pub trigger: String,
    pub warning: Option<String>,
}

fn run_udevadm_local(host: &Host, trigger: &str) -> bool {
    if host.which("udevadm").is_none() {
        return false;
    }
    let run = |args: &[&str], timeout: f64| -> bool {
        let argv: Vec<String> = args.iter().map(|item| item.to_string()).collect();
        host.run(&argv, None, timeout, false)
            .map(|result| result.ok())
            .unwrap_or(false)
    };
    if !run(&["udevadm", "control", "--reload-rules"], 60.0) {
        return false;
    }
    if trigger == "add" {
        run(
            &[
                "udevadm",
                "trigger",
                "--action=add",
                "--subsystem-match=usb",
                "--settle",
            ],
            120.0,
        );
        run(
            &[
                "udevadm",
                "trigger",
                "--action=change",
                "--settle",
                "--subsystem-match=input",
                "--subsystem-match=hidraw",
            ],
            120.0,
        );
    } else {
        run(
            &["udevadm", "trigger", "--action=change", "--settle"],
            120.0,
        );
    }
    true
}

/// Restaura el contexto SELinux del directorio de reglas, si aplica.
fn restorecon(host: &Host) {
    if host.which("restorecon").is_none() {
        return;
    }
    let argv = vec![
        "restorecon".to_string(),
        "-F".to_string(),
        RULES_DIR.to_string(),
    ];
    let _ = host.run(&argv, None, 60.0, false);
}

fn install_as_root(host: &Host, files: &FileMap, trigger: &str) -> Result<InstallResult, String> {
    let mut installed = Vec::new();
    let mut write = || -> std::io::Result<()> {
        std::fs::create_dir_all(RULES_DIR)?;
        for (filename, content) in files {
            let target = Path::new(RULES_DIR).join(filename);
            let temporary = Path::new(RULES_DIR).join(format!(".{filename}.tmp"));
            std::fs::write(&temporary, content)?;
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o644))?;
            std::fs::rename(&temporary, &target)?;
            installed.push(filename.clone());
        }
        Ok(())
    };
    write().map_err(|error| {
        tr!(
            "No se pudo escribir en {directory}: {error}",
            "directory" => RULES_DIR,
            "error" => crate::host::python_os_error(&error, Some(Path::new(RULES_DIR)))
        )
    })?;
    restorecon(host);
    let reloaded = run_udevadm_local(host, trigger);
    Ok(InstallResult {
        filenames: installed,
        target_dir: RULES_DIR.to_string(),
        used_pkexec: false,
        reloaded,
        trigger: trigger.to_string(),
        warning: if reloaded {
            None
        } else {
            Some(tr!(
                "La regla se instaló, pero no se pudo ejecutar udevadm para recargarla."
            ))
        },
    })
}

const HELPER_NAME: &str = "privileged-helper";

/// Lee el script estático que se ejecuta con pkexec.
pub fn helper_source() -> Result<String, String> {
    let candidates: Vec<PathBuf> = {
        let mut list = Vec::new();
        if let Some(value) = std::env::var_os("UDEV_RULE_GENERATOR_DATA") {
            list.push(PathBuf::from(value).join(HELPER_NAME));
        }
        list.push(Path::new("/app/lib/udev-rule-generator/core/data").join(HELPER_NAME));
        if let Ok(exe) = std::env::current_exe() {
            if let Some(directory) = exe.parent() {
                list.push(directory.join("../../data").join(HELPER_NAME));
                list.push(
                    directory
                        .join("../share/udev-rule-generator")
                        .join(HELPER_NAME),
                );
            }
        }
        list.push(PathBuf::from("data").join(HELPER_NAME));
        list
    };
    for path in candidates {
        if let Ok(text) = std::fs::read_to_string(&path) {
            return Ok(text);
        }
    }
    Err(tr!(
        "No se pudo leer el archivo incluido privileged-helper."
    ))
}

fn helper_arguments(
    trigger: &str,
    stage: &Path,
    install_files: &FileMap,
    remove_filenames: &[String],
    hid_changes: &[HidBindingChange],
    usb_rebinds: &[UsbRebind],
) -> Result<Vec<String>, String> {
    let mut arguments = vec![RULES_DIR.to_string(), trigger.to_string()];
    for filename in remove_filenames {
        validate_rule_filename(filename)?;
        arguments.push("remove".to_string());
        arguments.push(filename.clone());
    }
    for filename in install_files.keys() {
        validate_rule_filename(filename)?;
        arguments.push("install".to_string());
        arguments.push(stage.join(filename).to_string_lossy().into_owned());
        arguments.push(filename.clone());
    }
    for change in hid_changes {
        change.validate()?;
        if change.bound {
            arguments.push("hid-bind".to_string());
            arguments.push(change.vendor_id.to_uppercase());
            arguments.push(change.product_id.to_uppercase());
            arguments.push(if change.driver.is_empty() {
                "hid-generic".to_string()
            } else {
                change.driver.clone()
            });
        } else {
            arguments.push("hid-unbind".to_string());
            arguments.push(change.vendor_id.to_uppercase());
            arguments.push(change.product_id.to_uppercase());
        }
    }
    for rebind in usb_rebinds {
        rebind.validate()?;
        arguments.push("usb-rebind".to_string());
        arguments.push(rebind.driver.clone());
        arguments.push(rebind.interface.clone());
    }
    Ok(arguments)
}

struct HelperMessages<'a> {
    cancelled: &'a str,
    unauthorized: &'a str,
    failed: &'a str,
    warning_text: Option<&'a str>,
}

#[allow(clippy::too_many_arguments)]
fn run_privileged_helper(
    host: &Host,
    install_files: &FileMap,
    remove_filenames: &[String],
    filenames: Vec<String>,
    hid_changes: &[HidBindingChange],
    usb_rebinds: &[UsbRebind],
    trigger: &str,
    messages: HelperMessages<'_>,
) -> Result<InstallResult, String> {
    let Some(pkexec) = host.which("pkexec") else {
        return Err(tr!(
            "No se encontró pkexec. Instalá polkit (en Fedora: sudo dnf install polkit) o ejecutá la aplicación como root."
        ));
    };

    let mut stage_files = FileMap::new();
    stage_files.insert(HELPER_NAME.to_string(), helper_source()?);
    stage_files.extend(install_files.clone());
    let stage = host.stage_files(&stage_files).map_err(|error| {
        tr!(
            "No se pudo preparar el archivo temporal: {error}",
            "error" => error.message.clone()
        )
    })?;
    let result = (|| -> Result<InstallResult, String> {
        let helper = stage.join(HELPER_NAME);
        host.make_executable(&helper)
            .map_err(|error| error.message)?;
        let arguments = helper_arguments(
            trigger,
            &stage,
            install_files,
            remove_filenames,
            hid_changes,
            usb_rebinds,
        )?;
        let mut argv = vec![pkexec, helper.to_string_lossy().into_owned()];
        argv.extend(arguments);
        let result = host
            .run(&argv, None, 600.0, false)
            .map_err(|error| error.message)?;
        if result.returncode != 0 {
            let detail = if !result.stderr.trim().is_empty() {
                result.stderr.trim()
            } else {
                result.stdout.trim()
            };
            let suffix = if detail.is_empty() {
                String::new()
            } else {
                format!("\n{detail}")
            };
            if result.returncode == POLKIT_CANCELLED {
                return Err(crate::i18n::tr(messages.cancelled, &[]));
            }
            if result.returncode == POLKIT_NOT_AUTHORIZED {
                return Err(format!(
                    "{}{suffix}",
                    crate::i18n::tr(messages.unauthorized, &[])
                ));
            }
            if result.returncode == POLKIT_ERROR {
                return Err(format!(
                    "{}{suffix}",
                    tr!("pkexec no pudo iniciar la autenticación.")
                ));
            }
            return Err(format!(
                "{}{suffix}",
                crate::i18n::tr(
                    messages.failed,
                    &[("code", crate::i18n::Arg::Int(result.returncode as i64))]
                )
            ));
        }
        let reloaded = host.which("udevadm").is_some();
        let warning = if !reloaded {
            messages.warning_text.map(|text| crate::i18n::tr(text, &[]))
        } else {
            None
        };
        Ok(InstallResult {
            filenames,
            target_dir: RULES_DIR.to_string(),
            used_pkexec: true,
            reloaded,
            trigger: trigger.to_string(),
            warning,
        })
    })();
    host.cleanup_stage(&stage);
    result
}

/// Instala uno o más archivos en `/etc/udev/rules.d`.
pub fn install_rule_files(
    host: &Host,
    files: &FileMap,
    trigger: &str,
) -> Result<InstallResult, String> {
    if files.is_empty() {
        return Err(tr!("No hay reglas para instalar."));
    }
    if trigger != "change" && trigger != "add" {
        return Err(tr!(
            "Trigger de udev no válido: {trigger!r}",
            "trigger" => trigger
        ));
    }
    for filename in files.keys() {
        validate_rule_filename(filename)?;
    }

    if unsafe { libc::geteuid() } == 0 && !host.in_flatpak() {
        return install_as_root(host, files, trigger);
    }
    let filenames = files.keys().cloned().collect();
    run_privileged_helper(
        host,
        files,
        &[],
        filenames,
        &[],
        &[],
        trigger,
        HelperMessages {
            cancelled: "Autenticación cancelada. No se instaló nada.",
            unauthorized: "polkit no autorizó la operación. No se instaló nada.",
            failed: "La instalación falló (código {code}).",
            warning_text: Some("La regla se instaló, pero no se encontró udevadm para recargarla."),
        },
    )
}

fn apply_as_root(
    host: &Host,
    install_files: &FileMap,
    remove_filenames: &[String],
    hid_changes: &[HidBindingChange],
    usb_rebinds: &[UsbRebind],
    trigger: &str,
) -> Result<InstallResult, String> {
    let mut installed = Vec::new();
    let mut apply = || -> std::io::Result<()> {
        std::fs::create_dir_all(RULES_DIR)?;
        for filename in remove_filenames {
            match std::fs::remove_file(Path::new(RULES_DIR).join(filename)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        for (filename, content) in install_files {
            let target = Path::new(RULES_DIR).join(filename);
            let temporary = Path::new(RULES_DIR).join(format!(".{filename}.tmp"));
            std::fs::write(&temporary, content)?;
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o644))?;
            std::fs::rename(&temporary, &target)?;
            installed.push(filename.clone());
        }
        Ok(())
    };
    apply().map_err(|error| {
        tr!(
            "No se pudo escribir en {directory}: {error}",
            "directory" => RULES_DIR,
            "error" => crate::host::python_os_error(&error, Some(Path::new(RULES_DIR)))
        )
    })?;
    restorecon(host);
    apply_hid_bindings(hid_changes)?;
    apply_usb_rebinds(usb_rebinds)?;
    let reloaded = run_udevadm_local(host, trigger);
    Ok(InstallResult {
        filenames: installed,
        target_dir: RULES_DIR.to_string(),
        used_pkexec: false,
        reloaded,
        trigger: trigger.to_string(),
        warning: if reloaded {
            None
        } else {
            Some(tr!(
                "La regla se instaló, pero no se pudo ejecutar udevadm para recargarla."
            ))
        },
    })
}

/// Aplica reglas, bindings HID y rebinds USB en una autenticación.
pub fn apply_rule_changes(
    host: &Host,
    install_files: &FileMap,
    remove_filenames: &[String],
    hid_changes: &[HidBindingChange],
    usb_rebinds: &[UsbRebind],
    trigger: &str,
) -> Result<InstallResult, String> {
    if install_files.is_empty()
        && remove_filenames.is_empty()
        && hid_changes.is_empty()
        && usb_rebinds.is_empty()
    {
        return Err(tr!("No hay cambios para aplicar."));
    }
    if trigger != "change" && trigger != "add" {
        return Err(tr!(
            "Trigger de udev no válido: {trigger!r}",
            "trigger" => trigger
        ));
    }
    for filename in install_files.keys() {
        validate_rule_filename(filename)?;
    }
    for filename in remove_filenames {
        validate_rule_filename(filename)?;
    }
    for change in hid_changes {
        change.validate()?;
    }
    for rebind in usb_rebinds {
        rebind.validate()?;
    }

    if unsafe { libc::geteuid() } == 0 && !host.in_flatpak() {
        return apply_as_root(
            host,
            install_files,
            remove_filenames,
            hid_changes,
            usb_rebinds,
            trigger,
        );
    }
    let filenames = install_files.keys().cloned().collect();
    run_privileged_helper(
        host,
        install_files,
        remove_filenames,
        filenames,
        hid_changes,
        usb_rebinds,
        trigger,
        HelperMessages {
            cancelled: "Autenticación cancelada. No se cambió nada.",
            unauthorized: "polkit no autorizó la operación. No se cambió nada.",
            failed: "No se pudieron aplicar los cambios (código {code}).",
            warning_text: Some("La regla se instaló, pero no se encontró udevadm para recargarla."),
        },
    )
}

fn remove_as_root(host: &Host, filenames: &[String]) -> Result<InstallResult, String> {
    let mut removed = Vec::new();
    for filename in filenames {
        let target = Path::new(RULES_DIR).join(filename);
        match std::fs::remove_file(&target) {
            Ok(()) => removed.push(filename.clone()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(tr!(
                    "No se pudo eliminar {path}: {error}",
                    "path" => target.to_string_lossy().into_owned(),
                    "error" => crate::host::python_os_error(&error, Some(&target))
                ));
            }
        }
    }
    let reloaded = run_udevadm_local(host, "change");
    Ok(InstallResult {
        filenames: removed,
        target_dir: RULES_DIR.to_string(),
        used_pkexec: false,
        reloaded,
        trigger: "change".to_string(),
        warning: if reloaded {
            None
        } else {
            Some(tr!("No se pudo ejecutar udevadm."))
        },
    })
}

/// Elimina reglas de `/etc/udev/rules.d` y recarga udev.
pub fn remove_rule_files(host: &Host, filenames: &[String]) -> Result<InstallResult, String> {
    if filenames.is_empty() {
        return Err(tr!("No hay reglas para eliminar."));
    }
    for filename in filenames {
        validate_rule_filename(filename)?;
    }
    if unsafe { libc::geteuid() } == 0 && !host.in_flatpak() {
        return remove_as_root(host, filenames);
    }
    run_privileged_helper(
        host,
        &FileMap::new(),
        filenames,
        filenames.to_vec(),
        &[],
        &[],
        "change",
        HelperMessages {
            cancelled: "Autenticación cancelada. No se eliminó nada.",
            unauthorized: "polkit no autorizó la operación. No se eliminó nada.",
            failed: "No se pudieron eliminar las reglas (código {code}).",
            warning_text: None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_rebinds() {
        assert!(UsbRebind {
            driver: "usbhid".into(),
            interface: "1-2:1.0".into()
        }
        .validate()
        .is_ok());
        assert!(UsbRebind {
            driver: "usb hid".into(),
            interface: "1-2:1.0".into()
        }
        .validate()
        .is_err());
        assert!(UsbRebind {
            driver: "usbhid".into(),
            interface: "../x".into()
        }
        .validate()
        .is_err());
    }

    #[test]
    fn validates_hid_changes() {
        assert!(HidBindingChange {
            vendor_id: "045e".into(),
            product_id: "0b13".into(),
            bound: false,
            driver: String::new()
        }
        .validate()
        .is_ok());
        assert!(HidBindingChange {
            vendor_id: "045E".into(),
            product_id: "0b13".into(),
            bound: false,
            driver: String::new()
        }
        .validate()
        .is_err());
    }

    #[test]
    fn computes_rebinds_for_holes() {
        use crate::devices::make_joystick;
        let mut first = make_joystick("k1", "Pad 1", "045e", "0b13", "usb");
        first.js_devices = vec!["/dev/input/js0".into()];
        first
            .properties
            .insert("ID_USB_DRIVER".into(), "usbhid".into());
        first.devpaths = vec!["/devices/usb1/1-2/1-2:1.0".into()];
        let mut second = make_joystick("k2", "Pad 2", "054c", "09cc", "usb");
        second.js_devices = vec!["/dev/input/js2".into()];
        second
            .properties
            .insert("ID_USB_DRIVER".into(), "usbhid".into());
        second.devpaths = vec!["/devices/usb1/1-3/1-3:1.0".into()];
        let rebinds = usb_rebinds_for_compaction(&[first, second], &Default::default());
        assert_eq!(
            rebinds,
            vec![UsbRebind {
                driver: "usbhid".into(),
                interface: "1-3:1.0".into()
            }]
        );
    }
}
