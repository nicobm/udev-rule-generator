//! Dispositivos conocidos y copia de la última regla generada.
//!
//! Port de `core/known.py`.  La app guarda un JSON pequeño en la
//! configuración del usuario; alcanza para conservar la metadata del
//! dispositivo y el contenido de la última regla.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::devices::Joystick;
use crate::hash::sha256_hex;
use crate::installed::InstalledRule;
use crate::json::{self, Map, Value};
use crate::ordered::OrderedMap;
use crate::power::usb_sysname_from_devpaths;
use crate::pycompat::{now_iso, py_str, py_truthy};
use crate::rules::{build_rule, RuleAction, RuleSpec};
use crate::tr;
use crate::userconfig::{bus_label, default_config_dir, device_identity};

pub fn default_path() -> PathBuf {
    default_config_dir().join("devices.json")
}

fn sha256(content: &str) -> String {
    sha256_hex(content.as_bytes())
}

/// Detecta reglas antiguas de ignorar que ya no se admiten.
fn is_legacy_ignore(content: &str) -> bool {
    [
        "ATTR{authorized}=\"0\"",
        "TAG-=\"uaccess\"",
        "MODE=\"0000\"",
    ]
    .iter()
    .any(|marker| content.contains(marker))
}

fn strip_transient_comments(content: &str) -> String {
    let lines: Vec<&str> = content
        .lines()
        .filter(|line| !line.starts_with("# Nodos: ") && !line.starts_with("# Nodes: "))
        .collect();
    format!("{}\n", lines.join("\n").trim_end())
}

fn is_hex4_bytes(bytes: &[u8]) -> bool {
    bytes.len() == 4 && bytes.iter().all(|byte| byte.is_ascii_hexdigit())
}

fn next_attr_index(content: &str, start: usize, attrs: &str, attr: &str) -> Option<usize> {
    let attrs_index = content[start..].find(attrs).map(|index| start + index);
    let attr_index = content[start..].find(attr).map(|index| start + index);
    match (attrs_index, attr_index) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(index), None) | (None, Some(index)) => Some(index),
        (None, None) => None,
    }
}

fn find_attr_hex(content: &str, name: &str) -> String {
    let attrs = format!("ATTRS{{{name}}}==\"");
    let attr = format!("ATTR{{{name}}}==\"");
    let mut search = 0usize;
    while let Some(index) = next_attr_index(content, search, &attrs, &attr) {
        let prefix_len = if content[index..].starts_with(&attrs) {
            attrs.len()
        } else {
            attr.len()
        };
        let start = index + prefix_len;
        let value = content.get(start..start + 4).unwrap_or("");
        if is_hex4_bytes(value.as_bytes()) && content.as_bytes().get(start + 4) == Some(&b'"') {
            return value.to_string();
        }
        search = index + 1;
        if search >= content.len() {
            break;
        }
    }
    String::new()
}

fn find_attr_name(content: &str) -> String {
    let attrs = "ATTRS{name}==\"";
    let attr = "ATTR{name}==\"";
    let mut search = 0usize;
    while let Some(index) = next_attr_index(content, search, attrs, attr) {
        let prefix_len = if content[index..].starts_with(attrs) {
            attrs.len()
        } else {
            attr.len()
        };
        let rest = &content[index + prefix_len..];
        if let Some(end) = rest.find('"') {
            return rest[..end].trim().to_string();
        }
        search = index + 1;
        if search >= content.len() {
            break;
        }
    }
    String::new()
}

fn find_header_value(content: &str, prefixes: &[&str]) -> String {
    for line in content.lines() {
        for prefix in prefixes {
            if let Some(value) = line.strip_prefix(prefix) {
                return value.trim().to_string();
            }
        }
    }
    String::new()
}

fn find_kernel_ids(content: &str) -> Option<(String, String)> {
    let marker = "KERNELS==\"*";
    let mut offset = 0usize;
    while offset < content.len() {
        let Some(relative) = content[offset..].find(marker) else {
            break;
        };
        let start = offset + relative + marker.len();
        if let Some(candidate) = content.get(start..start + 9) {
            let bytes = candidate.as_bytes();
            if is_hex4_bytes(&bytes[0..4])
                && bytes[4] == b':'
                && is_hex4_bytes(&bytes[5..9])
                && content.get(start + 9..start + 11) == Some("*\"")
            {
                return Some((candidate[0..4].to_string(), candidate[5..9].to_string()));
            }
        }
        offset += relative + marker.len();
        if offset >= content.len() {
            break;
        }
    }
    None
}

fn find_header_bus_ids(content: &str) -> Option<(String, String)> {
    for line in content.lines() {
        let Some(rest) = line.strip_prefix("# Bus: ") else {
            continue;
        };
        let mut search_end = rest.len();
        while let Some(position) = rest[..search_end].rfind("ID: ") {
            let start = position + "ID: ".len();
            if let Some(candidate) = rest.get(start..start + 9) {
                let bytes = candidate.as_bytes();
                if is_hex4_bytes(&bytes[0..4]) && bytes[4] == b':' && is_hex4_bytes(&bytes[5..9]) {
                    return Some((candidate[0..4].to_string(), candidate[5..9].to_string()));
                }
            }
            if position == 0 {
                break;
            }
            search_end = position;
        }
    }
    None
}

