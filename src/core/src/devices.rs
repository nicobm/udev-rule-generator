//! Detección de joysticks y gamepads conectados.
//!
//! Port de `core/devices.py`.  La fuente principal es
//! `udevadm info --export-db`; los nombres reales se obtienen de
//! `/proc/bus/input/devices` y, si eso falla, de
//! `udevadm info --attribute-walk`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use crate::host::{Host, HostError};
use crate::json::{Map, Value};
use crate::ordered::OrderedMap;
use crate::power::{scan_usb_power, UsbPowerDevice};
use crate::tr;
use crate::{FileMap, StringMap};

/// Un joystick/gamepad detectado, agrupado por dispositivo físico.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Joystick {
    pub key: String,
    pub name: String,
    pub vendor: String,
    pub model: String,
    pub vendor_id: String,
    pub product_id: String,
    pub serial: String,
    pub bus: String,
    pub devpaths: Vec<String>,
    pub event_devices: Vec<String>,
    pub js_devices: Vec<String>,
    pub input_names: Vec<String>,
    pub properties: StringMap,
}

fn bus_label_for(bus: &str) -> String {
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

/// `str.title()` de Python para texto ASCII.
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

impl Joystick {
    pub fn display_name(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        if !self.model.is_empty() {
            return self.model.clone();
        }
        tr!("Dispositivo de entrada sin nombre")
    }

    pub fn identifier(&self) -> String {
        if !self.vendor_id.is_empty() && !self.product_id.is_empty() {
            format!("{}:{}", self.vendor_id, self.product_id)
        } else {
            tr!("VID/PID desconocido")
        }
    }

    pub fn bus_label(&self) -> String {
        bus_label_for(&self.bus)
    }

    pub fn is_usb(&self) -> bool {
        self.bus == "usb"
    }

    pub fn is_bluetooth(&self) -> bool {
        self.bus == "bluetooth"
    }

    /// ¿El kernel lo expone con `js` pero udev no lo ve como joystick?
    pub fn is_ignorable(&self) -> bool {
        if self.js_devices.is_empty() {
            return false;
        }
        if self.properties.is_empty() {
            return false;
        }
        let value = self
            .properties
            .get("ID_INPUT_JOYSTICK")
            .map(|value| value.trim().to_lowercase())
            .unwrap_or_default();
        !matches!(value.as_str(), "1" | "true" | "yes")
    }

    pub fn nodes(&self) -> Vec<String> {
        if !self.js_devices.is_empty() {
            self.js_devices.clone()
        } else {
            self.event_devices.clone()
        }
    }

    pub fn nodes_label(&self) -> String {
        let nodes = self.nodes();
        if nodes.is_empty() {
            tr!("sin nodos visibles")
        } else {
            nodes.join(", ")
        }
    }

    pub fn primary_input_name(&self) -> &str {
        self.input_names.first().map(String::as_str).unwrap_or("")
    }

    pub fn hardware_label(&self) -> String {
        let mut bits = vec![self.bus_label(), self.identifier()];
        if !self.vendor.is_empty() || !self.model.is_empty() {
            let parts: Vec<&str> = [self.vendor.as_str(), self.model.as_str()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect();
            bits.push(parts.join(" "));
        }
        bits.join(" · ")
    }

    pub fn to_dict(&self) -> Map {
        let mut map = Map::new();
        map.insert("name".into(), Value::from(self.display_name()));
        map.insert("vendor".into(), Value::from(self.vendor.clone()));
        map.insert("model".into(), Value::from(self.model.clone()));
        map.insert("vendor_id".into(), Value::from(self.vendor_id.clone()));
        map.insert("product_id".into(), Value::from(self.product_id.clone()));
        map.insert("identifier".into(), Value::from(self.identifier()));
        map.insert("serial".into(), Value::from(self.serial.clone()));
        map.insert("bus".into(), Value::from(self.bus.clone()));
        map.insert("bus_label".into(), Value::from(self.bus_label()));
        map.insert("devpaths".into(), Value::from(self.devpaths.clone()));
        map.insert("event_devices".into(), Value::from(self.event_devices.clone()));
        map.insert("js_devices".into(), Value::from(self.js_devices.clone()));
        map.insert("input_names".into(), Value::from(self.input_names.clone()));
        map.insert("is_usb".into(), Value::from(self.is_usb()));
        map.insert("is_bluetooth".into(), Value::from(self.is_bluetooth()));
        map
    }
}

/// Un bloque de `/proc/bus/input/devices`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcInput {
    pub name: String,
    pub phys: String,
    pub sysfs: String,
    pub uniq: String,
    pub handlers: Vec<String>,
    pub vendor_id: String,
    pub product_id: String,
}

/// Decodifica valores como `Microsoft\x20Xbox` que exporta udev.
pub fn decode_udev_encoding(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'\\'
            && bytes.get(index + 1) == Some(&b'x')
            && index + 3 < bytes.len()
            && let (Some(high), Some(low)) = (
                hex_value(bytes[index + 2]),
                hex_value(bytes[index + 3]),
            )
        {
            let code = u32::from(high) * 16 + u32::from(low);
            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            index += 4;
            continue;
        }
        let character = value[index..].chars().next().expect("índice en carácter");
        out.push(character);
        index += character.len_utf8();
    }
    out
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn split_blocks(text: &str) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut blocks = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in trimmed.lines() {
        if line.trim().is_empty() {
            if !current.is_empty() {
                blocks.push(current.join("\n"));
                current.clear();
            }
        } else {
            current.push(line);
        }
    }
    if !current.is_empty() {
        blocks.push(current.join("\n"));
    }
    blocks
}

