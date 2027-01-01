//! Instalación y eliminación de reglas con polkit/pkexec.
//!
//! Port de `core/privileged.py`.  Cuando la aplicación corre como usuario
//! normal, `pkexec` pide la autenticación al agente de polkit de la sesión.

use std::path::{Path, PathBuf};

use crate::devices::Joystick;
use crate::host::Host;
use crate::patterns;
use crate::rules::validate_rule_filename;
use crate::tr;
use crate::userconfig::device_identity;
use crate::{FileMap, RULES_DIR};

const POLKIT_CANCELLED: i32 = 126;
const POLKIT_NOT_AUTHORIZED: i32 = 127;
const POLKIT_ERROR: i32 = 125;

/// Reasocia una interfaz USB para que el kernel reasigne su jsX.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbRebind {
    pub driver: String,
    pub interface: String,
}

impl UsbRebind {
    pub fn validate(&self) -> Result<(), String> {
        if !patterns::is_driver_name(&self.driver) {
            return Err(tr!(
                "Driver USB no válido: {value!r}",
                "value" => self.driver.as_str()
            ));
        }
        if !patterns::is_usb_interface(&self.interface) {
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
        if let Some(index) = patterns::js_node_number(&base) {
            indices.push(index);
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
            if let Some(found) = patterns::usb_interface_from_path(path) {
                interface = found;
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
        if !patterns::is_lower_hex4(&self.vendor_id) {
            return Err(tr!(
                "VID no válido: {value!r}",
                "value" => self.vendor_id.as_str()
            ));
        }
        if !patterns::is_lower_hex4(&self.product_id) {
            return Err(tr!(
                "PID no válido: {value!r}",
                "value" => self.product_id.as_str()
            ));
        }
        if !self.driver.is_empty() && !patterns::is_driver_name(&self.driver) {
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
                if !patterns::is_driver_name(&driver) {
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

/// Comandos de `udevadm trigger` acotados a los subsistemas que usan las
/// reglas de la aplicación. Nunca se disparan eventos de `net` (Ethernet,
/// Wi-Fi, etc.).
fn udevadm_trigger_commands(trigger: &str) -> Vec<Vec<String>> {
    let change = vec![
        "udevadm".to_string(),
        "trigger".to_string(),
        "--action=change".to_string(),
        "--settle".to_string(),
        "--subsystem-match=input".to_string(),
        "--subsystem-match=hidraw".to_string(),
        "--subsystem-match=usb".to_string(),
        "--subsystem-match=hid".to_string(),
    ];
    if trigger == "add" {
        vec![
            vec![
                "udevadm".to_string(),
                "trigger".to_string(),
                "--action=add".to_string(),
                "--subsystem-match=usb".to_string(),
                "--settle".to_string(),
            ],
            change,
        ]
    } else {
        vec![change]
    }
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
    for command in udevadm_trigger_commands(trigger) {
        let _ = host.run(&command, None, 120.0, false);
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

pub(crate) const HELPER_NAME: &str = "privileged-helper";
const HELPER_BINARY_NAME: &str = "udev-rule-generator-gui";

/// Devuelve los bytes del binario de la GUI, que también atiende `--helper`.
pub fn helper_binary() -> Result<Vec<u8>, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(value) = std::env::var_os("UDEV_RULE_GENERATOR_HELPER") {
        candidates.push(PathBuf::from(value));
    }
    candidates.push(Path::new("/app/bin").join(HELPER_BINARY_NAME));
    if let Ok(exe) = std::env::current_exe() {
        candidates.push(exe.clone());
        if let Some(directory) = exe.parent() {
            candidates.push(directory.join(HELPER_BINARY_NAME));
        }
    }
    candidates.push(Path::new("target/release").join(HELPER_BINARY_NAME));
    candidates.push(Path::new("target/debug").join(HELPER_BINARY_NAME));
    for path in candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            return Ok(bytes);
        }
    }
    Err(tr!(
        "No se pudo leer el binario que hace las operaciones privilegiadas."
    ))
}

/// Modo interno `--helper`: aplica los cambios ya validados como root.
pub fn helper_main(args: &[String]) -> i32 {
    match helper_apply(args, true) {
        Ok(()) => 0,
        Err((code, message)) => {
            if !message.is_empty() {
                eprintln!("{message}");
            }
            code
        }
    }
}

fn valid_sysfs_target(target: &str) -> bool {
    let Some(relative) = target.strip_prefix("/sys/bus/usb/devices/") else {
        return false;
    };
    let mut segments = relative.split('/');
    let Some(attribute) = segments.next_back() else {
        return false;
    };
    if attribute != "authorized" && attribute != "disable" {
        return false;
    }
    let mut count = 0usize;
    for segment in segments {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || !segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
        {
            return false;
        }
        count += 1;
    }
    count > 0
}

/// Modo interno `--helper-write-sysfs`: escribe un valor 0/1 en un atributo USB validado.
pub fn helper_write_sysfs_main(args: &[String]) -> i32 {
    if args.len() != 2 {
        eprintln!("uso: udev-rule-generator-gui --helper-write-sysfs <ruta> <valor>");
        return 2;
    }
    let target = &args[0];
    let value = &args[1];
    if !valid_sysfs_target(target) {
        eprintln!("ruta sysfs no válida: {target}");
        return 2;
    }
    if value != "0" && value != "1" {
        eprintln!("valor sysfs no válido: {value}");
        return 2;
    }
    match std::fs::write(target, format!("{value}\n")) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

fn valid_helper_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.starts_with('.')
}

fn valid_driver(driver: &str) -> bool {
    !driver.is_empty()
        && driver
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-_".contains(character))
}

fn helper_apply(args: &[String], system: bool) -> Result<(), (i32, String)> {
    if args.len() < 2 {
        return Err((
            2,
            "uso: udev-rule-generator-gui --helper <rules_dir> <change|add> <acción>...".to_string(),
        ));
    }
    let rules_dir = PathBuf::from(&args[0]);
    let trigger = args[1].clone();
    let existed = rules_dir.is_dir();
    std::fs::create_dir_all(&rules_dir).map_err(|error| {
        (
            1,
            tr!(
                "no se pudo crear {path}: {error}",
                "path" => rules_dir.to_string_lossy().into_owned(),
                "error" => error.to_string()
            ),
        )
    })?;
    if !existed {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&rules_dir, std::fs::Permissions::from_mode(0o755));
    }

    let mut index = 2usize;
    let next = |index: &mut usize| -> Result<String, (i32, String)> {
        let value = args
            .get(*index)
            .cloned()
            .ok_or_else(|| (2, "faltan argumentos para la operación".to_string()))?;
        *index += 1;
        Ok(value)
    };
    while index < args.len() {
        let action = args[index].clone();
        index += 1;
        match action.as_str() {
            "remove" => {
                let name = next(&mut index)?;
                if !valid_helper_name(&name) {
                    return Err((2, format!("nombre no válido: {name}")));
                }
                let target = rules_dir.join(&name);
                match std::fs::remove_file(&target) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => {
                        return Err((
                            1,
                            tr!(
                                "no se pudo eliminar {path}: {error}",
                                "path" => target.to_string_lossy().into_owned(),
                                "error" => error.to_string()
                            ),
                        ));
                    }
                }
            }
            "install" => {
                let source = next(&mut index)?;
                let name = next(&mut index)?;
                if !valid_helper_name(&name) {
                    return Err((2, format!("nombre no válido: {name}")));
                }
                let target = rules_dir.join(&name);
                std::fs::copy(&source, &target).map_err(|error| {
                    (
                        1,
                        tr!(
                            "no se pudo instalar {source}: {error}",
                            "source" => source.clone(),
                            "error" => error.to_string()
                        ),
                    )
                })?;
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644));
            }
            "hid-bind" => {
                let vendor = next(&mut index)?;
                let product = next(&mut index)?;
                let driver = next(&mut index)?;
                if !valid_driver(&driver) {
                    return Err((2, format!("driver no válido: {driver}")));
                }
                let drivers = Path::new("/sys/bus/hid/drivers");
                if !drivers.join(&driver).is_dir() {
                    continue;
                }
                for device in hid_devices(&vendor, &product) {
                    if device.join("driver").exists() {
                        continue;
                    }
                    let Some(name) = device.file_name() else {
                        continue;
                    };
                    let _ = std::fs::write(
                        drivers.join(&driver).join("bind"),
                        format!("{}\n", name.to_string_lossy()),
                    );
                }
            }
            "hid-unbind" => {
                let vendor = next(&mut index)?;
                let product = next(&mut index)?;
                for device in hid_devices(&vendor, &product) {
                    let driver_link = device.join("driver");
                    if !driver_link.exists() {
                        continue;
                    }
                    let Ok(target) = std::fs::read_link(&driver_link) else {
                        continue;
                    };
                    let Some(driver) = target.file_name() else {
                        continue;
                    };
                    let Some(name) = device.file_name() else {
                        continue;
                    };
                    let _ = std::fs::write(
                        Path::new("/sys/bus/hid/drivers")
                            .join(driver)
                            .join("unbind"),
                        format!("{}\n", name.to_string_lossy()),
                    );
                }
            }
            "usb-rebind" => {
                let driver = next(&mut index)?;
                let interface = next(&mut index)?;
                if !valid_driver(&driver) || interface.contains('/') {
                    return Err((2, format!("interfaz USB no válida: {interface}")));
                }
                let base = Path::new("/sys/bus/usb/drivers").join(&driver);
                if base.join(&interface).exists() {
                    let _ = std::fs::write(base.join("unbind"), format!("{interface}\n"));
                    let _ = std::fs::write(base.join("bind"), format!("{interface}\n"));
                }
            }
            other => {
                return Err((2, format!("acción desconocida: {other}")));
            }
        }
    }

    if system {
        run_ignored("restorecon", &["-F", &rules_dir.to_string_lossy()]);
        run_ignored("udevadm", &["control", "--reload-rules"]);
        for command in udevadm_trigger_commands(&trigger) {
            let args: Vec<&str> = command.iter().skip(1).map(String::as_str).collect();
            run_ignored("udevadm", &args);
        }
    }
    Ok(())
}

fn hid_devices(vendor: &str, product: &str) -> Vec<PathBuf> {
    let pattern = format!("{vendor}:{product}");
    let Ok(entries) = std::fs::read_dir("/sys/bus/hid/devices") else {
        return Vec::new();
    };
    let mut devices: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().contains(&pattern))
                .unwrap_or(false)
        })
        .collect();
    devices.sort();
    devices
}