/// Busca el registro existente que corresponde al mismo hardware.
fn hardware_match(
    records: &OrderedMap<String, KnownDevice>,
    candidate: &KnownDevice,
) -> Option<String> {
    let vendor = candidate.vendor_id.trim().to_lowercase();
    let product = candidate.product_id.trim().to_lowercase();
    if vendor.is_empty() || product.is_empty() {
        return None;
    }
    let serial = candidate.serial.trim().to_lowercase();
    let name = candidate.name.trim().to_lowercase();
    let same_hardware: Vec<(&String, &KnownDevice)> = records
        .iter()
        .filter(|(_, record)| {
            record.vendor_id.trim().to_lowercase() == vendor
                && record.product_id.trim().to_lowercase() == product
        })
        .collect();
    if same_hardware.is_empty() {
        return None;
    }
    if !serial.is_empty() {
        for (key, record) in &same_hardware {
            if record.serial.trim().to_lowercase() == serial {
                return Some((*key).clone());
            }
        }
        if !same_hardware
            .iter()
            .all(|(_, record)| record.serial.is_empty())
        {
            return None;
        }
    }
    let with_serial: Vec<(&String, &KnownDevice)> = same_hardware
        .iter()
        .copied()
        .filter(|(_, record)| !record.serial.trim().is_empty())
        .collect();
    if with_serial.len() == 1 {
        return Some(with_serial[0].0.clone());
    }
    for (key, record) in &same_hardware {
        if record.name.trim().to_lowercase() == name {
            return Some((*key).clone());
        }
    }
    if same_hardware.len() == 1 {
        return Some(same_hardware[0].0.clone());
    }
    None
}

/// Elige el registro con más metadata para conservar al fusionar.
fn prefer_richer(current: &KnownDevice, incoming: &KnownDevice) -> KnownDevice {
    let score = |record: &KnownDevice| {
        (
            !record.serial.is_empty(),
            !record.content.is_empty(),
            !record.usb_path.is_empty(),
            !record.input_names.is_empty(),
        )
    };
    if score(incoming) > score(current) {
        incoming.clone()
    } else {
        current.clone()
    }
}

/// Metadata y última regla de un dispositivo configurado.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnownDevice {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub model: String,
    pub vendor_id: String,
    pub product_id: String,
    pub bus: String,
    pub serial: String,
    pub input_names: Vec<String>,
    pub action: String,
    pub filename: String,
    pub content: String,
    pub sha256: String,
    pub active: bool,
    pub updated_at: String,
    pub hidden: bool,
    pub ignorable: bool,
    pub ignored: bool,
    pub hid_driver: String,
    pub usb_path: String,
}

impl KnownDevice {
    pub fn identifier(&self) -> String {
        if !self.vendor_id.is_empty() && !self.product_id.is_empty() {
            format!("{}:{}", self.vendor_id, self.product_id)
        } else {
            tr!("VID/PID desconocido")
        }
    }

    pub fn bus_label(&self) -> String {
        bus_label(&self.bus)
    }

    pub fn action_label(&self) -> String {
        RuleAction::Allow.label()
    }

    pub fn to_joystick(&self) -> Joystick {
        Joystick {
            key: self.id.clone(),
            name: self.name.clone(),
            vendor: self.vendor.clone(),
            model: self.model.clone(),
            vendor_id: self.vendor_id.clone(),
            product_id: self.product_id.clone(),
            serial: self.serial.clone(),
            bus: self.bus.clone(),
            devpaths: Vec::new(),
            event_devices: Vec::new(),
            js_devices: Vec::new(),
            input_names: self.input_names.clone(),
            properties: Default::default(),
        }
    }

    /// Regenera la regla con el formato actual de la app.
    pub fn build_spec(&self) -> Result<RuleSpec, String> {
        if !self.vendor_id.is_empty() && !self.product_id.is_empty() && !self.name.is_empty()
            && let Ok(spec) = build_rule(&self.to_joystick(), RuleAction::Allow)
        {
            return Ok(spec);
        }
        if is_legacy_ignore(&self.content) {
            return Err(tr!(
                "Esta regla guardada es de una versión anterior que ignoraba el dispositivo y ya no se puede reactivar."
            ));
        }
        let trigger = if self.content.contains("ATTR{authorized}=\"0\"") {
            "add"
        } else {
            "change"
        };
        Ok(RuleSpec {
            filename: self.filename.clone(),
            content: self.content.clone(),
            action: RuleAction::Allow,
            title: self.name.clone(),
            trigger: trigger.to_string(),
        })
    }

    pub fn update_from_spec(&self, spec: &RuleSpec) -> KnownDevice {
        let content = strip_transient_comments(&spec.content);
        KnownDevice {
            action: spec.action.value().to_string(),
            filename: spec.filename.clone(),
            sha256: sha256(&content),
            content,
            active: true,
            updated_at: now_iso(),
            ..self.clone()
        }
    }