fn is_lower_hex4(value: &str) -> bool {
    value.len() == 4
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn unquote_proc_value(value: &str) -> String {
    let mut value = value.trim();
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        value = &value[1..value.len() - 1];
    }
    value.replace("\\\"", "\"").replace("\\\\", "\\")
}

fn field<'a>(line: &'a str, prefix: &str) -> &'a str {
    line.strip_prefix(prefix).map(str::trim).unwrap_or("")
}

pub fn normalize_hex_id(value: Option<&str>) -> String {
    let value = value.unwrap_or("").trim().to_lowercase();
    if value.len() == 4 && value.chars().all(|c| c.is_ascii_hexdigit()) {
        value
    } else {
        String::new()
    }
}

fn bus_from_properties(properties: &StringMap) -> String {
    let bus = properties
        .get("ID_BUS")
        .map(|value| value.trim().to_lowercase())
        .unwrap_or_default();
    if !bus.is_empty() {
        return bus;
    }
    let path = properties
        .get("ID_PATH")
        .or_else(|| properties.get("DEVPATH"))
        .cloned()
        .unwrap_or_default()
        .to_lowercase();
    if path.contains("/bluetooth/") {
        return "bluetooth".to_string();
    }
    if path.contains("/usb") {
        return "usb".to_string();
    }
    if path.contains("/i2c") {
        return "i2c".to_string();
    }
    String::new()
}

fn humanize_udev_name(value: &str) -> String {
    decode_udev_encoding(value)
        .replace('_', " ")
        .trim()
        .to_string()
}

/// Convierte `udevadm info --export-db` en pares (devpath, propiedades).
pub fn parse_export_db(text: &str) -> Vec<(String, StringMap)> {
    let mut records = Vec::new();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return records;
    }
    for block in split_blocks(trimmed) {
        let block = block.as_str();
        let mut properties = StringMap::new();
        let mut devpath = String::new();
        for line in block.lines() {
            if let Some(rest) = line.strip_prefix("P: ") {
                devpath = rest.trim().to_string();
            } else if let Some(rest) = line.strip_prefix("E: ")
                && let Some((key, value)) = rest.split_once('=')
            {
                properties.insert(key.trim().to_string(), value.to_string());
            }
        }
        if !properties.is_empty() {
            records.push((devpath, properties));
        }
    }
    records
}

/// Convierte `udevadm info --query=property` en un mapa.
pub fn parse_udev_properties(text: &str) -> StringMap {
    let mut properties = StringMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=') {
            properties.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    properties
}

