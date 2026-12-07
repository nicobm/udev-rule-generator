//! Interfaz de terminal del generador de reglas udev.
//!
//! Port de `core/cli.py`.

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::backup::{create_backup, import_backup};
use crate::devices::{detect_joysticks, find_joystick, Joystick};
use crate::host::Host;
use crate::i18n::is_english;
use crate::installed::list_installed_rules;
use crate::known::{KnownDevice, KnownDevices};
use crate::presets::{preset_files, presets_trigger, select_presets, Preset};
use crate::privileged::{install_rule_files, remove_rule_files, InstallResult};
use crate::rules::{build_rule, validate_rule_filename, RuleAction, RuleSpec};
use crate::tr;
use crate::userconfig::device_identity;
use crate::{FileMap, ISSUE_URL, PROJECT_URL};

/// Colores ANSI opcionales.
#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub enabled: bool,
}

impl Colors {
    pub fn new(enabled: bool) -> Self {
        Self { enabled }
    }

    fn wrap(&self, code: &str, text: &str) -> String {
        if self.enabled {
            format!("\u{1b}[{code}m{text}\u{1b}[0m")
        } else {
            text.to_string()
        }
    }

    pub fn bold(&self, text: &str) -> String {
        self.wrap("1", text)
    }

    pub fn dim(&self, text: &str) -> String {
        self.wrap("2", text)
    }

    pub fn red(&self, text: &str) -> String {
        self.wrap("31", text)
    }

    pub fn green(&self, text: &str) -> String {
        self.wrap("32", text)
    }

    pub fn yellow(&self, text: &str) -> String {
        self.wrap("33", text)
    }

    pub fn cyan(&self, text: &str) -> String {
        self.wrap("36", text)
    }
}

fn colors() -> Colors {
    Colors::new(std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none())
}

fn ask(prompt: &str, default: &str) -> Result<String, String> {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(0) => Err("interrumpido".to_string()),
        Ok(_) => {
            let answer = line.trim();
            if answer.is_empty() {
                Ok(default.to_string())
            } else {
                Ok(answer.to_string())
            }
        }
        Err(_) => Err("interrumpido".to_string()),
    }
}

fn confirm(prompt: &str, default: bool) -> Result<bool, String> {
    let suffix = if default { " [S/n] " } else { " [s/N] " };
    let answer = ask(&format!("{prompt}{suffix}"), "")?.to_lowercase();
    if answer.is_empty() {
        return Ok(default);
    }
    Ok(matches!(answer.as_str(), "s" | "si" | "sí" | "y" | "yes"))
}

fn print_banner(colors: &Colors) {
    println!();
    println!("{}", colors.bold(&crate::version_string()));
    println!(
        "{}",
        colors.dim(&tr!("Reglas udev para habilitar joysticks y gamepads"))
    );
    println!("{}", colors.dim(PROJECT_URL));
    println!();
}

/// Un dispositivo conectado o un registro guardado sin conectar.
#[derive(Debug, Clone)]
pub struct CliDevice {
    pub device: Joystick,
    pub connected: bool,
    pub saved: Option<KnownDevice>,
    pub alias: String,
}

/// Combina los dispositivos conectados con todos los guardados.
pub fn collect_devices(host: &Host) -> Vec<CliDevice> {
    let mut store = KnownDevices::new(None);
    store.reconcile(&list_installed_rules(host));
    let connected = detect_joysticks(host);
    let by_identity: indexmap::IndexMap<String, Joystick> = connected
        .iter()
        .map(|device| (device_identity(device), device.clone()))
        .collect();
    let mut entries: Vec<CliDevice> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for record in store.devices() {
        if record.action != "allow" || record.hidden {
            continue;
        }
        let device = by_identity
            .get(&record.id)
            .cloned()
            .unwrap_or_else(|| record.to_joystick());
        entries.push(CliDevice {
            device,
            connected: by_identity.contains_key(&record.id),
            saved: Some(record.clone()),
            alias: store.alias_for(&record.id),
        });
        seen.insert(record.id);
    }
    for device in connected {
        let identity = device_identity(&device);
        if !seen.contains(&identity) {
            entries.push(CliDevice {
                device,
                connected: true,
                saved: None,
                alias: store.alias_for(&identity),
            });
        }
    }
    entries
}

fn print_devices(devices: &[CliDevice], colors: &Colors) {
    if devices.is_empty() {
        println!(
            "{}",
            colors.yellow(&tr!("No hay joysticks detectados ni guardados."))
        );
        println!(
            "{}",
            colors.dim(&tr!(
                "Conectá un mando por USB o Bluetooth para crear su primera regla."
            ))
        );
        return;
    }
    for (index, entry) in devices.iter().enumerate() {
        let device = &entry.device;
        let display_name = if entry.alias.is_empty() {
            device.display_name()
        } else {
            entry.alias.clone()
        };
        println!(
            "  {}) {}",
            colors.bold(&format!("{:>2}", index + 1)),
            colors.bold(&display_name)
        );
        if !entry.alias.is_empty() {
            println!(
                "      {}",
                colors.dim(&format!(
                    "{}{}",
                    tr!("nombre original: "),
                    device.display_name()
                ))
            );
        }
        let serial = if device.serial.is_empty() {
            String::new()
        } else {
            format!(" · serial {}", device.serial)
        };
        let status = if entry.saved.is_none() {
            tr!("Conectado · sin regla guardada")
        } else if entry.connected {
            tr!("Conectado")
        } else {
            tr!("Guardado · desconectado")
        };
        let rule_state = if entry
            .saved
            .as_ref()
            .map(|saved| saved.active)
            .unwrap_or(false)
        {
            tr!("Habilitada")
        } else {
            tr!("Deshabilitada")
        };
        println!(
            "      {} · {}{} · {} · {}",
            colors.cyan(&device.bus_label()),
            device.identifier(),
            serial,
            status,
            rule_state
        );
        if entry.connected {
            println!("      {}", colors.dim(&device.nodes_label()));
            if !device.input_names.is_empty() && device.input_names[0] != device.display_name() {
                println!(
                    "      {}",
                    colors.dim(&format!(
                        "{}{}",
                        tr!("nombre de entrada: "),
                        device.input_names[0]
                    ))
                );
            }
        }
    }
}

fn print_rule_preview(spec: &RuleSpec, colors: &Colors) {
    println!();
    println!(
        "{}",
        colors.bold(&tr!(
            "Vista previa: /etc/udev/rules.d/{filename}",
            "filename" => spec.filename.clone()
        ))
    );
    println!("{}", colors.dim(&"─".repeat(72)));
    for line in spec.content.trim_end().lines() {
        if line.starts_with('#') {
            println!("{}", colors.dim(line));
        } else {
            println!("{line}");
        }
    }
    println!("{}", colors.dim(&"─".repeat(72)));
}