fn run_ignored(program: &str, args: &[&str]) {
    let _ = std::process::Command::new(program)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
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
    if no_new_privs() {
        return Err(tr!(
            "La aplicación se está ejecutando en un entorno restringido (no_new_privs); pkexec no puede pedir autenticación. Iniciá la aplicación desde el menú de aplicaciones o una terminal normal."
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let setuid = std::fs::metadata(&pkexec)
            .map(|metadata| metadata.permissions().mode() & 0o4000 != 0)
            .unwrap_or(false);
        if !setuid {
            return Err(tr!(
                "pkexec no tiene el bit setuid; no puede elevar privilegios. Revisá la instalación de polkit."
            ));
        }
    }

    let helper = helper_binary()?;
    let stage = host
        .stage_files(install_files, HELPER_NAME, &helper)
        .map_err(|error| {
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
        let mut argv = vec![
            pkexec,
            helper.to_string_lossy().into_owned(),
            "--helper".to_string(),
        ];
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
                if detail.contains("Only trusted callers")
                    || detail.contains("pkexec must be setuid root")
                {
                    return Err(tr!(
                        "polkit no pudo autorizar la operación: pkexec no está siendo ejecutado como setuid root o la aplicación está dentro de un entorno restringido (sandbox/contenedor). Iniciá la aplicación desde el menú o una terminal normal."
                    ));
                }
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

fn no_new_privs() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .is_some_and(|status| {
            status.lines().any(|line| {
                line.strip_prefix("NoNewPrivs:")
                    .is_some_and(|value| value.trim() == "1")
            })
        })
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

    if crate::host::effective_uid() == 0 {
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

    if crate::host::effective_uid() == 0 {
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
    if crate::host::effective_uid() == 0 {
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
    fn udevadm_triggers_never_include_net() {
        for trigger in ["add", "change"] {
            for command in udevadm_trigger_commands(trigger) {
                assert!(
                    !command.iter().any(|argument| argument.contains("net")),
                    "trigger de red prohibido: {command:?}"
                );
                assert!(command
                    .iter()
                    .any(|argument| argument.starts_with("--subsystem-match=")));
            }
        }
    }

    #[test]
    fn change_trigger_is_scoped_to_app_subsystems() {
        let commands = udevadm_trigger_commands("change");
        assert_eq!(commands.len(), 1);
        let command = &commands[0];
        for subsystem in ["input", "hidraw", "usb", "hid"] {
            assert!(command.contains(&format!("--subsystem-match={subsystem}")));
        }
    }

    #[test]
    fn helper_installs_and_removes_rules() {
        let directory = crate::test_support::tempdir().expect("tempdir");
        let rules = directory.path().join("rules");
        let source = directory.path().join("source.rules");
        std::fs::write(&source, "ACTION!=\"remove\"\n").expect("fuente");
        let install = vec![
            rules.to_string_lossy().into_owned(),
            "change".to_string(),
            "install".to_string(),
            source.to_string_lossy().into_owned(),
            "10-test.rules".to_string(),
        ];
        assert!(helper_apply(&install, false).is_ok());
        assert_eq!(
            std::fs::read_to_string(rules.join("10-test.rules")).expect("regla"),
            "ACTION!=\"remove\"\n"
        );
        let remove = vec![
            rules.to_string_lossy().into_owned(),
            "change".to_string(),
            "remove".to_string(),
            "10-test.rules".to_string(),
        ];
        assert!(helper_apply(&remove, false).is_ok());
        assert!(!rules.join("10-test.rules").exists());
    }

    #[test]
    fn helper_rejects_invalid_names() {
        let directory = crate::test_support::tempdir().expect("tempdir");
        let rules = directory.path().join("rules");
        let args = vec![
            rules.to_string_lossy().into_owned(),
            "change".to_string(),
            "remove".to_string(),
            "../fuera.rules".to_string(),
        ];
        assert!(matches!(helper_apply(&args, false), Err((2, _))));
    }

    #[test]
    fn helper_rejects_unknown_actions() {
        let directory = crate::test_support::tempdir().expect("tempdir");
        let rules = directory.path().join("rules");
        let args = vec![
            rules.to_string_lossy().into_owned(),
            "change".to_string(),
            "otra".to_string(),
        ];
        assert!(matches!(helper_apply(&args, false), Err((2, _))));
    }

    #[test]
    fn helper_requires_arguments() {
        assert!(matches!(helper_apply(&[], false), Err((2, _))));
    }

    #[test]
    fn validates_sysfs_targets() {
        assert!(valid_sysfs_target(
            "/sys/bus/usb/devices/1-2/authorized"
        ));
        assert!(valid_sysfs_target(
            "/sys/bus/usb/devices/usb1/1-0:1.0/usb1-port2/disable"
        ));
        for target in [
            "/etc/passwd",
            "/sys/bus/usb/devices/../authorized",
            "/sys/bus/usb/devices/1-2/other",
            "/sys/bus/usb/devices/1-2//authorized",
            "/sys/bus/usb/devices/1-2",
        ] {
            assert!(!valid_sysfs_target(target), "{target}");
        }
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