fn proc_vendor_product(line: &str) -> Option<(String, String)> {
    let mut search = 0usize;
    while let Some(relative) = line[search..].find("Vendor=") {
        let vendor_start = search + relative + "Vendor=".len();
        if let Some(vendor) = line.get(vendor_start..vendor_start + 4)
            && vendor.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            let mut product_search = vendor_start + 4;
            while let Some(relative) = line[product_search..].find("Product=") {
                let product_start = product_search + relative + "Product=".len();
                if let Some(product) = line.get(product_start..product_start + 4)
                    && product.bytes().all(|byte| byte.is_ascii_hexdigit())
                {
                    return Some((vendor.to_lowercase(), product.to_lowercase()));
                }
                product_search = product_start;
                if product_search >= line.len() {
                    break;
                }
            }
        }
        search = vendor_start;
        if search >= line.len() {
            break;
        }
    }
    None
}

/// Convierte `/proc/bus/input/devices` en una lista de dispositivos.
pub fn parse_proc_blocks(text: &str) -> Vec<ProcInput> {
    let mut blocks = Vec::new();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return blocks;
    }
    for block in split_blocks(trimmed) {
        let block = block.as_str();
        let mut name = String::new();
        let mut phys = String::new();
        let mut sysfs = String::new();
        let mut uniq = String::new();
        let mut handlers: Vec<String> = Vec::new();
        let mut vendor_id = String::new();
        let mut product_id = String::new();
        for line in block.lines() {
            if let Some(value) = line.strip_prefix("N: Name=") {
                name = unquote_proc_value(value);
            } else if let Some(value) = line.strip_prefix("P: Phys=") {
                phys = field(value, "").to_string();
            } else if let Some(value) = line.strip_prefix("S: Sysfs=") {
                sysfs = value.trim().to_string();
            } else if let Some(value) = line.strip_prefix("U: Uniq=") {
                uniq = field(value, "").to_string();
            } else if let Some(value) = line.strip_prefix("H: Handlers=") {
                handlers = value.split_whitespace().map(str::to_string).collect();
            } else if line.starts_with("I: Bus=")
                && let Some((vendor, product)) = proc_vendor_product(line)
            {
                vendor_id = vendor;
                product_id = product;
            }
        }
        if !name.is_empty() {
            blocks.push(ProcInput {
                name,
                phys,
                sysfs,
                uniq,
                handlers,
                vendor_id,
                product_id,
            });
        }
    }
    blocks
}

/// Índice de `/proc/bus/input/devices` por handler (eventX, jsX).
pub fn parse_proc_input(text: &str) -> HashMap<String, ProcInput> {
    let mut index = HashMap::new();
    for info in parse_proc_blocks(text) {
        for handler in &info.handlers {
            if handler.starts_with("event") || handler.starts_with("js") {
                index.insert(handler.clone(), info.clone());
            }
        }
    }
    index
}

const AUXILIARY_INPUT_PROPERTIES: &[&str] = &[
    "ID_INPUT_ACCELEROMETER",
    "ID_INPUT_GYROSCOPE",
    "ID_INPUT_MAGNETOMETER",
    "ID_INPUT_TOUCHPAD",
    "ID_INPUT_TOUCHSCREEN",
    "ID_INPUT_TABLET",
];

const AUXILIARY_NAME_HINTS: &[&str] = &[
    "motion sensors",
    "motion sensor",
    "touchpad",
    "touch pad",
    "accelerometer",
    "gyroscope",
    "magnetometer",
];

fn truthy_property(value: Option<&String>) -> bool {
    matches!(
        value.map(|value| value.trim().to_lowercase()).as_deref(),
        Some("1") | Some("true") | Some("yes")
    )
}

/// Detecta interfaces auxiliares que no son el gamepad principal.
pub fn is_auxiliary_input(device: &Joystick) -> bool {
    for key in AUXILIARY_INPUT_PROPERTIES {
        if truthy_property(device.properties.get(*key)) {
            return true;
        }
    }
    let text = format!("{} {}", device.name, device.model).to_lowercase();
    AUXILIARY_NAME_HINTS.iter().any(|hint| text.contains(hint))
}

fn is_input_interface(properties: &StringMap) -> bool {
    if properties
        .get("SUBSYSTEM")
        .map(|value| value.trim().to_lowercase())
        .as_deref()
        == Some("input")
    {
        return true;
    }
    if truthy_property(properties.get("ID_INPUT")) {
        return true;
    }
    let devname = properties.get("DEVNAME").map(String::as_str).unwrap_or("");
    if devname.is_empty() {
        return false;
    }
    let base = Path::new(devname)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    base.starts_with("event") || base.starts_with("js")
}

