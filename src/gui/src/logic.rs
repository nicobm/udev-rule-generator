//! Lógica de la interfaz sin dependencias gráficas (estado, reglas de
//! interruptores y plan de aplicación de cambios).
//!
//! Port de `gui/window.py` y `gui/device_manager.py`.

use std::collections::{HashMap, HashSet};

use udev_rule_generator_core::devices::{HidDevice, Joystick};
use udev_rule_generator_core::external::ExternalRules;
use udev_rule_generator_core::host::Host;
use udev_rule_generator_core::installed::InstalledRule;
use udev_rule_generator_core::known::{KnownDevice, KnownDevices};
use udev_rule_generator_core::power::UsbPowerDevice;
use udev_rule_generator_core::presets::{
    preset_filenames, preset_files, presets, presets_trigger, Preset,
};
use udev_rule_generator_core::privileged::{
    apply_rule_changes, usb_rebinds_for_compaction, HidBindingChange,
};
use udev_rule_generator_core::rules::{build_rule, RuleAction};
use udev_rule_generator_core::tr;
use udev_rule_generator_core::userconfig::device_identity;
use udev_rule_generator_core::FileMap;

/// Iconos elegibles: (id guardado, nombre del icono).
pub const ICONS: &[(&str, &str)] = &[
    ("controller", "controller-symbolic"),
    ("joystick", "joystick-symbolic"),
    ("gamepad", "gamepad-symbolic"),
    ("nintendo-switch", "nintendo-switch-symbolic"),
    ("playstation", "playstation-symbolic"),
    ("xbox", "xbox-symbolic"),
    ("steam", "steam-symbolic"),
    ("face-cool", "face-cool-symbolic"),
    ("dpad", "dpad-symbolic"),
];


pub const PRESET_STEAM: &str = "steam-devices";
pub const PRESET_GDU: &str = "game-devices-udev";
pub const PRESET_BLACKLIST: &str = "joystick-blacklist";

pub const COLORS: &[&str] = &[
    "red", "green", "yellow", "blue", "magenta", "cyan", "orange", "pink", "gray", "white",
];

pub fn icon_name(icon_id: &str) -> String {
    ICONS
        .iter()
        .find(|(id, _)| *id == icon_id)
        .map(|(_, name)| (*name).to_string())
        .unwrap_or_else(|| "gamepad-symbolic".to_string())
}

pub fn normalize_color(color_id: &str) -> String {
    let alias = match color_id {
        "black" | "bright-black" => "gray",
        "bright-red" => "red",
        "bright-green" => "green",
        "bright-yellow" => "yellow",
        "bright-blue" => "blue",
        "bright-magenta" => "magenta",
        "bright-cyan" => "cyan",
        "bright-white" => "white",
        other => other,
    };
    if COLORS.contains(&alias) {
        alias.to_string()
    } else {
        "white".to_string()
    }
}

#[derive(Default, Clone)]
pub struct Pending {
    pub known: indexmap::IndexMap<String, bool>,
    pub unknown: indexmap::IndexMap<String, Joystick>,
    pub ignored: indexmap::IndexMap<String, bool>,
    pub ignored_joysticks: indexmap::IndexMap<String, Joystick>,
    pub presets: indexmap::IndexMap<String, bool>,
}

pub struct State {
    pub store: KnownDevices,
    pub connected: Vec<Joystick>,
    pub hid: Vec<HidDevice>,
    pub usb: Vec<UsbPowerDevice>,
    pub uinput: bool,
    pub installed: Vec<InstalledRule>,
    pub pending: Pending,
    pub first_detection: bool,
    pub steam_installed: bool,
    pub gdu_installed: bool,
    pub blacklist_installed: bool,
    pub preset_counts: HashMap<String, (usize, usize)>,
    pub fingerprint: String,
    pub pending_hide: Option<KnownDevice>,
}

impl State {
    pub fn new() -> State {
        State {
            store: KnownDevices::new(None),
            connected: Vec::new(),
            hid: Vec::new(),
            usb: Vec::new(),
            uinput: true,
            installed: Vec::new(),
            pending: Pending::default(),
            first_detection: true,
            steam_installed: false,
            gdu_installed: false,
            blacklist_installed: false,
            preset_counts: HashMap::new(),
            fingerprint: String::new(),
            pending_hide: None,
        }
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.known.is_empty()
            || !self.pending.unknown.is_empty()
            || !self.pending.ignored.is_empty()
            || !self.pending.presets.is_empty()
    }
}