    pub fn to_dict(&self) -> Map {
        let mut map = Map::new();
        for (key, value) in [
            ("id", &self.id),
            ("name", &self.name),
            ("vendor", &self.vendor),
            ("model", &self.model),
            ("vendor_id", &self.vendor_id),
            ("product_id", &self.product_id),
            ("bus", &self.bus),
            ("serial", &self.serial),
        ] {
            map.insert(key.into(), Value::String(value.clone()));
        }
        map.insert(
            "input_names".into(),
            Value::Array(
                self.input_names
                    .iter()
                    .cloned()
                    .map(Value::String)
                    .collect(),
            ),
        );
        for (key, value) in [
            ("action", &self.action),
            ("filename", &self.filename),
            ("content", &self.content),
            ("sha256", &self.sha256),
        ] {
            map.insert(key.into(), Value::String(value.clone()));
        }
        map.insert("active".into(), Value::Bool(self.active));
        map.insert("updated_at".into(), Value::String(self.updated_at.clone()));
        map.insert("hidden".into(), Value::Bool(self.hidden));
        map.insert("ignorable".into(), Value::Bool(self.ignorable));
        map.insert("ignored".into(), Value::Bool(self.ignored));
        map.insert("hid_driver".into(), Value::String(self.hid_driver.clone()));
        map.insert("usb_path".into(), Value::String(self.usb_path.clone()));
        map
    }

    pub fn from_dict(data: &Map) -> KnownDevice {
        let text = |key: &str, default: &str| -> String {
            match data.get(key) {
                Some(value) => py_str(value),
                None => default.to_string(),
            }
        };
        let flag = |key: &str| -> bool { data.get(key).map(py_truthy).unwrap_or(false) };
        let raw_names = data.get("input_names");
        let input_names: Vec<String> = match raw_names {
            Some(Value::Array(items)) => items.iter().map(py_str).collect(),
            _ => Vec::new(),
        };
        KnownDevice {
            id: text("id", ""),
            name: text("name", &tr!("Dispositivo")),
            vendor: text("vendor", ""),
            model: text("model", ""),
            vendor_id: text("vendor_id", ""),
            product_id: text("product_id", ""),
            bus: text("bus", ""),
            serial: text("serial", ""),
            input_names,
            action: "allow".to_string(),
            filename: text("filename", ""),
            content: text("content", ""),
            sha256: text("sha256", ""),
            active: flag("active"),
            updated_at: text("updated_at", ""),
            hidden: flag("hidden"),
            ignorable: flag("ignorable"),
            ignored: flag("ignored"),
            hid_driver: text("hid_driver", ""),
            usb_path: text("usb_path", ""),
        }
    }

    pub fn from_joystick(device: &Joystick, spec: &RuleSpec) -> KnownDevice {
        let content = strip_transient_comments(&spec.content);
        KnownDevice {
            id: device_identity(device),
            name: device.display_name(),
            vendor: device.vendor.clone(),
            model: device.model.clone(),
            vendor_id: device.vendor_id.clone(),
            product_id: device.product_id.clone(),
            bus: device.bus.clone(),
            serial: device.serial.clone(),
            input_names: device.input_names.clone(),
            action: spec.action.value().to_string(),
            filename: spec.filename.clone(),
            sha256: sha256(&content),
            content,
            active: true,
            updated_at: now_iso(),
            ignorable: device.is_ignorable(),
            usb_path: usb_sysname_from_devpaths(&device.devpaths),
            ..KnownDevice::default()
        }
    }

    /// Registro mínimo para un mando conectado que todavía no tiene regla.
    pub fn from_connected(device: &Joystick) -> KnownDevice {
        KnownDevice {
            id: device_identity(device),
            name: device.display_name(),
            vendor: device.vendor.clone(),
            model: device.model.clone(),
            vendor_id: device.vendor_id.clone(),
            product_id: device.product_id.clone(),
            bus: device.bus.clone(),
            serial: device.serial.clone(),
            input_names: device.input_names.clone(),
            action: "allow".to_string(),
            active: false,
            updated_at: now_iso(),
            ignorable: device.is_ignorable(),
            usb_path: usb_sysname_from_devpaths(&device.devpaths),
            ..KnownDevice::default()
        }
    }

    /// Registro para un dispositivo deshabilitado por unbind del HID.
    pub fn from_ignored(device: &Joystick, driver: &str, ignored: bool) -> KnownDevice {
        KnownDevice {
            id: device_identity(device),
            name: device.display_name(),
            vendor: device.vendor.clone(),
            model: device.model.clone(),
            vendor_id: device.vendor_id.clone(),
            product_id: device.product_id.clone(),
            bus: device.bus.clone(),
            serial: device.serial.clone(),
            input_names: device.input_names.clone(),
            action: "allow".to_string(),
            filename: String::new(),
            content: String::new(),
            sha256: String::new(),
            active: false,
            updated_at: now_iso(),
            hidden: false,
            ignorable: true,
            ignored,
            hid_driver: driver.to_string(),
            usb_path: usb_sysname_from_devpaths(&device.devpaths),
        }
    }