fn is_joystick(properties: &StringMap) -> bool {
    if !is_input_interface(properties) {
        return false;
    }
    let value = properties
        .get("ID_INPUT_JOYSTICK")
        .map(|value| value.trim().to_lowercase())
        .unwrap_or_default();
    if matches!(value.as_str(), "1" | "true" | "yes") {
        return true;
    }
    let devname = properties.get("DEVNAME").map(String::as_str).unwrap_or("");
    if devname.is_empty() {
        return false;
    }
    Path::new(devname)
        .file_name()
        .map(|name| name.to_string_lossy().starts_with("js"))
        .unwrap_or(false)
}

fn group_key(properties: &StringMap, devpath: &str) -> String {
    let serial = properties
        .get("ID_SERIAL")
        .or_else(|| properties.get("ID_SERIAL_SHORT"))
        .cloned()
        .unwrap_or_default();
    let path = if !devpath.is_empty() {
        devpath.to_string()
    } else {
        properties.get("DEVPATH").cloned().unwrap_or_default()
    };
    let mut parent = strip_event_js_suffix(&path);
    if parent.is_empty() {
        parent = properties
            .get("ID_PATH")
            .cloned()
            .unwrap_or_else(|| path.clone());
    }
    if serial.is_empty() {
        if parent.is_empty() {
            path
        } else {
            parent
        }
    } else {
        format!("{serial}|{parent}")
    }
}

fn strip_event_js_suffix(path: &str) -> String {
    let Some((parent, base)) = path.rsplit_once('/') else {
        return path.to_string();
    };
    let suffix = base
        .strip_prefix("event")
        .or_else(|| base.strip_prefix("js"));
    if let Some(rest) = suffix
        && !rest.is_empty()
        && rest.bytes().all(|byte| byte.is_ascii_digit())
    {
        return parent.to_string();
    }
    path.to_string()
}

fn proc_names_for_handlers(
    host: &Host,
    handlers: impl IntoIterator<Item = String>,
) -> HashMap<String, String> {
    let Ok(text) = host.read_text(Path::new("/proc/bus/input/devices")) else {
        return HashMap::new();
    };
    let index = parse_proc_input(&text);
    let mut names = HashMap::new();
    for handler in handlers {
        if let Some(info) = index.get(&handler)
            && !info.name.is_empty()
        {
            names.insert(handler, info.name.clone());
        }
    }
    names
}

fn names_from_attribute_walk(
    host: &Host,
    event_devices: impl IntoIterator<Item = String>,
) -> HashMap<String, String> {
    let mut names = HashMap::new();
    for device in event_devices {
        let argv = vec![
            "udevadm".to_string(),
            "info".to_string(),
            "--attribute-walk".to_string(),
            "--name".to_string(),
            device.clone(),
        ];
        let Ok(result) = host.run(&argv, None, 20.0, false) else {
            continue;
        };
        if !result.ok() {
            continue;
        }
        for line in result.stdout.lines() {
            if let Some(start) = line.find("ATTRS{name}==\"") {
                let rest = &line[start + "ATTRS{name}==\"".len()..];
                if let Some(end) = rest.rfind('"') {
                    let name = rest[..end].replace("\\\"", "\"").replace("\\\\", "\\");
                    if !name.is_empty() {
                        let base = Path::new(&device)
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        names.insert(base, name);
                    }
                    break;
                }
            }
        }
    }
    names
}

struct Group {
    props: StringMap,
    props_are_event: bool,
    devpaths: BTreeSet<String>,
    events: BTreeSet<String>,
    js: BTreeSet<String>,
}