/// Nombres finales de las reglas de un preset: primero los archivos retenidos
/// por el usuario y, si no hay, los del ZIP incluido en la aplicación.
pub fn preset_rule_names(external: &ExternalRules, preset: &Preset) -> Vec<String> {
    if let Some(stored) = external.filenames(preset) {
        return stored;
    }
    let mut archives = HashMap::new();
    if let Some(data) = external.archive_bytes(preset) {
        archives.insert(preset.id.clone(), data);
    }
    preset_filenames(std::slice::from_ref(preset), Some(&archives))
        .unwrap_or_default()
        .into_iter()
        .collect()
}

pub fn preset_by_id(id: &str) -> Preset {
    presets()
        .into_iter()
        .find(|preset| preset.id == id)
        .unwrap_or_default()
}

/// Filas de la sección Ignorados y su estado deseado (ON = deshabilitado).
pub fn ignored_entries(
    records: &[KnownDevice],
    connected: &[Joystick],
    pending_ignored: &indexmap::IndexMap<String, bool>,
) -> Vec<(Joystick, Option<KnownDevice>, bool)> {
    let ignored_ids: HashSet<String> = connected
        .iter()
        .filter(|device| device.is_ignorable())
        .map(device_identity)
        .collect();
    let mut items: Vec<(Joystick, Option<KnownDevice>, bool)> = Vec::new();
    let known_ids: HashSet<String> = records
        .iter()
        .filter(|record| record.ignorable || ignored_ids.contains(&record.id))
        .filter(|record| !record.hidden)
        .map(|record| record.id.clone())
        .collect();
    for record in records {
        if !(record.ignorable || ignored_ids.contains(&record.id)) || record.hidden {
            continue;
        }
        let joystick = connected
            .iter()
            .find(|device| device_identity(device) == record.id)
            .cloned()
            .unwrap_or_else(|| record.to_joystick());
        let ignored = pending_ignored
            .get(&record.id)
            .copied()
            .unwrap_or(record.ignored);
        items.push((joystick, Some(record.clone()), ignored));
    }
    for device in connected {
        let identity = device_identity(device);
        if !device.is_ignorable() || known_ids.contains(&identity) {
            continue;
        }
        let ignored = pending_ignored.get(&identity).copied().unwrap_or(false);
        items.push((device.clone(), None, ignored));
    }
    items.sort_by_key(|(device, _record, _ignored)| device.display_name().to_lowercase());
    items
}

pub fn detection_fingerprint(detection: &udev_rule_generator_core::devices::Detection) -> String {
    let mut parts: Vec<String> = detection
        .joysticks
        .iter()
        .map(|device| {
            format!(
                "{}|{}|{}|{}",
                device.key,
                device.display_name(),
                device.identifier(),
                device.js_devices.join(",")
            )
        })
        .collect();
    parts.sort();
    for device in &detection.hid_devices {
        parts.push(format!(
            "hid:{}|{}|{}",
            device.identifier, device.sysname, device.driver
        ));
    }
    for device in &detection.usb_devices {
        parts.push(format!(
            "usb:{}|{}|{}|{}",
            device.sysname, device.vendor_id, device.product_id, device.authorized
        ));
    }
    parts.join("\n")
}

pub fn has_hardware_id(vendor_id: &str, product_id: &str) -> bool {
    let vendor = vendor_id.to_lowercase();
    let product = product_id.to_lowercase();
    let hex = |value: &str| value.len() == 4 && value.chars().all(|c| c.is_ascii_hexdigit());
    hex(&vendor) && hex(&product) && vendor != "0000" && product != "0000"
}