    pub fn from_installed(rule: &InstalledRule) -> KnownDevice {
        let content = strip_transient_comments(&rule.content);
        let mut vendor_id = find_attr_hex(&content, "idVendor").to_lowercase();
        let mut product_id = find_attr_hex(&content, "idProduct").to_lowercase();
        let kernel_ids = find_kernel_ids(&content);
        if (vendor_id.is_empty() || product_id.is_empty())
            && let Some((vendor, product)) = &kernel_ids
        {
            if vendor_id.is_empty() {
                vendor_id = vendor.to_lowercase();
            }
            if product_id.is_empty() {
                product_id = product.to_lowercase();
            }
        }
        if (vendor_id.is_empty() || product_id.is_empty())
            && let Some((vendor, product)) = find_header_bus_ids(&content)
        {
            if vendor_id.is_empty() {
                vendor_id = vendor.to_lowercase();
            }
            if product_id.is_empty() {
                product_id = product.to_lowercase();
            }
        }
        let input_name = find_attr_name(&content);
        let header_name = find_header_value(&content, &["# Dispositivo: ", "# Device: "]);
        let name = if !input_name.is_empty() {
            input_name.clone()
        } else if !header_name.is_empty() {
            header_name
        } else {
            rule.title.clone()
        };
        let bus_text = find_header_value(&content, &["# Bus: "]).to_lowercase();
        let bus = if bus_text.contains("bluetooth") {
            "bluetooth"
        } else if bus_text.contains("usb") {
            "usb"
        } else if bus_text.contains("i2c") {
            "i2c"
        } else if bus_text.contains("pci") {
            "pci"
        } else if bus_text.contains("platform") {
            "platform"
        } else if content.contains("SUBSYSTEM==\"usb\"")
            || content.contains("ATTR{authorized}=\"0\"")
        {
            "usb"
        } else if kernel_ids.is_some() || content.contains("KERNELS==\"*") {
            "bluetooth"
        } else {
            ""
        };
        let serial = find_header_value(&content, &["# Serial: "]);
        let identity = if !vendor_id.is_empty() && !product_id.is_empty() {
            [
                vendor_id.as_str(),
                product_id.as_str(),
                name.as_str(),
                serial.as_str(),
            ]
            .join("|")
        } else {
            format!("installed:{}", rule.filename)
        };
        KnownDevice {
            id: identity,
            name,
            vendor: String::new(),
            model: String::new(),
            vendor_id,
            product_id,
            bus: bus.to_string(),
            serial,
            input_names: if input_name.is_empty() {
                Vec::new()
            } else {
                vec![input_name]
            },
            action: "allow".to_string(),
            filename: rule.filename.clone(),
            content: content.clone(),
            sha256: sha256(&content),
            active: true,
            updated_at: now_iso(),
            ..KnownDevice::default()
        }
    }
}

/// Registro persistente de dispositivos configurados.
#[derive(Debug, Clone)]
pub struct KnownDevices {
    pub path: PathBuf,
    devices: OrderedMap<String, KnownDevice>,
    aliases: OrderedMap<String, String>,
    icons: OrderedMap<String, String>,
    colors: OrderedMap<String, String>,
    order: Vec<String>,
}

impl KnownDevices {
    pub fn new(path: Option<PathBuf>) -> KnownDevices {
        let mut store = KnownDevices {
            path: path.unwrap_or_else(default_path),
            devices: OrderedMap::new(),
            aliases: OrderedMap::new(),
            icons: OrderedMap::new(),
            colors: OrderedMap::new(),
            order: Vec::new(),
        };
        store.load();
        store
    }

    fn clear(&mut self) {
        self.devices.clear();
        self.aliases.clear();
        self.icons.clear();
        self.colors.clear();
        self.order.clear();
    }