fn build_joystick(
    base_properties: &StringMap,
    key: String,
    devpaths: &BTreeSet<String>,
    event_devices: &BTreeSet<String>,
    js_devices: &BTreeSet<String>,
    names: &HashMap<String, String>,
    fallback_names: &[String],
) -> Joystick {
    let name_for = |device: &str| -> String {
        let base = Path::new(device)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        names
            .get(&base)
            .or_else(|| names.get(device))
            .cloned()
            .unwrap_or_default()
    };

    let js_names: Vec<String> = js_devices
        .iter()
        .map(|device| name_for(device))
        .filter(|name| !name.is_empty())
        .collect();
    let event_names: Vec<String> = event_devices
        .iter()
        .map(|device| name_for(device))
        .filter(|name| !name.is_empty())
        .collect();
    let mut all_names: Vec<String> = Vec::new();
    for name in js_names
        .iter()
        .chain(event_names.iter())
        .chain(fallback_names.iter())
    {
        if !name.is_empty() && !all_names.contains(name) {
            all_names.push(name.clone());
        }
    }

    let vendor = humanize_udev_name(
        base_properties
            .get("ID_VENDOR_FROM_DATABASE")
            .or_else(|| base_properties.get("ID_VENDOR_ENC"))
            .or_else(|| base_properties.get("ID_VENDOR"))
            .map(String::as_str)
            .unwrap_or(""),
    );
    let model = humanize_udev_name(
        base_properties
            .get("ID_MODEL_FROM_DATABASE")
            .or_else(|| base_properties.get("ID_MODEL_ENC"))
            .or_else(|| base_properties.get("ID_MODEL"))
            .map(String::as_str)
            .unwrap_or(""),
    );
    let name = all_names.first().cloned().unwrap_or_else(|| model.clone());
    let serial = base_properties
        .get("ID_SERIAL_SHORT")
        .or_else(|| base_properties.get("ID_SERIAL"))
        .cloned()
        .unwrap_or_default();
    let bus = bus_from_properties(base_properties);
    Joystick {
        key,
        name,
        vendor,
        model,
        vendor_id: normalize_hex_id(base_properties.get("ID_VENDOR_ID").map(String::as_str)),
        product_id: normalize_hex_id(base_properties.get("ID_MODEL_ID").map(String::as_str)),
        serial,
        bus,
        devpaths: devpaths.iter().cloned().collect(),
        event_devices: event_devices.iter().cloned().collect(),
        js_devices: js_devices.iter().cloned().collect(),
        input_names: all_names,
        properties: base_properties.clone(),
    }
}