fn print_install_result(result: &InstallResult, colors: &Colors) {
    for filename in &result.filenames {
        println!(
            "{}",
            colors.green(&tr!(
                "✓ Instalada: {path}/{filename}",
                "path" => result.target_dir.clone(),
                "filename" => filename.clone()
            ))
        );
    }
    if result.used_pkexec {
        println!(
            "{}",
            colors.dim(&tr!("  Instalada con autenticación de polkit."))
        );
    }
    if result.reloaded {
        println!("{}", colors.dim(&tr!("  Reglas recargadas con udevadm.")));
    } else if let Some(warning) = &result.warning {
        println!("{}", colors.yellow(&format!("  {warning}")));
    }
}

fn save_known_device(device: &Joystick, spec: &RuleSpec, colors: &Colors) {
    let mut store = KnownDevices::new(None);
    store.record_rule(device, spec);
    let _ = colors;
}

fn mark_known_inactive(store: &mut KnownDevices, filename: &str, colors: &Colors) {
    let _ = store.mark_inactive_by_filename(filename);
    let _ = colors;
}

fn confirm_and_install(
    host: &Host,
    files: &FileMap,
    trigger: &str,
    colors: &Colors,
    assume_yes: bool,
    dry_run: bool,
    mut on_installed: Option<&mut dyn FnMut(&InstallResult)>,
) -> Result<i32, String> {
    if dry_run {
        for (filename, content) in files {
            println!();
            println!("{}", colors.bold(&format!("--- {filename} ---")));
            println!("{}", content.trim_end());
        }
        println!();
        println!(
            "{}",
            colors.dim(&tr!("Modo --dry-run: no se escribió nada."))
        );
        return Ok(0);
    }

    if !assume_yes {
        if !std::io::stdin().is_terminal() {
            println!();
            println!(
                "{}",
                colors.yellow(&tr!(
                    "Se generó la regla, pero no se instaló porque la entrada no es interactiva. Usá --yes para instalarla."
                ))
            );
            for (filename, content) in files {
                println!();
                println!("{}", colors.bold(&format!("--- {filename} ---")));
                println!("{}", content.trim_end());
            }
            return Ok(0);
        }
        if !confirm(
            &tr!("¿Instalar en /etc/udev/rules.d con permisos de administrador?"),
            false,
        )? {
            println!("{}", colors.dim(&tr!("No se instaló nada.")));
            return Ok(0);
        }
    }

    println!(
        "{}",
        colors.dim(&tr!(
            "Se abrirá el diálogo de autenticación de polkit/GNOME..."
        ))
    );
    let result = install_rule_files(host, files, trigger)?;
    print_install_result(&result, colors);
    if let Some(callback) = on_installed.as_mut() {
        callback(&result);
    }
    Ok(0)
}

fn cmd_list(host: &Host, as_json: bool, colors: &Colors) -> Result<i32, String> {
    let entries = collect_devices(host);
    if as_json {
        let payload: Vec<Value> = entries
            .iter()
            .map(|entry| {
                let mut item = entry.device.to_dict();
                item.insert("connected".into(), Value::Bool(entry.connected));
                item.insert("saved".into(), Value::Bool(entry.saved.is_some()));
                item.insert("hidden".into(), Value::Bool(false));
                item.insert(
                    "active".into(),
                    Value::Bool(
                        entry
                            .saved
                            .as_ref()
                            .map(|saved| saved.active)
                            .unwrap_or(false),
                    ),
                );
                item.insert(
                    "filename".into(),
                    Value::String(
                        entry
                            .saved
                            .as_ref()
                            .map(|saved| saved.filename.clone())
                            .unwrap_or_default(),
                    ),
                );
                item.insert("alias".into(), Value::String(entry.alias.clone()));
                Value::Object(item)
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_default()
        );
        return Ok(0);
    }
    print_devices(&entries, colors);
    Ok(0)
}

fn cmd_installed(
    host: &Host,
    as_json: bool,
    remove: &[String],
    assume_yes: bool,
    colors: &Colors,
) -> Result<i32, String> {
    let rules = list_installed_rules(host);
    if !remove.is_empty() {
        let available: std::collections::HashSet<&str> =
            rules.iter().map(|rule| rule.filename.as_str()).collect();
        let missing: Vec<&str> = remove
            .iter()
            .filter(|filename| !available.contains(filename.as_str()))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            return Err(tr!(
                "No se encontraron reglas administradas por esta aplicación: {names}",
                "names" => missing.join(", ")
            ));
        }
        for filename in remove {
            validate_rule_filename(filename)?;
        }
        if !assume_yes {
            if !std::io::stdin().is_terminal() {
                return Err(tr!("Para eliminar reglas sin interacción usá --yes."));
            }
            if !confirm(
                &tr!("¿Eliminar {names}?", "names" => remove.join(", ")),
                false,
            )? {
                println!("{}", colors.dim(&tr!("No se eliminó nada.")));
                return Ok(0);
            }
        }
        println!(
            "{}",
            colors.dim(&tr!(
                "Se abrirá el diálogo de autenticación de polkit/GNOME..."
            ))
        );
        let result = remove_rule_files(host, remove)?;
        let mut known_store = KnownDevices::new(None);
        for filename in &result.filenames {
            mark_known_inactive(&mut known_store, filename, colors);
            println!(
                "{}",
                colors.green(&tr!(
                    "✓ Eliminada: {path}/{filename}",
                    "path" => result.target_dir.clone(),
                    "filename" => filename.clone()
                ))
            );
        }
        if result.reloaded {
            println!("{}", colors.dim(&tr!("  Reglas recargadas con udevadm.")));
        }
        return Ok(0);
    }

    if as_json {
        let payload: Vec<Value> = rules
            .iter()
            .map(|rule| Value::Object(rule.to_dict()))
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_default()
        );
        return Ok(0);
    }
    if rules.is_empty() {
        println!(
            "{}",
            colors.dim(&tr!("No hay reglas administradas por esta aplicación."))
        );
        return Ok(0);
    }
    for rule in &rules {
        let kind = if rule.kind == "generated" {
            tr!("generada")
        } else {
            tr!("preconfigurada")
        };
        println!("  {}", colors.bold(&rule.filename));
        println!("      {} · {}", rule.title, colors.dim(&kind));
        if !rule.source.is_empty() {
            println!("      {}", colors.dim(&rule.source));
        }
    }
    Ok(0)
}