    pub fn load(&mut self) {
        let raw: Value = match std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| json::from_str(&text).ok())
        {
            Some(value) => value,
            None => {
                self.clear();
                return;
            }
        };
        let Some(object) = raw.as_object() else {
            self.clear();
            return;
        };
        let Some(Value::Object(devices)) = object.get("devices") else {
            self.clear();
            return;
        };
        self.aliases = string_map(object.get("aliases"));
        self.icons = string_map(object.get("icons"));
        self.colors = string_map(object.get("colors"));
        self.order = match object.get("order") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|item| match item {
                    Value::String(text) if !text.is_empty() => Some(text.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        let mut loaded: OrderedMap<String, KnownDevice> = OrderedMap::new();
        for (key, value) in devices {
            let Some(value) = value.as_object() else {
                continue;
            };
            if value.get("action").map(py_str).as_deref() == Some("ignore") {
                continue;
            }
            let record = KnownDevice::from_dict(value);
            if is_legacy_ignore(&record.content) {
                continue;
            }
            let identity = if record.id.is_empty() {
                key.clone()
            } else {
                record.id.clone()
            };
            loaded.insert(identity, record);
        }
        self.devices = loaded;
    }

    /// Devuelve los datos actuales en el mismo formato que `devices.json`.
    pub fn snapshot(&self) -> Value {
        let mut devices = Map::new();
        for (key, device) in &self.devices {
            devices.insert(key.clone(), Value::Object(device.to_dict()));
        }
        let mut map = Map::new();
        map.insert("version".into(), Value::from(1));
        map.insert("devices".into(), Value::Object(devices));
        map.insert(
            "aliases".into(),
            Value::Object(string_map_value(&self.aliases)),
        );
        map.insert("icons".into(), Value::Object(string_map_value(&self.icons)));
        map.insert(
            "colors".into(),
            Value::Object(string_map_value(&self.colors)),
        );
        map.insert(
            "order".into(),
            Value::Array(self.order.iter().cloned().map(Value::String).collect()),
        );
        Value::Object(map)
    }

    pub fn save(&mut self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let payload = self.snapshot();
        let text = format!(
            "{}\n",
            json::to_string_pretty(&payload)?
        );
        let mut temporary = self.path.clone();
        let suffix = format!(
            "{}.tmp",
            self.path
                .extension()
                .map(|extension| extension.to_string_lossy().into_owned())
                .unwrap_or_default()
        );
        temporary.set_extension(suffix);
        std::fs::write(&temporary, text).map_err(|error| error.to_string())?;
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o644));
        std::fs::rename(&temporary, &self.path).map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Fusiona un `devices.json` importado sin borrar datos locales.
    pub fn merge_snapshot(
        &mut self,
        raw: &Value,
        active: Option<bool>,
    ) -> Result<(usize, usize), String> {
        let Some(object) = raw.as_object() else {
            return Err(tr!("El archivo de dispositivos no es válido."));
        };
        let devices = object.get("devices");
        let aliases = object.get("aliases");
        let icons = object.get("icons");
        let colors = object.get("colors");
        let valid = |value: Option<&Value>| matches!(value, Some(Value::Object(_)));
        if !valid(devices) || !valid(aliases) || !valid(icons) || !valid(colors) {
            return Err(tr!("El archivo de dispositivos no es válido."));
        }

        let mut imported_devices = 0usize;
        let mut imported_aliases = 0usize;
        let mut id_map: OrderedMap<String, String> = OrderedMap::new();
        let devices = devices
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (key, value) in &devices {
            let Some(value) = value.as_object() else {
                continue;
            };
            if value.get("action").map(py_str).as_deref() == Some("ignore") {
                continue;
            }
            let mut record = KnownDevice::from_dict(value);
            if is_legacy_ignore(&record.content) {
                continue;
            }
            if let Some(active) = active {
                record.active = active;
            }
            let identity = if record.id.is_empty() {
                key.clone()
            } else {
                record.id.clone()
            };
            if identity.is_empty() {
                continue;
            }
            if let Some(matched) = hardware_match(&self.devices, &record) {
                let current = self.devices.get(&matched).cloned().unwrap_or_default();
                let winner = prefer_richer(&current, &record);
                let survivor = if winner.id.is_empty() {
                    if matched.is_empty() {
                        identity.clone()
                    } else {
                        matched.clone()
                    }
                } else {
                    winner.id.clone()
                };
                if survivor != matched {
                    self.devices.shift_remove(&matched);
                    for mapping in [&mut self.aliases, &mut self.icons, &mut self.colors] {
                        if let Some(value) = mapping.shift_remove(&matched)
                            && !value.is_empty()
                            && !mapping.contains_key(&survivor)
                        {
                            mapping.insert(survivor.clone(), value);
                        }
                    }
                    self.order = self
                        .order
                        .iter()
                        .map(|item| {
                            if *item == matched {
                                survivor.clone()
                            } else {
                                item.clone()
                            }
                        })
                        .collect();
                    let mut seen = HashSet::new();
                    self.order.retain(|item| seen.insert(item.clone()));
                }
                let mut updated = winner.clone();
                updated.id = survivor.clone();
                updated.active = match active {
                    Some(active) => active,
                    None => winner.active || current.active,
                };
                self.devices.insert(survivor.clone(), updated);
                id_map.insert(identity, survivor.clone());
                id_map.insert(matched, survivor);
                continue;
            }
            self.devices.insert(identity.clone(), record);
            imported_devices += 1;
            let _ = identity;
        }
        for (key, value) in object
            .get("aliases")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
        {
            let Value::String(text) = &value else {
                continue;
            };
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            let target = id_map.get(&key).cloned().unwrap_or_else(|| key.clone());
            self.aliases.insert(target, text.to_string());
            imported_aliases += 1;
        }
        for key in ["icons", "colors"] {
            let target_map = if key == "icons" {
                &mut self.icons
            } else {
                &mut self.colors
            };
            for (entry_key, value) in object
                .get(key)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default()
            {
                let Value::String(text) = &value else {
                    continue;
                };
                let text = text.trim();
                if text.is_empty() {
                    continue;
                }
                let target = id_map
                    .get(&entry_key)
                    .cloned()
                    .unwrap_or_else(|| entry_key.clone());
                target_map.insert(target, text.to_string());
            }
        }
        if let Some(Value::Array(items)) = object.get("order") {
            let imported_order: Vec<String> = items
                .iter()
                .filter_map(|item| match item {
                    Value::String(text) if !text.is_empty() => Some(text.clone()),
                    _ => None,
                })
                .map(|item| id_map.get(&item).cloned().unwrap_or(item))
                .collect();
            let mut seen = HashSet::new();
            let imported_order: Vec<String> = imported_order
                .into_iter()
                .filter(|item| seen.insert(item.clone()))
                .collect();
            if !imported_order.is_empty() {
                let imported_set: HashSet<String> = imported_order.iter().cloned().collect();
                let mut order = imported_order;
                order.extend(
                    self.order
                        .iter()
                        .filter(|item| !imported_set.contains(*item))
                        .cloned(),
                );
                self.order = order;
            }
        }
        if imported_devices > 0
            || imported_aliases > 0
            || object.get("icons").is_some()
            || object.get("colors").is_some()
            || !self.order.is_empty()
        {
            self.save()?;
        }
        Ok((imported_devices, imported_aliases))
    }