/// Extrae los joysticks de la salida de `udevadm info --export-db`.
pub fn joysticks_from_export_db(text: &str, host: &Host) -> Vec<Joystick> {
    let mut groups: OrderedMap<String, Group> = OrderedMap::new();
    for (devpath, properties) in parse_export_db(text) {
        if !is_joystick(&properties) {
            continue;
        }
        let key = group_key(&properties, &devpath);
        let group = groups.entry(key).or_insert_with(|| Group {
            props: properties.clone(),
            props_are_event: false,
            devpaths: BTreeSet::new(),
            events: BTreeSet::new(),
            js: BTreeSet::new(),
        });
        group.devpaths.insert(
            properties
                .get("DEVPATH")
                .cloned()
                .unwrap_or_else(|| devpath.clone()),
        );
        let devname = properties.get("DEVNAME").cloned().unwrap_or_default();
        let base = Path::new(&devname)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if base.starts_with("event") {
            group.events.insert(devname);
            if !group.props_are_event {
                group.props = properties;
                group.props_are_event = true;
            }
        } else if base.starts_with("js") {
            group.js.insert(devname);
        }
    }

    if groups.is_empty() {
        return Vec::new();
    }

    let mut handlers: Vec<String> = Vec::new();
    for group in groups.values() {
        for device in group.events.iter().chain(group.js.iter()) {
            let base = Path::new(device)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            handlers.push(base);
        }
    }
    let mut names = proc_names_for_handlers(host, handlers);

    let all_events: Vec<String> = groups
        .values()
        .flat_map(|group| group.events.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if names.is_empty() && !all_events.is_empty() {
        names.extend(names_from_attribute_walk(host, all_events));
    }

    let joysticks: Vec<Joystick> = groups
        .iter()
        .map(|(key, group)| {
            build_joystick(
                &group.props,
                key.clone(),
                &group.devpaths,
                &group.events,
                &group.js,
                &names,
                &[],
            )
        })
        .collect();
    deduplicate_and_sort(joysticks)
}

fn infer_bus_from_sysfs(sysfs: &str) -> String {
    let lowered = sysfs.to_lowercase();
    if lowered.contains("/bluetooth/") {
        return "bluetooth".to_string();
    }
    if lowered.contains("/usb") {
        return "usb".to_string();
    }
    if lowered.contains("/i2c") {
        return "i2c".to_string();
    }
    String::new()
}

/// Fallback para sistemas sin `udevadm`: lee `/proc` y `/sys`.
pub fn joysticks_from_proc(host: &Host) -> Vec<Joystick> {
    let Ok(text) = host.read_text(Path::new("/proc/bus/input/devices")) else {
        return Vec::new();
    };

    let mut joysticks = Vec::new();
    for info in parse_proc_blocks(&text) {
        if !info
            .handlers
            .iter()
            .any(|handler| handler.starts_with("js"))
        {
            continue;
        }
        let event_devices: BTreeSet<String> = info
            .handlers
            .iter()
            .filter(|handler| handler.starts_with("event"))
            .map(|handler| format!("/dev/input/{handler}"))
            .collect();
        let js_devices: BTreeSet<String> = info
            .handlers
            .iter()
            .filter(|handler| handler.starts_with("js"))
            .map(|handler| format!("/dev/input/{handler}"))
            .collect();
        let bus = infer_bus_from_sysfs(if info.sysfs.is_empty() {
            &info.phys
        } else {
            &info.sysfs
        });
        let mut properties = StringMap::new();
        properties.insert("ID_INPUT_JOYSTICK".into(), "1".into());
        properties.insert("ID_VENDOR_ID".into(), info.vendor_id.clone());
        properties.insert("ID_MODEL_ID".into(), info.product_id.clone());
        properties.insert("ID_BUS".into(), bus.clone());
        properties.insert("ID_SERIAL".into(), info.uniq.clone());
        properties.insert("DEVPATH".into(), info.sysfs.clone());
        properties.insert(
            "DEVNAME".into(),
            js_devices.iter().next().cloned().unwrap_or_default(),
        );
        let name = info.name.clone();
        let key = if !info.sysfs.is_empty() {
            info.sysfs.clone()
        } else {
            format!("{}:{}:{}", info.vendor_id, info.product_id, info.phys)
        };
        joysticks.push(Joystick {
            key,
            name: name.clone(),
            vendor: String::new(),
            model: name.clone(),
            vendor_id: info.vendor_id.clone(),
            product_id: info.product_id.clone(),
            serial: info.uniq.clone(),
            bus,
            devpaths: if info.sysfs.is_empty() {
                Vec::new()
            } else {
                vec![info.sysfs.clone()]
            },
            event_devices: event_devices.into_iter().collect(),
            js_devices: js_devices.into_iter().collect(),
            input_names: if name.is_empty() {
                Vec::new()
            } else {
                vec![name]
            },
            properties,
        });
    }
    deduplicate_and_sort(joysticks)
}

fn deduplicate_and_sort(joysticks: impl IntoIterator<Item = Joystick>) -> Vec<Joystick> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut result = Vec::new();
    for joystick in joysticks {
        if !seen.insert(joystick.key.clone()) {
            continue;
        }
        result.push(joystick);
    }
    result.sort_by_key(|item| {
        (
            if item.is_usb() {
                0
            } else if item.is_bluetooth() {
                1
            } else {
                2
            },
            item.display_name().to_lowercase(),
        )
    });
    result
}

/// Descarta interfaces sin `js` que duplican un gamepad con `js`.
pub fn drop_jsless_duplicates(joysticks: impl IntoIterator<Item = Joystick>) -> Vec<Joystick> {
    let devices: Vec<Joystick> = joysticks.into_iter().collect();
    let with_js: HashSet<(String, String, String, String)> = devices
        .iter()
        .filter(|device| !device.js_devices.is_empty())
        .map(|device| {
            (
                device.vendor_id.clone(),
                device.product_id.clone(),
                device.bus.clone(),
                device.display_name().to_lowercase(),
            )
        })
        .collect();
    devices
        .into_iter()
        .filter(|device| {
            !device.js_devices.is_empty()
                || !with_js.contains(&(
                    device.vendor_id.clone(),
                    device.product_id.clone(),
                    device.bus.clone(),
                    device.display_name().to_lowercase(),
                ))
        })
        .collect()
}