fn find_known_device(store: &KnownDevices, selector: &str) -> Option<KnownDevice> {
    let selector = selector.trim();
    if selector.is_empty() {
        return None;
    }
    if selector.chars().all(|c| c.is_ascii_digit()) {
        let index = selector.parse::<usize>().ok()?;
        if index == 0 {
            return None;
        }
        return store.devices().get(index - 1).cloned();
    }
    let devices = store.devices();
    let lowered = selector.to_lowercase();
    if let Some(exact) = devices.iter().find(|device| {
        device.id == selector
            || device.filename == selector
            || store.alias_for(&device.id).to_lowercase() == lowered
    }) {
        return Some(exact.clone());
    }
    let matches: Vec<&KnownDevice> = devices
        .iter()
        .filter(|device| {
            device.name.to_lowercase().contains(&lowered)
                || device.id.to_lowercase().contains(&lowered)
                || device.filename.to_lowercase().contains(&lowered)
                || device.identifier().to_lowercase().contains(&lowered)
                || store
                    .alias_for(&device.id)
                    .to_lowercase()
                    .contains(&lowered)
        })
        .collect();
    if matches.len() == 1 {
        Some(matches[0].clone())
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn cmd_known(
    host: &Host,
    as_json: bool,
    enable: Option<&str>,
    disable: Option<&str>,
    hide: Option<&str>,
    unhide: Option<&str>,
    assume_yes: bool,
    dry_run: bool,
    colors: &Colors,
) -> Result<i32, String> {
    let mut store = KnownDevices::new(None);
    store.reconcile(&list_installed_rules(host));
    let selector = enable.or(disable).or(hide).or(unhide);
    if let Some(selector) = selector {
        let Some(device) = find_known_device(&store, selector) else {
            return Err(tr!(
                "No se encontró un único dispositivo guardado que coincida con {selector!r}.  Usá --known para ver la lista.",
                "selector" => selector
            ));
        };
        if hide.is_some() {
            if device.hidden {
                println!("{}", colors.dim(&tr!("El dispositivo ya está oculto.")));
                return Ok(0);
            }
            if dry_run {
                println!(
                    "{}",
                    colors.bold(&tr!(
                        "Se ocultaría el dispositivo {name}.",
                        "name" => device.name.clone()
                    ))
                );
                if device.active && !device.filename.is_empty() {
                    println!(
                        "{}",
                        colors.dim(&tr!(
                            "También se eliminaría /etc/udev/rules.d/{filename}",
                            "filename" => device.filename.clone()
                        ))
                    );
                }
                println!(
                    "{}",
                    colors.dim(&tr!("Modo --dry-run: no se escribió nada."))
                );
                return Ok(0);
            }
            if device.active && !device.filename.is_empty() {
                let result = remove_rule_files(host, std::slice::from_ref(&device.filename))?;
                store.mark_inactive_by_filenames(std::slice::from_ref(&device.filename));
                for filename in &result.filenames {
                    println!(
                        "{}",
                        colors.green(&tr!(
                            "✓ Eliminada: {path}/{filename}",
                            "path" => result.target_dir.clone(),
                            "filename" => filename.clone()
                        ))
                    );
                }
                if result.reloaded {
                    println!("{}", colors.dim(&tr!("  Reglas recargadas con udevadm.")));
                }
            }
            store
                .set_hidden(&device.id, true)
                .ok_or_else(|| tr!("No se pudo guardar el estado: {error}", "error" => "no se encontró el dispositivo"))?;
            println!(
                "{}",
                colors.green(&tr!(
                    "Dispositivo oculto: {name}",
                    "name" => device.name.clone()
                ))
            );
            return Ok(0);
        }

        if unhide.is_some() {
            if !device.hidden {
                println!("{}", colors.dim(&tr!("El dispositivo ya está visible.")));
                return Ok(0);
            }
            if dry_run {
                println!(
                    "{}",
                    colors.bold(&tr!(
                        "Se mostraría el dispositivo {name}.",
                        "name" => device.name.clone()
                    ))
                );
                println!(
                    "{}",
                    colors.dim(&tr!("Modo --dry-run: no se escribió nada."))
                );
                return Ok(0);
            }
            store
                .set_hidden(&device.id, false)
                .ok_or_else(|| tr!("No se pudo guardar el estado: {error}", "error" => "no se encontró el dispositivo"))?;
            println!(
                "{}",
                colors.green(&tr!(
                    "Dispositivo desocultado: {name}",
                    "name" => device.name.clone()
                ))
            );
            return Ok(0);
        }

        let active = enable.is_some();
        if device.active == active {
            let state = if active {
                tr!("activa")
            } else {
                tr!("desactivada")
            };
            println!(
                "{}",
                colors.dim(&tr!(
                    "La regla de {name} ya está {state}.",
                    "name" => device.name.clone(),
                    "state" => state
                ))
            );
            return Ok(0);
        }
        if dry_run {
            if active {
                let spec = device.build_spec()?;
                print_rule_preview(&spec, colors);
            } else {
                println!(
                    "{}",
                    colors.bold(&tr!(
                        "Se eliminaría /etc/udev/rules.d/{filename}",
                        "filename" => device.filename.clone()
                    ))
                );
            }
            println!(
                "{}",
                colors.dim(&tr!("Modo --dry-run: no se escribió nada."))
            );
            return Ok(0);
        }
        if !assume_yes {
            if !std::io::stdin().is_terminal() {
                return Err(tr!("Para activar o desactivar sin interacción usá --yes."));
            }
            let question = if active {
                tr!(
                    "¿Activar la regla guardada de {name}?",
                    "name" => device.name.clone()
                )
            } else {
                tr!(
                    "¿Desactivar la regla guardada de {name}?",
                    "name" => device.name.clone()
                )
            };
            if !confirm(&question, false)? {
                println!("{}", colors.dim(&tr!("No se modificó nada.")));
                return Ok(0);
            }
        }
        if active {
            let spec = device.build_spec()?;
            let mut files = FileMap::new();
            files.insert(spec.filename.clone(), spec.content.clone());
            let result = install_rule_files(host, &files, &spec.trigger)?;
            store.update(device.update_from_spec(&spec));
            print_install_result(&result, colors);
        } else {
            let result = remove_rule_files(host, std::slice::from_ref(&device.filename))?;
            mark_known_inactive(&mut store, &device.filename, colors);
            for filename in &result.filenames {
                println!(
                    "{}",
                    colors.green(&tr!(
                        "✓ Eliminada: {path}/{filename}",
                        "path" => result.target_dir.clone(),
                        "filename" => filename.clone()
                    ))
                );
            }
            if result.reloaded {
                println!("{}", colors.dim(&tr!("  Reglas recargadas con udevadm.")));
            }
        }
        return Ok(0);
    }

    let devices = store.devices();
    if as_json {
        let payload: Vec<Value> = devices
            .iter()
            .map(|device| {
                let mut item = device.to_dict();
                item.insert("alias".into(), Value::String(store.alias_for(&device.id)));
                Value::Object(item)
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_default()
        );
        return Ok(0);
    }
    if devices.is_empty() {
        println!(
            "{}",
            colors.dim(&tr!(
                "No hay dispositivos guardados.  Instalá una regla para un mando y va a aparecer acá."
            ))
        );
        return Ok(0);
    }
    for (index, device) in devices.iter().enumerate() {
        let state = if device.active {
            tr!("Activa")
        } else {
            tr!("Desactivada")
        };
        let mut details = vec![device.bus_label(), device.identifier()];
        if device.hidden {
            details.push(tr!("Oculto"));
        }
        details.push(state);
        let alias = store.alias_for(&device.id);
        let display_name = if alias.is_empty() {
            device.name.clone()
        } else {
            alias.clone()
        };
        println!(
            "  {}) {}",
            colors.bold(&format!("{:>2}", index + 1)),
            colors.bold(&display_name)
        );
        if !alias.is_empty() {
            println!(
                "      {}",
                colors.dim(&format!("{}{}", tr!("nombre original: "), device.name))
            );
        }
        println!("      {}", colors.cyan(&details.join(" · ")));
        println!("      {}", colors.dim(&device.filename));
        println!("      {}", colors.dim(&device.id));
    }
    Ok(0)
}

fn cmd_alias(
    host: &Host,
    set_alias: Option<(&str, &str)>,
    clear_alias: Option<&str>,
    dry_run: bool,
    colors: &Colors,
) -> Result<i32, String> {
    let entries = collect_devices(host);
    let devices: Vec<Joystick> = entries.iter().map(|entry| entry.device.clone()).collect();
    let selector = set_alias
        .map(|(selector, _)| selector)
        .or(clear_alias)
        .unwrap_or("");
    let mut device = find_joystick(&devices, selector);
    if device.is_none() && !selector.trim().is_empty() {
        let lowered = selector.to_lowercase();
        let by_alias: Vec<Joystick> = entries
            .iter()
            .filter(|entry| entry.alias.to_lowercase().contains(&lowered))
            .map(|entry| entry.device.clone())
            .collect();
        if by_alias.len() == 1 {
            device = Some(by_alias[0].clone());
        }
    }
    let Some(device) = device else {
        if devices.is_empty() {
            return Err(tr!("No hay joysticks detectados ni guardados."));
        }
        return Err(tr!(
            "No se encontró un único joystick que coincida con {selector!r}. Usá --list para ver los disponibles.",
            "selector" => selector
        ));
    };

    let entry = entries
        .iter()
        .find(|entry| entry.device.key == device.key && entry.device.name == device.name)
        .cloned()
        .unwrap_or(CliDevice {
            device: device.clone(),
            connected: false,
            saved: None,
            alias: String::new(),
        });
    let identity = entry
        .saved
        .as_ref()
        .map(|saved| saved.id.clone())
        .unwrap_or_else(|| device_identity(&device));
    let mut store = KnownDevices::new(None);
    if let Some((_, alias)) = set_alias {
        let alias = alias.trim();
        if alias.is_empty() {
            return Err(tr!("El alias no puede estar vacío."));
        }
        if dry_run {
            println!(
                "{}",
                colors.bold(&tr!(
                    "Se guardaría el alias {alias} para {name}.",
                    "alias" => alias,
                    "name" => device.display_name()
                ))
            );
            println!(
                "{}",
                colors.dim(&tr!("Modo --dry-run: no se escribió nada."))
            );
            return Ok(0);
        }
        store
            .set_alias(&identity, alias)
            .map_err(|error| tr!("No se pudo guardar el alias: {error}", "error" => error))?;
        println!(
            "{}",
            colors.green(&tr!(
                "Alias guardado: {name} → {alias}",
                "name" => device.display_name(),
                "alias" => alias
            ))
        );
        return Ok(0);
    }

    if store.alias_for(&identity).is_empty() {
        println!("{}", colors.dim(&tr!("El dispositivo no tiene alias.")));
        return Ok(0);
    }
    if dry_run {
        println!(
            "{}",
            colors.bold(&tr!(
                "Se eliminaría el alias de {name}.",
                "name" => device.display_name()
            ))
        );
        println!(
            "{}",
            colors.dim(&tr!("Modo --dry-run: no se escribió nada."))
        );
        return Ok(0);
    }
    store
        .clear_alias(&identity)
        .map_err(|error| tr!("No se pudo guardar el alias: {error}", "error" => error))?;
    println!(
        "{}",
        colors.green(&tr!(
            "Alias eliminado: {name}",
            "name" => device.display_name()
        ))
    );
    Ok(0)
}

fn cmd_export(host: &Host, path: &str, colors: &Colors) -> Result<i32, String> {
    let mut store = KnownDevices::new(None);
    let (data, info) = create_backup(host, &mut store).map_err(|error| error.0)?;
    std::fs::write(path, data)
        .map_err(|error| crate::host::python_os_error(&error, Some(std::path::Path::new(path))))?;
    println!(
        "{}",
        colors.green(&tr!(
            "Copia de seguridad exportada: {filename}",
            "filename" => file_name(path)
        ))
    );
    println!(
        "{}",
        colors.dim(&tr!(
            "{devices} dispositivos, {aliases} alias y {rules} reglas",
            "devices" => info.devices,
            "aliases" => info.aliases,
            "rules" => info.rules.len()
        ))
    );
    Ok(0)
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn cmd_import(host: &Host, path: &str, assume_yes: bool, colors: &Colors) -> Result<i32, String> {
    let data = std::fs::read(path)
        .map_err(|error| crate::host::python_os_error(&error, Some(std::path::Path::new(path))))?;
    if !assume_yes {
        if !std::io::stdin().is_terminal() {
            return Err(tr!("Para importar sin interacción usá --yes."));
        }
        if !confirm(
            &tr!(
                "¿Importar dispositivos y alias desde {filename}?",
                "filename" => file_name(path)
            ),
            false,
        )? {
            println!("{}", colors.dim(&tr!("No se modificó nada.")));
            return Ok(0);
        }
    }
    let mut store = KnownDevices::new(None);
    let result = import_backup(host, &mut store, &data).map_err(|error| error.0)?;
    println!(
        "{}",
        colors.green(&tr!(
            "Datos importados: {devices} dispositivos y {aliases} alias. Ninguna regla fue activada.",
            "devices" => result.devices,
            "aliases" => result.aliases
        ))
    );
    Ok(0)
}

fn install_presets(
    host: &Host,
    selected: &[Preset],
    assume_yes: bool,
    dry_run: bool,
    colors: &Colors,
) -> Result<i32, String> {
    if selected.is_empty() {
        println!("{}", colors.yellow(&tr!("No se seleccionó ninguna regla.")));
        return Ok(0);
    }
    println!();
    println!("{}", colors.bold(&tr!("Se instalarán:")));
    for preset in selected {
        println!("  · {}  ({})", preset.title, preset.zip_name);
    }
    println!(
        "{}",
        colors.dim(&tr!("Preparando las reglas incluidas en la aplicación…"))
    );
    let files = match preset_files(selected, None) {
        Ok(files) => files,
        Err(error) => {
            eprintln!("{}", colors.red(&tr!("error: {error}", "error" => error)));
            return Ok(1);
        }
    };
    confirm_and_install(
        host,
        &files,
        &presets_trigger(selected),
        colors,
        assume_yes,
        dry_run,
        None,
    )
}

fn cmd_presets(
    host: &Host,
    selection: &str,
    assume_yes: bool,
    dry_run: bool,
    colors: &Colors,
) -> Result<i32, String> {
    let mut selection = selection.to_string();
    if selection == "menu" || selection == "interactive" {
        println!("{}", colors.bold(&tr!("Paquetes de reglas externas:")));
        println!("{}", tr!("  1) steam-devices (Valve)"));
        println!("{}", tr!("  2) game-devices-udev (fabiscafe)"));
        println!("{}", tr!("  3) udev-joystick-blacklist"));
        println!("{}", tr!("  4) Todos"));
        println!("{}", tr!("  5) Volver"));
        let choice = ask(&tr!("\nPaquete: "), "")?;
        selection = match choice.as_str() {
            "1" => "steam".to_string(),
            "2" => "game-devices-udev".to_string(),
            "3" => "udev-joystick-blacklist".to_string(),
            "4" => "all".to_string(),
            "5" => return Ok(0),
            _ => String::new(),
        };
        if selection.is_empty() {
            return Ok(0);
        }
    }
    let selected = select_presets(&selection)?;
    install_presets(host, &selected, assume_yes, dry_run, colors)
}

fn cmd_device(
    host: &Host,
    selector: &str,
    assume_yes: bool,
    dry_run: bool,
    colors: &Colors,
) -> Result<i32, String> {
    let entries = collect_devices(host);
    let devices: Vec<Joystick> = entries.iter().map(|entry| entry.device.clone()).collect();
    let Some(device) = find_joystick(&devices, selector) else {
        if devices.is_empty() {
            return Err(tr!("No hay joysticks detectados ni guardados."));
        }
        return Err(tr!(
            "No se encontró un único joystick que coincida con {selector!r}. Usá --list para ver los disponibles.",
            "selector" => selector
        ));
    };
    let spec = build_rule(&device, RuleAction::Allow)?;
    println!("{}", colors.bold(&device.display_name()));
    println!("{}", colors.dim(&device.hardware_label()));
    print_rule_preview(&spec, colors);
    if dry_run {
        println!(
            "{}",
            colors.dim(&tr!("Modo --dry-run: no se escribió nada."))
        );
        return Ok(0);
    }
    let mut files = FileMap::new();
    files.insert(spec.filename.clone(), spec.content.clone());
    let mut save = |_result: &InstallResult| save_known_device(&device, &spec, colors);
    confirm_and_install(
        host,
        &files,
        &spec.trigger,
        colors,
        assume_yes,
        false,
        Some(&mut save),
    )
}

fn interactive_device(host: &Host, args: &Args, colors: &Colors) -> Result<(), String> {
    loop {
        let entries = collect_devices(host);
        let devices: Vec<Joystick> = entries.iter().map(|entry| entry.device.clone()).collect();
        println!();
        println!("{}", colors.bold(&tr!("Joysticks detectados y guardados")));
        print_devices(&entries, colors);
        if entries.is_empty() {
            println!(
                "{}",
                colors.dim(&tr!(
                    "\nConectá un mando y actualizá para crear su primera regla."
                ))
            );
            return Ok(());
        }
        println!();
        println!(
            "{}",
            colors.dim(&tr!("  r) Actualizar   p) Instalar Steam   q) Volver"))
        );
        let selection = ask(&tr!("\nElegí un número: "), "")?.to_lowercase();
        if selection.is_empty() || selection == "q" || selection == "volver" {
            return Ok(());
        }
        if selection == "r" {
            continue;
        }
        if selection == "p" {
            interactive_presets(host, args, colors)?;
            continue;
        }
        let Some(device) = find_joystick(&devices, &selection) else {
            println!("{}", colors.red(&tr!("Selección no válida.")));
            continue;
        };

        println!();
        println!("{}", colors.bold(&device.display_name()));
        println!("{}", colors.dim(&device.hardware_label()));
        if !device.input_names.is_empty() {
            println!(
                "{}",
                colors.dim(&tr!(
                    "Nombres de entrada: {names}",
                    "names" => device.input_names.join(", ")
                ))
            );
        }
        println!();
        println!(
            "{}",
            colors.bold(&tr!("¿Qué querés hacer con este dispositivo?"))
        );
        println!(
            "  1) {}  ({})",
            colors.green(&tr!("Habilitar")),
            RuleAction::Allow.description()
        );
        println!("{}", tr!("  2) Volver"));
        let choice = ask(&tr!("\nAcción: "), "")?;
        if choice.is_empty() || choice == "2" || choice == "q" {
            return Ok(());
        }
        if choice != "1" {
            println!("{}", colors.red(&tr!("Acción no válida.")));
            continue;
        }
        let spec = match build_rule(&device, RuleAction::Allow) {
            Ok(spec) => spec,
            Err(error) => {
                println!(
                    "{}",
                    colors.red(&tr!(
                        "No se pudo generar la regla: {error}",
                        "error" => error
                    ))
                );
                return Ok(());
            }
        };
        print_rule_preview(&spec, colors);
        if confirm(
            &tr!("¿Instalar en /etc/udev/rules.d con permisos de administrador?"),
            false,
        )? {
            println!(
                "{}",
                colors.dim(&tr!(
                    "Se abrirá el diálogo de autenticación de polkit/GNOME..."
                ))
            );
            let mut files = FileMap::new();
            files.insert(spec.filename.clone(), spec.content.clone());
            match install_rule_files(host, &files, &spec.trigger) {
                Ok(result) => {
                    print_install_result(&result, colors);
                    save_known_device(&device, &spec, colors);
                }
                Err(error) => {
                    println!("{}", colors.red(&tr!("Error: {error}", "error" => error)));
                }
            }
        } else {
            println!("{}", colors.dim(&tr!("No se instaló nada.")));
        }
        return Ok(());
    }
}

fn interactive_presets(host: &Host, args: &Args, colors: &Colors) -> Result<(), String> {
    cmd_presets(host, "menu", args.yes, args.dry_run, colors)?;
    Ok(())
}

fn interactive_installed(host: &Host, colors: &Colors) -> Result<(), String> {
    let rules = list_installed_rules(host);
    println!();
    println!(
        "{}",
        colors.bold(&tr!("Reglas instaladas por esta aplicación"))
    );
    if rules.is_empty() {
        println!("{}", colors.dim(&tr!("No hay reglas administradas.")));
        return Ok(());
    }
    for (index, rule) in rules.iter().enumerate() {
        let kind = if rule.kind == "generated" {
            tr!("generada")
        } else {
            tr!("preconfigurada")
        };
        println!(
            "  {}) {}",
            colors.bold(&format!("{:>2}", index + 1)),
            rule.filename
        );
        println!("      {} · {}", rule.title, colors.dim(&kind));
        if !rule.source.is_empty() {
            println!("      {}", colors.dim(&rule.source));
        }
    }
    println!();
    if !confirm(&tr!("¿Eliminar alguna regla?"), false)? {
        return Ok(());
    }
    let raw = ask(&tr!("Números separados por coma: "), "")?;
    let indexes: std::collections::HashSet<usize> = raw
        .split(',')
        .filter_map(|part| {
            let part = part.trim();
            if part.chars().all(|c| c.is_ascii_digit()) && !part.is_empty() {
                part.parse().ok()
            } else {
                None
            }
        })
        .collect();
    let selected: Vec<_> = rules
        .iter()
        .enumerate()
        .filter(|(index, _)| indexes.contains(&(index + 1)))
        .map(|(_, rule)| rule.clone())
        .collect();
    if selected.is_empty() {
        println!("{}", colors.dim(&tr!("No se seleccionó ninguna regla.")));
        return Ok(());
    }
    let names: Vec<&str> = selected.iter().map(|rule| rule.filename.as_str()).collect();
    if !confirm(
        &tr!("¿Eliminar {names}?", "names" => names.join(", ")),
        false,
    )? {
        println!("{}", colors.dim(&tr!("No se eliminó nada.")));
        return Ok(());
    }
    let filenames: Vec<String> = selected.iter().map(|rule| rule.filename.clone()).collect();
    match remove_rule_files(host, &filenames) {
        Ok(result) => {
            let mut known_store = KnownDevices::new(None);
            for filename in &result.filenames {
                mark_known_inactive(&mut known_store, filename, colors);
                println!(
                    "{}",
                    colors.green(&tr!(
                        "✓ Eliminada: {path}/{filename}",
                        "path" => result.target_dir.clone(),
                        "filename" => filename.clone()
                    ))
                );
            }
        }
        Err(error) => {
            println!("{}", colors.red(&tr!("Error: {error}", "error" => error)));
        }
    }
    Ok(())
}

fn interactive(host: &Host, args: &Args) -> Result<i32, String> {
    let colors = colors();
    print_banner(&colors);
    loop {
        println!("{}", colors.bold(&tr!("Menú principal")));
        println!("{}", tr!("  1) Listar y configurar un joystick"));
        println!("{}", tr!("  2) Instalar reglas externas"));
        println!("{}", tr!("  3) Ver o eliminar reglas instaladas"));
        println!("{}", tr!("  4) Salir"));
        let choice = ask(&tr!("\nOpción: "), "")?.to_lowercase();
        match choice.as_str() {
            "4" | "q" | "salir" | "exit" => {
                println!("{}", colors.dim(&tr!("Hasta luego.")));
                return Ok(0);
            }
            "1" | "j" | "joystick" => interactive_device(host, args, &colors)?,
            "2" | "p" | "presets" => interactive_presets(host, args, &colors)?,
            "3" | "r" | "reglas" => interactive_installed(host, &colors)?,
            _ => println!("{}", colors.red(&tr!("Opción no válida."))),
        }
    }
}

/// Argumentos de la línea de comandos.
#[derive(Debug, Default, Clone)]
pub struct Args {
    pub gui: bool,
    pub list: bool,
    pub json: bool,
    pub device: Option<String>,
    pub presets: Option<String>,
    pub installed: bool,
    pub export: Option<String>,
    pub import_backup: Option<String>,
    pub known: bool,
    pub enable_known: Option<String>,
    pub disable_known: Option<String>,
    pub hide_known: Option<String>,
    pub unhide_known: Option<String>,
    pub alias: Option<(String, String)>,
    pub unalias: Option<String>,
    pub remove: Vec<String>,
    pub dry_run: bool,
    pub yes: bool,
    pub help: bool,
    pub version: bool,
}

fn prog() -> &'static str {
    "udev-rule-generator"
}

struct ArgSpec {
    invocation: String,
    help: String,
}

fn arg_specs() -> Vec<ArgSpec> {
    let spec = |invocation: String, help: &str| ArgSpec {
        invocation,
        help: crate::i18n::tr(help, &[]),
    };
    let argparse_text = |es: &str, en: &str| -> String {
        if is_english() {
            en.to_string()
        } else {
            es.to_string()
        }
    };
    vec![
        spec(
            "-h, --help".to_string(),
            &argparse_text(
                "muestra esta ayuda y sale",
                "show this help message and exit",
            ),
        ),
        spec(
            "--version".to_string(),
            &argparse_text(
                "muestra la versión y sale",
                "show program's version number and exit",
            ),
        ),
        spec(
            "--gui".to_string(),
            "abre la interfaz gráfica GTK4/libadwaita",
        ),
        spec(
            "--list".to_string(),
            "lista los joysticks detectados y guardados y sale",
        ),
        spec(
            "--json".to_string(),
            "salida JSON para --list, --installed o --known",
        ),
        spec(
            "--device ID".to_string(),
            "índice, VID:PID o parte del nombre del joystick; instala su regla de habilitación",
        ),
        spec(
            format!("--presets [{}]", crate::i18n::tr("SELECCIÓN", &[])),
            "instala steam-devices, game-devices-udev, udev-joystick-blacklist o all",
        ),
        spec(
            "--installed".to_string(),
            "lista las reglas instaladas por esta aplicación",
        ),
        spec(
            format!("--export {}", crate::i18n::tr("ARCHIVO.tar.gz", &[])),
            "exporta dispositivos, alias y reglas generadas",
        ),
        spec(
            format!("--import {}", crate::i18n::tr("ARCHIVO.tar.gz", &[])),
            "importa una copia de seguridad .tar.gz",
        ),
        spec("--known".to_string(), "lista los dispositivos guardados"),
        spec(
            "--enable-known ID".to_string(),
            "activa la regla guardada de un dispositivo",
        ),
        spec(
            "--disable-known ID".to_string(),
            "desactiva la regla guardada de un dispositivo",
        ),
        spec(
            "--hide-known ID".to_string(),
            "oculta un dispositivo guardado",
        ),
        spec(
            "--unhide-known ID".to_string(),
            "vuelve a mostrar un dispositivo oculto",
        ),
        spec(
            "--alias ID ALIAS".to_string(),
            "asigna un alias a un dispositivo conectado o guardado",
        ),
        spec(
            "--unalias ID".to_string(),
            "elimina el alias de un dispositivo",
        ),
        spec(
            format!("--remove {}", crate::i18n::tr("ARCHIVO.rules", &[])),
            "elimina una regla administrada (se puede repetir)",
        ),
        spec(
            "--dry-run".to_string(),
            "muestra las reglas sin instalarlas",
        ),
        spec(
            "--yes, -y".to_string(),
            "no pide confirmación antes de llamar a pkexec",
        ),
    ]
}

fn terminal_width() -> usize {
    std::env::var("COLUMNS")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(80)
        .saturating_sub(2)
}

fn usage_prefix() -> String {
    format!(
        "{} {} ",
        if is_english() { "usage:" } else { "uso:" },
        prog()
    )
}

/// Línea de uso con el mismo corte que aplica argparse.
pub fn usage_text() -> String {
    let width = terminal_width();
    let prefix = usage_prefix();
    let specs = arg_specs();
    let mut items: Vec<String> = vec!["[-h]".to_string()];
    for spec in specs.iter().skip(1) {
        let first = spec
            .invocation
            .split(", ")
            .next()
            .unwrap_or(spec.invocation.as_str());
        items.push(format!("[{first}]"));
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = prefix.clone();
    let mut first = true;
    for item in items {
        let candidate_len = current.len() + item.len() + if first { 0 } else { 1 };
        if !first && candidate_len > width {
            lines.push(current.trim_end().to_string());
            current = format!("{}{item}", " ".repeat(prefix.len()));
        } else {
            if !first {
                current.push(' ');
            }
            current.push_str(&item);
        }
        first = false;
    }
    lines.push(current.trim_end().to_string());
    lines.join("\n")
}

/// Texto de `--help`, con el mismo formato que imprime argparse.
pub fn help_text() -> String {
    let width = terminal_width();
    let specs = arg_specs();
    let mut out = String::new();
    out.push_str(&usage_text());
    out.push_str("\n\n");
    out.push_str(&crate::i18n::tr(
        "Crea reglas udev para habilitar joysticks.  Sin argumentos abre el menú interactivo; con --gui abre la interfaz gráfica.",
        &[],
    ));
    out.push_str("\n\n");
    out.push_str(if is_english() {
        "options:\n"
    } else {
        "opciones:\n"
    });

    // argparse usa `_max_help_position` = 24 y deja el texto en esa columna.
    let help_position = 24usize;
    let action_width = 20usize;
    let help_width = std::cmp::max(width.saturating_sub(help_position), 11);
    let wrap_options = textwrap::Options::new(help_width)
        .initial_indent("")
        .subsequent_indent("")
        .word_separator(textwrap::WordSeparator::UnicodeBreakProperties);
    for spec in &specs {
        let invocation_len = spec.invocation.chars().count();
        let wrapped = textwrap::wrap(&spec.help, &wrap_options);
        if invocation_len > action_width {
            out.push_str(&format!("  {}\n", spec.invocation));
            let indent = " ".repeat(help_position);
            for line in &wrapped {
                out.push_str(&format!("{indent}{line}\n"));
            }
        } else {
            let padding = action_width - invocation_len + 2;
            for (index, line) in wrapped.iter().enumerate() {
                if index == 0 {
                    out.push_str(&format!(
                        "  {}{}{line}\n",
                        spec.invocation,
                        " ".repeat(padding)
                    ));
                } else {
                    out.push_str(&format!("{}{line}\n", " ".repeat(help_position)));
                }
            }
            if wrapped.is_empty() {
                out.push_str(&format!("  {}\n", spec.invocation));
            }
        }
    }
    out.push('\n');
    out.push_str(&crate::i18n::tr(
        "Ejemplos:\n  udev-rule-generator --gui\n  udev-rule-generator --list\n  udev-rule-generator --device 1 --dry-run\n  udev-rule-generator --device 045e:02fd --yes\n  udev-rule-generator --presets steam\n  udev-rule-generator --installed\n  udev-rule-generator --known\n  udev-rule-generator --disable-known 045e:02fd --yes\n\nProyecto: {project}\nProblemas: {issues}",
        &[
            ("project", crate::i18n::Arg::from(PROJECT_URL)),
            ("issues", crate::i18n::Arg::from(ISSUE_URL)),
        ],
    ));
    out.push('\n');
    out
}

fn parser_error(message: &str) -> i32 {
    eprintln!("{}", usage_text());
    eprintln!("{}: error: {message}", prog());
    2
}

/// Analiza los argumentos (equivalente a `build_parser().parse_args`).
pub fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut args = Args::default();
    let mut index = 0;
    while index < argv.len() {
        let item = argv[index].clone();
        index += 1;
        let mut next = |name: &str| -> Result<String, String> {
            if index < argv.len() && !argv[index].starts_with('-') {
                let value = argv[index].clone();
                index += 1;
                Ok(value)
            } else {
                Err(tr!(
                    "argumento {name}: se esperaba un argumento",
                    "name" => name
                ))
            }
        };
        match item.as_str() {
            "-h" | "--help" => args.help = true,
            "--version" => args.version = true,
            "--gui" => args.gui = true,
            "--list" => args.list = true,
            "--json" => args.json = true,
            "--installed" => args.installed = true,
            "--known" => args.known = true,
            "--dry-run" => args.dry_run = true,
            "--yes" | "-y" => args.yes = true,
            "--device" => args.device = Some(next("--device")?),
            "--export" => args.export = Some(next("--export")?),
            "--import" => args.import_backup = Some(next("--import")?),
            "--enable-known" => args.enable_known = Some(next("--enable-known")?),
            "--disable-known" => args.disable_known = Some(next("--disable-known")?),
            "--hide-known" => args.hide_known = Some(next("--hide-known")?),
            "--unhide-known" => args.unhide_known = Some(next("--unhide-known")?),
            "--unalias" => args.unalias = Some(next("--unalias")?),
            "--remove" => args.remove.push(next("--remove")?),
            "--presets" => {
                let value = if index < argv.len() && !argv[index].starts_with('-') {
                    let value = argv[index].clone();
                    index += 1;
                    value
                } else {
                    "steam".to_string()
                };
                args.presets = Some(value);
            }
            "--alias" => {
                let first = next("--alias")?;
                let second = next("--alias")?;
                args.alias = Some((first, second));
            }
            other if other.starts_with('-') => {
                return Err(format!("argumentos no reconocidos: {other}"));
            }
            other => {
                return Err(format!("argumentos no reconocidos: {other}"));
            }
        }
    }
    Ok(args)
}

/// Comprobaciones que argparse rechaza con uso + código 2.
fn validate_args(args: &Args) -> Option<String> {
    if args.gui {
        let conflicting = args.list
            || args.device.is_some()
            || args.presets.is_some()
            || args.installed
            || args.known
            || args.enable_known.is_some()
            || args.disable_known.is_some()
            || args.hide_known.is_some()
            || args.unhide_known.is_some()
            || args.alias.is_some()
            || args.unalias.is_some()
            || args.export.is_some()
            || args.import_backup.is_some()
            || !args.remove.is_empty()
            || args.json
            || args.dry_run
            || args.yes;
        if conflicting {
            return Some(tr!("--gui no se puede combinar con otras opciones."));
        }
    }
    if args.export.is_some() && args.import_backup.is_some() {
        return Some(tr!("--export y --import no se pueden combinar."));
    }
    if (args.export.is_some() || args.import_backup.is_some())
        && (args.list
            || args.known
            || args.device.is_some()
            || args.installed
            || !args.remove.is_empty()
            || args.presets.is_some()
            || args.alias.is_some()
            || args.unalias.is_some())
    {
        return Some(tr!(
            "--export y --import no se combinan con otras acciones."
        ));
    }
    if args.alias.is_some() && args.unalias.is_some() {
        return Some(tr!("--alias y --unalias no se pueden combinar."));
    }
    let known_actions = [
        args.enable_known.is_some(),
        args.disable_known.is_some(),
        args.hide_known.is_some(),
        args.unhide_known.is_some(),
    ];
    if known_actions.iter().filter(|value| **value).count() > 1 {
        return Some(tr!(
            "--enable-known, --disable-known, --hide-known y --unhide-known no se pueden combinar."
        ));
    }
    if (args.alias.is_some() || args.unalias.is_some())
        && (args.known || known_actions.iter().any(|value| *value))
    {
        return Some(tr!("--alias y --unalias no se combinan con --known."));
    }
    None
}

/// Punto de entrada de la CLI.
pub fn main(argv: Option<Vec<String>>) -> i32 {
    let argv: Vec<String> = argv.unwrap_or_else(|| std::env::args().skip(1).collect());
    let args = match parse_args(&argv) {
        Ok(args) => args,
        Err(message) => return parser_error(&message),
    };
    if args.help {
        print!("{}", help_text());
        return 0;
    }
    if args.version {
        println!("{} {}", prog(), crate::__VERSION);
        return 0;
    }
    if let Some(message) = validate_args(&args) {
        return parser_error(&message);
    }
    let colors = colors();
    let host = Host::system();

    let result = run(&args, &host, &colors);
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{}", tr!("error: {error}", "error" => error));
            1
        }
    }
}

fn launch_gui() -> Result<i32, String> {
    if let Some(launcher) = crate::gui_launcher() {
        return launcher();
    }
    let executable = std::env::current_exe().map_err(
        |error| tr!("error: no se pudo cargar la GUI: {error}", "error" => error.to_string()),
    )?;
    let directory = executable
        .parent()
        .map(|parent| parent.to_path_buf())
        .unwrap_or_default();
    let candidate = directory.join("udev-rule-generator-gui");
    let program = if candidate.is_file() {
        candidate
    } else {
        std::path::PathBuf::from("udev-rule-generator-gui")
    };
    let status = std::process::Command::new(&program)
        .status()
        .map_err(|error| {
            tr!(
                "error: no se pudo cargar la GUI: {error}",
                "error" => error.to_string()
            )
        })?;
    Ok(status.code().unwrap_or(1))
}

fn run(args: &Args, host: &Host, colors: &Colors) -> Result<i32, String> {
    if args.gui {
        let conflicting = args.list
            || args.device.is_some()
            || args.presets.is_some()
            || args.installed
            || args.known
            || args.enable_known.is_some()
            || args.disable_known.is_some()
            || args.hide_known.is_some()
            || args.unhide_known.is_some()
            || args.alias.is_some()
            || args.unalias.is_some()
            || args.export.is_some()
            || args.import_backup.is_some()
            || !args.remove.is_empty()
            || args.json
            || args.dry_run
            || args.yes;
        if conflicting {
            return Err(tr!("--gui no se puede combinar con otras opciones."));
        }
        return launch_gui();
    }

    if args.export.is_some() && args.import_backup.is_some() {
        return Err(tr!("--export y --import no se pueden combinar."));
    }
    if (args.export.is_some() || args.import_backup.is_some())
        && (args.list
            || args.known
            || args.device.is_some()
            || args.installed
            || !args.remove.is_empty()
            || args.presets.is_some()
            || args.alias.is_some()
            || args.unalias.is_some())
    {
        return Err(tr!(
            "--export y --import no se combinan con otras acciones."
        ));
    }
    if args.list {
        return cmd_list(host, args.json, colors);
    }
    if let Some(export) = &args.export {
        return cmd_export(host, export, colors);
    }
    if let Some(import) = &args.import_backup {
        return cmd_import(host, import, args.yes, colors);
    }
    if args.alias.is_some() && args.unalias.is_some() {
        return Err(tr!("--alias y --unalias no se pueden combinar."));
    }
    let known_actions = [
        args.enable_known.is_some(),
        args.disable_known.is_some(),
        args.hide_known.is_some(),
        args.unhide_known.is_some(),
    ];
    if known_actions.iter().filter(|value| **value).count() > 1 {
        return Err(tr!(
            "--enable-known, --disable-known, --hide-known y --unhide-known no se pueden combinar."
        ));
    }
    if args.alias.is_some() || args.unalias.is_some() {
        if args.known || known_actions.iter().any(|value| *value) {
            return Err(tr!("--alias y --unalias no se combinan con --known."));
        }
        let set_alias = args
            .alias
            .as_ref()
            .map(|(selector, alias)| (selector.as_str(), alias.as_str()));
        return cmd_alias(
            host,
            set_alias,
            args.unalias.as_deref(),
            args.dry_run,
            colors,
        );
    }
    if args.known || known_actions.iter().any(|value| *value) {
        return cmd_known(
            host,
            args.json,
            args.enable_known.as_deref(),
            args.disable_known.as_deref(),
            args.hide_known.as_deref(),
            args.unhide_known.as_deref(),
            args.yes,
            args.dry_run,
            colors,
        );
    }
    if args.installed || !args.remove.is_empty() {
        return cmd_installed(host, args.json, &args.remove, args.yes, colors);
    }
    if let Some(presets) = &args.presets {
        return cmd_presets(host, presets, args.yes, args.dry_run, colors);
    }
    if let Some(device) = &args.device {
        return cmd_device(host, device, args.yes, args.dry_run, colors);
    }
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        print!("{}", help_text());
        return Ok(2);
    }
    interactive(host, args)
}