    /// Reasigna un registro guardado a la identidad del mando conectado.
    pub fn adopt_connected_identity(&mut self, device: &Joystick) -> bool {
        let identity = device_identity(device);
        let probe = KnownDevice {
            id: identity.clone(),
            name: if !device.primary_input_name().is_empty() {
                device.primary_input_name().to_string()
            } else {
                device.display_name()
            },
            vendor: device.vendor.clone(),
            model: device.model.clone(),
            vendor_id: device.vendor_id.clone(),
            product_id: device.product_id.clone(),
            bus: device.bus.clone(),
            serial: device.serial.clone(),
            input_names: device.input_names.clone(),
            action: "allow".to_string(),
            filename: String::new(),
            content: String::new(),
            sha256: String::new(),
            active: false,
            updated_at: now_iso(),
            ..KnownDevice::default()
        };
        let Some(matched) = hardware_match(&self.devices, &probe) else {
            return false;
        };
        if matched == identity {
            return false;
        }
        let mut record = self.devices.shift_remove(&matched).unwrap_or_default();
        record.id = identity.clone();
        record.updated_at = now_iso();
        self.devices.insert(identity.clone(), record);
        for mapping in [&mut self.aliases, &mut self.icons, &mut self.colors] {
            for old_key in [&matched, &identity] {
                if let Some(value) = mapping.shift_remove(old_key)
                    && !value.is_empty()
                    && !mapping.contains_key(&identity)
                {
                    mapping.insert(identity.clone(), value);
                }
            }
        }
        self.order = self
            .order
            .iter()
            .map(|item| {
                if *item == matched {
                    identity.clone()
                } else {
                    item.clone()
                }
            })
            .collect();
        let mut seen = HashSet::new();
        self.order.retain(|item| seen.insert(item.clone()));
        let _ = self.save();
        true
    }

    pub fn record_rule(&mut self, device: &Joystick, spec: &RuleSpec) -> KnownDevice {
        let record = KnownDevice::from_joystick(device, spec);
        let keys: Vec<String> = self.devices.keys().cloned().collect();
        for key in keys {
            if key == record.id {
                continue;
            }
            let existing = self.devices.get(&key).cloned().unwrap_or_default();
            let mut single = OrderedMap::new();
            single.insert(key.clone(), existing.clone());
            if existing.filename == record.filename
                || hardware_match(&single, &record).as_deref() == Some(key.as_str())
            {
                self.devices.shift_remove(&key);
            }
        }
        self.devices.insert(record.id.clone(), record.clone());
        let _ = self.save();
        record
    }

    pub fn update(&mut self, record: KnownDevice) -> KnownDevice {
        self.update_many(std::slice::from_ref(&record));
        record
    }

    pub fn alias_for(&self, device_id: &str) -> String {
        self.aliases.get(device_id).cloned().unwrap_or_default()
    }

    pub fn set_alias(&mut self, device_id: &str, alias: &str) -> Result<(), String> {
        let alias = alias.trim();
        if alias.is_empty() {
            self.aliases.shift_remove(device_id);
        } else {
            self.aliases
                .insert(device_id.to_string(), alias.to_string());
        }
        self.save()
    }

    pub fn clear_alias(&mut self, device_id: &str) -> Result<(), String> {
        if self.aliases.shift_remove(device_id).is_some() {
            self.save()?;
        }
        Ok(())
    }

    pub fn icon_for(&self, device_id: &str) -> String {
        self.icons.get(device_id).cloned().unwrap_or_default()
    }

    pub fn set_icon(&mut self, device_id: &str, icon: &str) -> Result<(), String> {
        let icon = icon.trim();
        if icon.is_empty() {
            self.icons.shift_remove(device_id);
        } else {
            self.icons.insert(device_id.to_string(), icon.to_string());
        }
        self.save()
    }

    pub fn color_for(&self, device_id: &str) -> String {
        self.colors.get(device_id).cloned().unwrap_or_default()
    }

    pub fn set_color(&mut self, device_id: &str, color: &str) -> Result<(), String> {
        let color = color.trim();
        if color.is_empty() {
            self.colors.shift_remove(device_id);
        } else {
            self.colors.insert(device_id.to_string(), color.to_string());
        }
        self.save()
    }

    pub fn order_index(&self, device_id: &str) -> Option<usize> {
        self.order.iter().position(|item| item == device_id)
    }

    pub fn has_order(&self) -> bool {
        !self.order.is_empty()
    }

    pub fn set_order(&mut self, device_ids: &[String]) -> Result<(), String> {
        let mut cleaned: Vec<String> = Vec::new();
        for device_id in device_ids {
            if !device_id.is_empty() && !cleaned.contains(device_id) {
                cleaned.push(device_id.clone());
            }
        }
        if self.order == cleaned {
            return Ok(());
        }
        self.order = cleaned;
        self.save()
    }

    /// Elimina todos los dispositivos, alias, iconos y estados guardados.
    pub fn clear_all(&mut self) -> Result<(), String> {
        self.clear();
        self.save()
    }

    pub fn set_usb_path(&mut self, device_id: &str, usb_path: &str) -> Option<KnownDevice> {
        if usb_path.is_empty() {
            return None;
        }
        let record = self.devices.get(device_id).cloned()?;
        if record.usb_path == usb_path {
            return Some(record);
        }
        let mut updated = record;
        updated.usb_path = usb_path.to_string();
        self.devices.insert(device_id.to_string(), updated.clone());
        let _ = self.save();
        Some(updated)
    }