/// Un dispositivo del subsistema `hid` y su estado de binding.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HidDevice {
    pub identifier: String,
    pub name: String,
    pub sysname: String,
    pub driver: String,
}

impl HidDevice {
    pub fn bound(&self) -> bool {
        !self.driver.is_empty()
    }
}

/// Resultado de una pasada de detección.
#[derive(Debug, Clone, Default)]
pub struct Detection {
    pub joysticks: Vec<Joystick>,
    pub hid_devices: Vec<HidDevice>,
    pub usb_devices: Vec<UsbPowerDevice>,
}

/// Extrae los dispositivos HID de `udevadm info --export-db`.
pub fn hid_devices_from_export_db(text: &str) -> Vec<HidDevice> {
    let mut devices = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (devpath, properties) in parse_export_db(text) {
        if properties
            .get("SUBSYSTEM")
            .map(|value| value.trim().to_lowercase())
            .as_deref()
            != Some("hid")
        {
            continue;
        }
        let hid_id = properties
            .get("HID_ID")
            .map(|value| value.trim())
            .unwrap_or("");
        let parts: Vec<&str> = hid_id.split(':').collect();
        if parts.len() != 3 {
            continue;
        }
        let vendor_raw = parts[1].trim().to_lowercase();
        let product_raw = parts[2].trim().to_lowercase();
        let vendor_id = if vendor_raw.len() >= 4 {
            &vendor_raw[vendor_raw.len() - 4..]
        } else {
            vendor_raw.as_str()
        };
        let product_id = if product_raw.len() >= 4 {
            &product_raw[product_raw.len() - 4..]
        } else {
            product_raw.as_str()
        };
        if !is_lower_hex4(vendor_id) || !is_lower_hex4(product_id) {
            continue;
        }
        let sysname = Path::new(&devpath)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if sysname.is_empty() || !seen.insert(sysname.clone()) {
            continue;
        }
        devices.push(HidDevice {
            identifier: format!("{vendor_id}:{product_id}"),
            name: properties
                .get("HID_NAME")
                .map(|value| value.trim().to_string())
                .unwrap_or_default(),
            sysname,
            driver: properties
                .get("DRIVER")
                .map(|value| value.trim().to_string())
                .unwrap_or_default(),
        });
    }
    devices
}

/// Detecta joysticks y dispositivos HID en una sola lectura de udev.
pub fn detect_state(host: &Host) -> Detection {
    let usb_devices = scan_usb_power(host, crate::power::USB_DEVICES_DIR);
    let result = host.run(
        &[
            "udevadm".to_string(),
            "info".to_string(),
            "--export-db".to_string(),
        ],
        None,
        40.0,
        false,
    );

    let filtered = |items: Vec<Joystick>| -> Vec<Joystick> {
        drop_jsless_duplicates(
            items
                .into_iter()
                .filter(|device| !is_auxiliary_input(device)),
        )
    };

    match result {
        Ok(result) if result.ok() => {
            let joysticks = joysticks_from_export_db(&result.stdout, host);
            let hid_devices = hid_devices_from_export_db(&result.stdout);
            if !joysticks.is_empty() {
                return Detection {
                    joysticks: filtered(joysticks),
                    hid_devices,
                    usb_devices,
                };
            }
            Detection {
                joysticks: filtered(joysticks_from_proc(host)),
                hid_devices,
                usb_devices,
            }
        }
        _ => Detection {
            joysticks: filtered(joysticks_from_proc(host)),
            hid_devices: Vec::new(),
            usb_devices,
        },
    }
}

/// Detecta los joysticks conectados.
pub fn detect_joysticks(host: &Host) -> Vec<Joystick> {
    detect_state(host).joysticks
}

/// Busca un joystick por índice (1-based), `VID:PID` o nombre parcial.
pub fn find_joystick(joysticks: &[Joystick], selector: &str) -> Option<Joystick> {
    let selector = selector.trim();
    if selector.is_empty() {
        return None;
    }
    if selector.chars().all(|c| c.is_ascii_digit()) {
        let Ok(index) = selector.parse::<usize>() else {
            return None;
        };
        if index == 0 || index > joysticks.len() {
            return None;
        }
        return Some(joysticks[index - 1].clone());
    }
    let lowered = selector.to_lowercase();
    if let Some(exact) = joysticks.iter().find(|item| {
        item.identifier().to_lowercase() == lowered || item.display_name().to_lowercase() == lowered
    }) {
        return Some(exact.clone());
    }
    let matches: Vec<&Joystick> = joysticks
        .iter()
        .filter(|item| {
            item.display_name().to_lowercase().contains(&lowered)
                || item.identifier().to_lowercase().contains(&lowered)
                || item.name.to_lowercase().contains(&lowered)
        })
        .collect();
    if matches.len() == 1 {
        Some(matches[0].clone())
    } else {
        None
    }
}