pub fn js_nodes_label(device: &Joystick) -> String {
    let mut names: Vec<String> = Vec::new();
    for node in &device.js_devices {
        let name = node.rsplit('/').next().unwrap_or("").to_string();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(", ")
}

/// Estados de todos los interruptores que controla el maestro: dispositivos
/// visibles, conectados sin guardar, ignorados y las tres reglas externas.
pub fn collect_master_switches(
    devices: &[KnownDevice],
    connected: &[Joystick],
    pending_known: &indexmap::IndexMap<String, bool>,
    pending_unknown: &indexmap::IndexMap<String, Joystick>,
    pending_ignored: &indexmap::IndexMap<String, bool>,
    presets: [bool; 3],
) -> Vec<bool> {
    let ignorable: HashSet<String> = connected
        .iter()
        .filter(|device| device.is_ignorable())
        .map(device_identity)
        .collect();
    let mut switches: Vec<bool> = Vec::new();
    let mut device_ids: HashSet<String> = HashSet::new();
    for record in devices {
        if record.hidden
            || record.ignorable
            || ignorable.contains(&record.id)
            || !has_hardware_id(&record.vendor_id, &record.product_id)
        {
            continue;
        }
        device_ids.insert(record.id.clone());
        switches.push(
            pending_known
                .get(&record.id)
                .copied()
                .unwrap_or(record.active),
        );
    }
    for device in connected {
        let identity = device_identity(device);
        if device.is_ignorable()
            || device_ids.contains(&identity)
            || !has_hardware_id(&device.vendor_id, &device.product_id)
        {
            continue;
        }
        switches.push(pending_unknown.contains_key(&identity));
    }
    let mut known_ignored: HashSet<String> = HashSet::new();
    for record in devices {
        if !(record.ignorable || ignorable.contains(&record.id)) || record.hidden {
            continue;
        }
        known_ignored.insert(record.id.clone());
        switches.push(
            pending_ignored
                .get(&record.id)
                .copied()
                .unwrap_or(record.ignored),
        );
    }
    for device in connected {
        let identity = device_identity(device);
        if !device.is_ignorable() || known_ignored.contains(&identity) {
            continue;
        }
        switches.push(pending_ignored.get(&identity).copied().unwrap_or(false));
    }
    switches.extend_from_slice(&presets);
    switches
}

/// Estado pendiente que hay que guardar para una regla externa.
///
/// `visible` es el estado actual del interruptor (lo que ve el usuario),
/// `active` el valor que impone el maestro y `available` si la regla puede
/// funcionar (steam-devices necesita uinput). `None` significa "sin cambio".
pub fn preset_pending(visible: bool, active: bool, available: bool) -> Option<bool> {
    if active && !available {
        return None;
    }
    if visible == active {
        None
    } else {
        Some(active)
    }
}


impl State {
    /// Estado visible de un interruptor de regla externa (pendiente o instalado).
    pub fn preset_active(&self, id: &str) -> bool {
        let installed = match id {
            PRESET_STEAM => self.steam_installed,
            PRESET_GDU => self.gdu_installed,
            _ => self.blacklist_installed,
        };
        self.pending.presets.get(id).copied().unwrap_or(installed)
    }

    /// Calcula los pendientes que impone el interruptor maestro.
    pub fn set_all_pending(&mut self, active: bool) {
        let devices = self.store.devices();
        let connected = self.connected.clone();
        let uinput = self.uinput;
        let installed_presets = [
            self.steam_installed,
            self.gdu_installed,
            self.blacklist_installed,
        ];
        let ignorable: HashSet<String> = connected
            .iter()
            .filter(|device| device.is_ignorable())
            .map(device_identity)
            .collect();
        let known_ids: HashSet<String> = devices
            .iter()
            .filter(|record| {
                !record.hidden
                    && !record.ignorable
                    && !ignorable.contains(&record.id)
                    && has_hardware_id(&record.vendor_id, &record.product_id)
            })
            .map(|record| record.id.clone())
            .collect();
        for record in &devices {
            if !known_ids.contains(&record.id) {
                continue;
            }
            if record.active != active {
                self.pending.known.insert(record.id.clone(), active);
            } else {
                self.pending.known.shift_remove(&record.id);
            }
        }
        if active {
            for device in &connected {
                let identity = device_identity(device);
                if device.is_ignorable()
                    || known_ids.contains(&identity)
                    || !has_hardware_id(&device.vendor_id, &device.product_id)
                {
                    continue;
                }
                self.pending.unknown.insert(identity.clone(), device.clone());
                self.pending.known.insert(identity, true);
            }
        } else {
            self.pending.unknown.clear();
            let unknown_ids: Vec<String> = self
                .pending
                .known
                .keys()
                .filter(|identity| !known_ids.contains(*identity))
                .cloned()
                .collect();
            for identity in unknown_ids {
                self.pending.known.shift_remove(&identity);
            }
        }
        for (index, (id, available)) in [
            (PRESET_STEAM, uinput),
            (PRESET_GDU, true),
            (PRESET_BLACKLIST, true),
        ]
        .into_iter()
        .enumerate()
        {
            let installed = installed_presets[index];
            if active {
                if !available {
                    if !installed {
                        self.pending.presets.shift_remove(id);
                    }
                } else if installed {
                    self.pending.presets.shift_remove(id);
                } else {
                    self.pending.presets.insert(id.to_string(), true);
                }
            } else if installed {
                self.pending.presets.insert(id.to_string(), false);
            } else {
                self.pending.presets.shift_remove(id);
            }
        }
        // Interruptores de Ignorados: ON deshabilita y libera el nodo js.
        let mut known_ignored: HashSet<String> = HashSet::new();
        for record in &devices {
            if !(record.ignorable || ignorable.contains(&record.id)) || record.hidden {
                continue;
            }
            known_ignored.insert(record.id.clone());
            if record.ignored == active {
                self.pending.ignored.shift_remove(&record.id);
                self.pending.ignored_joysticks.shift_remove(&record.id);
            } else {
                let joystick = connected
                    .iter()
                    .find(|device| device_identity(device) == record.id)
                    .cloned()
                    .unwrap_or_else(|| record.to_joystick());
                self.pending.ignored.insert(record.id.clone(), active);
                self.pending
                    .ignored_joysticks
                    .insert(record.id.clone(), joystick);
            }
        }
        for device in &connected {
            let identity = device_identity(device);
            if !device.is_ignorable() || known_ignored.contains(&identity) {
                continue;
            }
            if active {
                self.pending.ignored.insert(identity.clone(), true);
                self.pending
                    .ignored_joysticks
                    .insert(identity, device.clone());
            } else {
                self.pending.ignored.shift_remove(&identity);
                self.pending.ignored_joysticks.shift_remove(&identity);
            }
        }
    }

    /// `true` si todos los interruptores (incluido el maestro) están en ON.
    pub fn all_on(&self) -> bool {
        let switches = collect_master_switches(
            &self.store.devices(),
            &self.connected,
            &self.pending.known,
            &self.pending.unknown,
            &self.pending.ignored,
            [
                !self.uinput || self.preset_active(PRESET_STEAM),
                self.preset_active(PRESET_GDU),
                self.preset_active(PRESET_BLACKLIST),
            ],
        );
        switches.iter().all(|active| *active)
    }
}

/// Resultado de aplicar los cambios pendientes.
#[derive(Debug)]
pub struct ApplyPlan {
    pub removed: Vec<String>,
    pub updated: Vec<KnownDevice>,
    pub ignored_updates: Vec<(String, bool, Joystick, String)>,
    pub message: String,
}

/// Instala/elimina reglas según los cambios pendientes (corre en un hilo).
pub fn compute_apply_plan(
    host: &Host,
    store: &KnownDevices,
    pending: &Pending,
    connected: &[Joystick],
    hid: &[HidDevice],
) -> Result<ApplyPlan, String> {
        let mut install: FileMap = FileMap::new();
        let mut updated: Vec<KnownDevice> = Vec::new();
        let mut removed: Vec<String> = Vec::new();
        let mut trigger_add = false;

        for record in store.devices() {
            let Some(desired) = pending.known.get(&record.id) else {
                continue;
            };
            if *desired == record.active {
                continue;
            }
            if *desired {
                let spec = record.build_spec()?;
                if spec.filename.is_empty() {
                    return Err(tr!("No hay una regla guardada para activar."));
                }
                install.insert(spec.filename.clone(), spec.content.clone());
                updated.push(record.update_from_spec(&spec));
                trigger_add = trigger_add || spec.trigger == "add";
            } else if !record.filename.is_empty() {
                removed.push(record.filename.clone());
            }
        }

        for device in pending.unknown.values() {
            let spec = build_rule(device, RuleAction::Allow)?;
            if spec.filename.is_empty() {
                return Err(tr!("No hay una regla guardada para activar."));
            }
            install.insert(spec.filename.clone(), spec.content.clone());
            updated.push(KnownDevice::from_joystick(device, &spec));
            trigger_add = trigger_add || spec.trigger == "add";
        }

        let external = ExternalRules::new(None);
        for preset in presets() {
            let Some(desired) = pending.presets.get(&preset.id) else {
                continue;
            };
            if !*desired {
                removed.extend(preset_rule_names(&external, &preset));
                continue;
            }
            let mut archives = HashMap::new();
            if let Some(data) = external.archive_bytes(&preset) {
                archives.insert(preset.id.clone(), data);
            }
            let files = preset_files(std::slice::from_ref(&preset), Some(&archives))?;
            install.extend(files);
            trigger_add =
                trigger_add || presets_trigger(std::slice::from_ref(&preset)) == "add";
        }

        let mut hid_changes: Vec<HidBindingChange> = Vec::new();
        let mut ignored_updates: Vec<(String, bool, Joystick, String)> = Vec::new();
        let mut ignored_items: Vec<(String, bool)> = pending
            .ignored
            .iter()
            .map(|(key, value)| (key.clone(), *value))
            .collect();
        ignored_items.sort_by_key(|(_, ignored)| !*ignored);
        for (device_id, ignored) in ignored_items {
            let record = store.get(&device_id);
            let joystick = pending
                .ignored_joysticks
                .get(&device_id)
                .cloned()
                .or_else(|| record.as_ref().map(|record| record.to_joystick()));
            let Some(joystick) = joystick else {
                continue;
            };
            let hid_device = hid
                .iter()
                .find(|device| device.identifier == joystick.identifier());
            let mut driver = record
                .as_ref()
                .map(|record| record.hid_driver.clone())
                .unwrap_or_default();
            if driver.is_empty() {
                if let Some(hid_device) = hid_device {
                    driver = hid_device.driver.clone();
                }
            }
            if driver.is_empty() {
                driver = "hid-generic".to_string();
            }
            hid_changes.push(HidBindingChange {
                vendor_id: joystick.vendor_id.clone(),
                product_id: joystick.product_id.clone(),
                bound: !ignored,
                driver: driver.clone(),
            });
            ignored_updates.push((device_id, ignored, joystick, driver));
        }

        let ignored_ids: HashSet<String> = pending
            .ignored
            .iter()
            .filter(|(_, ignored)| **ignored)
            .map(|(id, _)| id.clone())
            .collect();
        let usb_rebinds = if ignored_ids.is_empty() {
            Vec::new()
        } else {
            usb_rebinds_for_compaction(&connected, &ignored_ids)
        };

        let mut message;
        if install.is_empty()
            && removed.is_empty()
            && hid_changes.is_empty()
            && usb_rebinds.is_empty()
        {
            message = tr!("No hay cambios para aplicar.");
        } else {
            apply_rule_changes(
                host,
                &install,
                &removed,
                &hid_changes,
                &usb_rebinds,
                if trigger_add { "add" } else { "change" },
            )?;
            message = tr!("Cambios aplicados.");
            if !usb_rebinds.is_empty() {
                message = tr!(
                    "Cambios aplicados. Los mandos se reconectaron para reasignar los nodos js."
                );
            }
        }
        let _ = &mut message;
        Ok(ApplyPlan {
            removed,
            updated,
            ignored_updates,
            message,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use udev_rule_generator_core::devices::make_joystick;

    fn saved(id: &str, active: bool) -> KnownDevice {
        KnownDevice {
            id: id.to_string(),
            name: "Pad".to_string(),
            vendor_id: "045e".to_string(),
            product_id: "0b12".to_string(),
            active,
            ..KnownDevice::default()
        }
    }

    fn ignorable_led() -> Joystick {
        let mut device = make_joystick("led", "LED Controller", "26ce", "01a2", "usb");
        device.js_devices = vec!["/dev/input/js2".to_string()];
        device
            .properties
            .insert("ID_INPUT".to_string(), "1".to_string());
        device
    }

    fn no_pending() -> (
        indexmap::IndexMap<String, bool>,
        indexmap::IndexMap<String, Joystick>,
        indexmap::IndexMap<String, bool>,
    ) {
        (
            indexmap::IndexMap::new(),
            indexmap::IndexMap::new(),
            indexmap::IndexMap::new(),
        )
    }

    #[test]
    fn master_is_off_when_an_ignored_switch_is_off() {
        let (known, unknown, ignored) = no_pending();
        let mut led = ignorable_led();
        led.properties
            .insert("ID_INPUT_JOYSTICK".to_string(), "0".to_string());
        let switches = collect_master_switches(
            &[saved("pad", true)],
            &[led],
            &known,
            &unknown,
            &ignored,
            [true, true, true],
        );
        assert!(switches.contains(&false));
        assert!(!switches.iter().all(|active| *active));
    }

    #[test]
    fn preset_rule_names_uses_stored_archive() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut external = ExternalRules::new(Some(directory.path().to_path_buf()));
        let preset = presets()
            .into_iter()
            .find(|preset| preset.id == PRESET_STEAM)
            .expect("preset");
        external
            .store(
                &preset,
                b"datos",
                &[
                    "71-steam-input.rules".to_string(),
                    "71-steam-vr.rules".to_string(),
                ],
                ".zip",
            )
            .expect("store");
        assert_eq!(
            preset_rule_names(&external, &preset),
            vec![
                "71-steam-input.rules".to_string(),
                "71-steam-vr.rules".to_string()
            ]
        );
    }

    #[test]
    fn preset_keys_match_core_ids() {
        let ids: std::collections::HashSet<String> = udev_rule_generator_core::presets::presets()
            .into_iter()
            .map(|preset| preset.id)
            .collect();
        for id in [PRESET_STEAM, PRESET_GDU, PRESET_BLACKLIST] {
            assert!(ids.contains(id), "id de preset desconocido: {id}");
        }
    }

    #[test]
    fn preset_pending_turns_off_a_visible_switch() {
        // El caso reportado: el maestro se apaga y una regla externa visible
        // en ON tiene que quedar en OFF aunque su flag "instalado" sea falso.
        assert_eq!(preset_pending(true, false, true), Some(false));
        assert_eq!(preset_pending(true, false, false), Some(false));
    }

    #[test]
    fn preset_pending_only_changes_what_differs() {
        assert_eq!(preset_pending(false, true, true), Some(true));
        assert_eq!(preset_pending(true, true, true), None);
        assert_eq!(preset_pending(false, false, true), None);
        assert_eq!(preset_pending(true, true, false), None);
        assert_eq!(preset_pending(false, true, false), None);
    }

    #[test]
    fn ignored_connected_device_follows_pending_on() {
        let led = ignorable_led();
        let mut pending = indexmap::IndexMap::new();
        pending.insert(device_identity(&led), true);
        let entries = ignored_entries(&[], &[led], &pending);
        assert_eq!(entries.len(), 1);
        assert!(entries[0].2, "el switch debe quedar en ON");
    }

    #[test]
    fn ignored_connected_device_defaults_off() {
        let led = ignorable_led();
        let entries = ignored_entries(&[], &[led], &indexmap::IndexMap::new());
        assert_eq!(entries.len(), 1);
        assert!(!entries[0].2);
    }

    #[test]
    fn master_is_on_when_every_switch_including_ignored_is_on() {
        let (known, unknown, ignored) = no_pending();
        let mut record = saved("led", true);
        record.ignorable = true;
        record.ignored = true;
        let switches = collect_master_switches(
            &[saved("pad", true), record],
            &[],
            &known,
            &unknown,
            &ignored,
            [true, true, true],
        );
        assert!(switches.iter().all(|active| *active));
    }

    #[test]
    fn master_toggle_on_keeps_uninstalled_pending_preset_on() {
        let mut state = State::new();
        state.pending.presets.insert(PRESET_GDU.to_string(), true);

        state.set_all_pending(true);

        assert!(state.preset_active(PRESET_STEAM));
        assert!(state.preset_active(PRESET_GDU));
        assert!(state.preset_active(PRESET_BLACKLIST));
        assert!(state.all_on());
    }

    #[test]
    fn master_toggle_off_clears_uninstalled_pending_preset() {
        let mut state = State::new();
        state.pending.presets.insert(PRESET_GDU.to_string(), true);

        state.set_all_pending(false);

        assert!(!state.preset_active(PRESET_STEAM));
        assert!(!state.preset_active(PRESET_GDU));
        assert!(!state.preset_active(PRESET_BLACKLIST));
        assert!(!state.has_pending());
        assert!(!state.all_on());
    }

    #[test]
    fn master_all_on_ignores_unavailable_steam_preset() {
        let mut state = State::new();
        state.uinput = false;

        state.set_all_pending(true);

        assert!(!state.preset_active(PRESET_STEAM));
        assert!(state.preset_active(PRESET_GDU));
        assert!(state.preset_active(PRESET_BLACKLIST));
        assert!(state.all_on());
    }
}