    pub fn set_hidden(&mut self, device_id: &str, hidden: bool) -> Option<KnownDevice> {
        let record = self.devices.get(device_id).cloned()?;
        if record.hidden == hidden {
            return Some(record);
        }
        let mut updated = record;
        updated.hidden = hidden;
        updated.updated_at = now_iso();
        self.devices.insert(device_id.to_string(), updated.clone());
        let _ = self.save();
        Some(updated)
    }

    /// Marca o desmarca un dispositivo como ignorado (HID desvinculado).
    pub fn set_ignored(
        &mut self,
        device_id: &str,
        ignored: bool,
        device: Option<&Joystick>,
        driver: &str,
    ) -> Option<KnownDevice> {
        let mut record = match self.devices.get(device_id).cloned() {
            Some(record) => record,
            None => {
                let device = device?;
                KnownDevice::from_ignored(device, driver, ignored)
            }
        };
        record.ignored = ignored;
        record.ignorable = true;
        if !driver.is_empty() {
            record.hid_driver = driver.to_string();
        }
        record.updated_at = now_iso();
        self.devices.insert(device_id.to_string(), record.clone());
        let _ = self.save();
        Some(record)
    }

    pub fn update_many(&mut self, records: &[KnownDevice]) {
        if records.is_empty() {
            return;
        }
        for record in records {
            self.devices.insert(record.id.clone(), record.clone());
        }
        let _ = self.save();
    }

    pub fn mark_inactive_by_filename(&mut self, filename: &str) -> bool {
        self.mark_inactive_by_filenames(&[filename.to_string()])
    }

    pub fn mark_inactive_by_filenames(&mut self, filenames: &[String]) -> bool {
        if filenames.is_empty() {
            return false;
        }
        let wanted: HashSet<&str> = filenames.iter().map(String::as_str).collect();
        let mut changed = false;
        for record in self.devices.values_mut() {
            if wanted.contains(record.filename.as_str()) && record.active {
                record.active = false;
                record.updated_at = now_iso();
                changed = true;
            }
        }
        if changed {
            let _ = self.save();
        }
        changed
    }

    /// Sincroniza el registro con lo que hay realmente en /etc.
    pub fn reconcile(&mut self, installed: &[InstalledRule]) {
        let by_filename: OrderedMap<String, &InstalledRule> = installed
            .iter()
            .filter(|rule| rule.kind == "generated")
            .map(|rule| (rule.filename.clone(), rule))
            .collect();
        let mut changed = false;

        for record in self.devices.values_mut() {
            let active = by_filename.contains_key(&record.filename);
            if record.active != active {
                record.active = active;
                record.updated_at = now_iso();
                changed = true;
            }
        }

        let mut known_filenames: HashSet<String> = self
            .devices
            .values()
            .map(|record| record.filename.clone())
            .collect();
        for (filename, rule) in &by_filename {
            if known_filenames.contains(filename) {
                continue;
            }
            if is_legacy_ignore(&rule.content) {
                continue;
            }
            let record = KnownDevice::from_installed(rule);
            if let Some(matched) = hardware_match(&self.devices, &record) {
                let current = self.devices.get(&matched).cloned().unwrap_or_default();
                let mut updated = current.clone();
                updated.filename = record.filename.clone();
                if !record.content.is_empty() {
                    updated.content = record.content.clone();
                }
                if !record.sha256.is_empty() {
                    updated.sha256 = record.sha256.clone();
                }
                if !record.vendor_id.is_empty() {
                    updated.vendor_id = record.vendor_id.clone();
                }
                if !record.product_id.is_empty() {
                    updated.product_id = record.product_id.clone();
                }
                if !record.serial.is_empty() {
                    updated.serial = record.serial.clone();
                }
                updated.active = true;
                updated.updated_at = now_iso();
                self.devices.insert(matched.clone(), updated);
                known_filenames.insert(filename.clone());
                for (other_name, other_rule) in &by_filename {
                    if known_filenames.contains(other_name) {
                        continue;
                    }
                    let other = KnownDevice::from_installed(other_rule);
                    if hardware_match(&self.devices, &other).as_deref() == Some(matched.as_str()) {
                        known_filenames.insert(other_name.clone());
                    }
                }
                changed = true;
                continue;
            }
            let mut identity = record.id.clone();
            let mut record = record;
            if self.devices.contains_key(&identity) {
                identity = format!("{identity}|{filename}");
                record.id = identity.clone();
            }
            self.devices.insert(identity, record);
            known_filenames.insert(filename.clone());
            changed = true;
        }

        if changed {
            let _ = self.save();
        }
    }

    pub fn get(&self, device_id: &str) -> Option<KnownDevice> {
        self.devices.get(device_id).cloned()
    }

    pub fn devices(&self) -> Vec<KnownDevice> {
        let order: OrderedMap<&str, usize> = self
            .order
            .iter()
            .enumerate()
            .map(|(index, device_id)| (device_id.as_str(), index))
            .collect();
        let fallback = order.len();
        let mut devices: Vec<KnownDevice> = self.devices.values().cloned().collect();
        devices.sort_by_key(|device| {
            (
                order.get(device.id.as_str()).copied().unwrap_or(fallback),
                device.name.to_lowercase(),
                device.id.clone(),
            )
        });
        devices
    }