/// Construye un joystick para los tests a partir de sus datos mínimos.
#[allow(clippy::too_many_arguments)]
pub fn make_joystick(
    key: &str,
    name: &str,
    vendor_id: &str,
    product_id: &str,
    bus: &str,
) -> Joystick {
    Joystick {
        key: key.to_string(),
        name: name.to_string(),
        vendor: String::new(),
        model: name.to_string(),
        vendor_id: vendor_id.to_string(),
        product_id: product_id.to_string(),
        serial: String::new(),
        bus: bus.to_string(),
        devpaths: Vec::new(),
        event_devices: Vec::new(),
        js_devices: Vec::new(),
        input_names: Vec::new(),
        properties: StringMap::new(),
    }
}

/// Ficheros `rules` de un paquete: mapa ordenado.
pub type RuleFiles = FileMap;

impl From<HostError> for String {
    fn from(error: HostError) -> Self {
        error.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::python_repr;

    #[test]
    fn unquotes_proc_names() {
        assert_eq!(unquote_proc_value("\"Sony Pad\""), "Sony Pad");
        assert_eq!(unquote_proc_value("\"a\\\"b\""), "a\"b");
        assert_eq!(unquote_proc_value("\"a\\\\b\""), "a\\b");
    }

    #[test]
    fn decodes_udev_encoding() {
        assert_eq!(decode_udev_encoding("Microsoft\\x20Xbox"), "Microsoft Xbox");
    }

    #[test]
    fn normalizes_hex_ids() {
        assert_eq!(normalize_hex_id(Some("045E")), "045e");
        assert_eq!(normalize_hex_id(Some("abcd")), "abcd");
        assert_eq!(normalize_hex_id(Some("xyz")), "");
        assert_eq!(normalize_hex_id(None), "");
    }

    #[test]
    fn parses_export_db() {
        let text = "P: /devices/usb1\nE: ID_BUS=usb\nE: ID_VENDOR_ID=045e\n\nP: /devices/usb2\nE: ID_BUS=bluetooth\n";
        let records = parse_export_db(text);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].0, "/devices/usb1");
        assert_eq!(
            records[0].1.get("ID_VENDOR_ID").map(String::as_str),
            Some("045e")
        );
        assert_eq!(
            records[1].1.get("ID_BUS").map(String::as_str),
            Some("bluetooth")
        );
    }

    #[test]
    fn parses_proc_blocks() {
        let text = "I: Bus=0003 Vendor=045e Product=0b13 Version=0110\nN: Name=\"Microsoft X-Box pad\"\nP: Phys=usb-0000:00:14.0-1/input0\nS: Sysfs=/devices/pci0000:00/usb1/input/input20\nU: Uniq=ABC\nH: Handlers=js0 event20\n\n";
        let blocks = parse_proc_blocks(text);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].name, "Microsoft X-Box pad");
        assert_eq!(blocks[0].vendor_id, "045e");
        assert_eq!(blocks[0].product_id, "0b13");
        assert_eq!(blocks[0].handlers, vec!["js0", "event20"]);
    }

    #[test]
    fn title_case_matches_python() {
        assert_eq!(python_title("usb"), "Usb");
        assert_eq!(python_title("game pad"), "Game Pad");
        assert_eq!(python_title(""), "");
    }

    #[test]
    fn hardware_joystick_requires_ids() {
        let device = make_joystick("k", "Pad", "", "", "usb");
        assert_eq!(device.identifier(), "VID/PID desconocido");
    }

    #[test]
    fn repr_of_host_error() {
        let error = HostError::new("boom");
        assert_eq!(String::from(error), "boom");
        assert_eq!(python_repr("x"), "'x'");
    }
}