/// JSON de un mapa ordenado (ayuda para la GUI).
pub fn json_map(map: &Map<String, Value>) -> Value {
    Value::Object(map.clone())
}

/// Ayuda para construir un `PathBuf` desde un argumento.
pub fn path_from_arg(value: &str) -> PathBuf {
    PathBuf::from(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flags() {
        let args = parse_args(&[
            "--list".into(),
            "--json".into(),
            "--device".into(),
            "1".into(),
        ])
        .expect("args");
        assert!(args.list);
        assert!(args.json);
        assert_eq!(args.device.as_deref(), Some("1"));
    }

    #[test]
    fn parses_presets_default() {
        let args = parse_args(&["--presets".into(), "--yes".into()]).expect("args");
        assert_eq!(args.presets.as_deref(), Some("steam"));
        assert!(args.yes);
    }

    #[test]
    fn parses_alias_pair() {
        let args = parse_args(&["--alias".into(), "045e:0b12".into(), "Joystick rojo".into()])
            .expect("args");
        assert_eq!(
            args.alias,
            Some(("045e:0b12".to_string(), "Joystick rojo".to_string()))
        );
    }

    #[test]
    fn unknown_option_is_rejected() {
        assert!(parse_args(&["--nope".into()]).is_err());
        assert!(parse_args(&["--device".into()]).is_err());
    }

    #[test]
    fn help_mentions_options() {
        let text = help_text();
        assert!(text.starts_with("uso: udev-rule-generator"));
        assert!(text.contains("--enable-known"));
        assert!(text.contains("Proyecto: https://github.com/nicobm/udev-rule-generator"));
    }
}