    pub fn remove(&mut self, device_id: &str) -> Option<KnownDevice> {
        let record = self.devices.shift_remove(device_id);
        if record.is_some() {
            let _ = self.save();
        }
        record
    }

    pub fn len(&self) -> usize {
        self.devices.len()
    }

    pub fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }
}

fn string_map(value: Option<&Value>) -> OrderedMap<String, String> {
    let mut map = OrderedMap::new();
    if let Some(Value::Object(object)) = value {
        for (key, value) in object {
            if let Value::String(text) = value {
                let text = text.trim();
                if !text.is_empty() {
                    map.insert(key.clone(), text.to_string());
                }
            }
        }
    }
    map
}

fn string_map_value(map: &OrderedMap<String, String>) -> Map {
    map.iter()
        .map(|(key, value)| (key.clone(), Value::String(value.clone())))
        .collect()
}

/// Nombre de archivo de un `Path` (ayuda para la CLI).
pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (crate::test_support::TempDir, KnownDevices) {
        let dir = crate::test_support::tempdir().expect("tempdir");
        let path = dir.path().join("devices.json");
        let store = KnownDevices::new(Some(path));
        (dir, store)
    }

    #[test]
    fn round_trips_device_json() {
        let mut device = KnownDevice {
            id: "045e|0b13|Pad|".into(),
            name: "Pad".into(),
            vendor_id: "045e".into(),
            product_id: "0b13".into(),
            bus: "usb".into(),
            action: "allow".into(),
            filename: "10-x.rules".into(),
            content: "# x\n".into(),
            sha256: "abc".into(),
            active: true,
            updated_at: "2026-01-01T00:00:00+00:00".into(),
            ..KnownDevice::default()
        };
        device.input_names = vec!["Pad".into()];
        let dict = device.to_dict();
        assert_eq!(KnownDevice::from_dict(&dict), device);
    }

    #[test]
    fn saves_and_loads_snapshot() {
        let (_dir, mut store) = temp_store();
        let record = KnownDevice {
            id: "id".into(),
            name: "Pad".into(),
            ..KnownDevice::default()
        };
        store.update(record);
        store.set_alias("id", "Mi mando").expect("alias");
        let mut reloaded = KnownDevices::new(Some(store.path.clone()));
        assert_eq!(reloaded.alias_for("id"), "Mi mando");
        assert_eq!(reloaded.len(), 1);
        assert!(reloaded.set_order(&["id".to_string()]).is_ok());
        reloaded.load();
        assert_eq!(reloaded.devices()[0].id, "id");
    }

    #[test]
    fn merges_snapshot_without_losing_local_data() {
        let (_dir, mut store) = temp_store();
        let raw = json::from_str(
            r#"{
            "version": 1,
            "devices": {
                "a": {"id": "a", "name": "Pad A", "vendor_id": "045e", "product_id": "0b13", "active": true},
                "b": {"id": "b", "name": "Pad B", "vendor_id": "054c", "product_id": "09cc", "active": true}
            },
            "aliases": {"a": "Alias A"},
            "icons": {"a": "gamepad"},
            "colors": {"a": "red"},
            "order": ["a", "b"]
        }"#,
        )
        .expect("json");
        let (devices, aliases) = store.merge_snapshot(&raw, Some(false)).expect("merge");
        assert_eq!(devices, 2);
        assert_eq!(aliases, 1);
        assert_eq!(store.alias_for("a"), "Alias A");
        assert!(!store.get("a").expect("a").active);
    }


    #[test]
    fn extracts_hardware_from_installed_rules() {
        let kernel_rule = InstalledRule {
            filename: "10-bt.rules".into(),
            kind: "generated".into(),
            title: "BT Pad".into(),
            source: String::new(),
            content: "# Generado por udev-rule-generator 1.19.0\nACTION!=\"remove\", SUBSYSTEMS==\"input\", KERNELS==\"*054C:09CC*\"\n"
                .into(),
        };
        let device = KnownDevice::from_installed(&kernel_rule);
        assert_eq!(device.vendor_id, "054c");
        assert_eq!(device.product_id, "09cc");
        assert_eq!(device.bus, "bluetooth");

        let header_rule = InstalledRule {
            filename: "10-header.rules".into(),
            kind: "generated".into(),
            title: "Pad".into(),
            source: String::new(),
            content: "# Generado por udev-rule-generator 1.19.0\n# Dispositivo: Mi Pad\n# Bus: USB · ID: 045E:0B13\nACTION!=\"remove\", TAG+=\"uaccess\"\n"
                .into(),
        };
        let device = KnownDevice::from_installed(&header_rule);
        assert_eq!(device.vendor_id, "045e");
        assert_eq!(device.product_id, "0b13");
        assert_eq!(device.name, "Mi Pad");
    }

    #[test]
    fn detects_legacy_ignore() {
        assert!(is_legacy_ignore("ATTR{authorized}=\"0\""));
        assert!(!is_legacy_ignore("TAG+=\"uaccess\""));
    }

    #[test]
    fn strips_transient_comments() {
        let content = "# Nodos: js0\n# x\n";
        assert_eq!(strip_transient_comments(content), "# x\n");
    }
}
