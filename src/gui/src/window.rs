//! Ventana principal y gestor de dispositivos de la GUI.
//!
//! Port de `gui/window.py` y `gui/device_manager.py`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;

use crate::adw;
use crate::gdk;
use adw::prelude::*;

use udev_rule_generator_core::backup::{create_backup, import_backup};
use udev_rule_generator_core::devices::{detect_joysticks, detect_state, Joystick};
use udev_rule_generator_core::external::ExternalRules;
use udev_rule_generator_core::host::Host;
use udev_rule_generator_core::installed::{list_installed_rules, InstalledRule};
use udev_rule_generator_core::known::{KnownDevice, KnownDevices};
use udev_rule_generator_core::monitor::UdevMonitor;
use udev_rule_generator_core::power::{
    find_usb_power, read_usb_port_disabled, read_usb_power, scan_usb_power, set_usb_connection,
    usb_sysname_from_devpaths, UsbPowerDevice,
};
use udev_rule_generator_core::presets::{
    archive_matches_preset, discover_archive, matches_zip_name, preset_filenames, preset_files,
    presets, presets_trigger, Preset,
};
use udev_rule_generator_core::privileged::{
    apply_rule_changes, remove_rule_files, usb_rebinds_for_compaction, HidBindingChange,
};
use udev_rule_generator_core::rules::{build_rule, RuleAction};
use udev_rule_generator_core::steam::steam_running;
use udev_rule_generator_core::tr;
use udev_rule_generator_core::uinput::uinput_available;
use udev_rule_generator_core::userconfig::device_identity;
use udev_rule_generator_core::{
    FileMap, APP_NAME, GAME_DEVICES_URL, JOYSTICK_BLACKLIST_URL, STEAM_DEVICES_URL,
};

use crate::dialogs;
use crate::util::{alert, markup_escape, spawn_job};
use crate::{renderer, style};

const ICONS: &[(&str, &str)] = &[
    ("controller", "controller-symbolic"),
    ("joystick", "joystick-symbolic"),
    ("gamepad", "input-gaming-symbolic"),
    ("nintendo-switch", "nintendo-switch-symbolic"),
    ("playstation", "playstation-symbolic"),
    ("xbox", "xbox-symbolic"),
    ("steam", "steam-symbolic"),
    ("face-cool", "face-cool-symbolic"),
    ("dpad", "dpad-symbolic"),
];

const PRESET_STEAM: &str = "steam-devices";
const PRESET_GDU: &str = "game-devices-udev";
const PRESET_BLACKLIST: &str = "joystick-blacklist";

const COLORS: &[&str] = &[
    "red", "green", "yellow", "blue", "magenta", "cyan", "orange", "pink", "gray", "white",
];

fn icon_name(icon_id: &str) -> String {
    ICONS
        .iter()
        .find(|(id, _)| *id == icon_id)
        .map(|(_, name)| (*name).to_string())
        .unwrap_or_else(|| "input-gaming-symbolic".to_string())
}

fn normalize_color(color_id: &str) -> String {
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

#[derive(Default)]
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
    pub hid: Vec<udev_rule_generator_core::devices::HidDevice>,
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
}

impl State {
    fn new() -> State {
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
        }
    }

    fn has_pending(&self) -> bool {
        !self.pending.known.is_empty()
            || !self.pending.unknown.is_empty()
            || !self.pending.ignored.is_empty()
            || !self.pending.presets.is_empty()
    }
}

pub struct Ui {
    pub app: adw::Application,
    pub window: adw::ApplicationWindow,
    pub toast: adw::ToastOverlay,
    pub devices_group: adw::PreferencesGroup,
    pub ignored_group: adw::PreferencesGroup,
    pub external_group: adw::PreferencesGroup,
    pub steam_row: adw::ActionRow,
    pub gdu_row: adw::ActionRow,
    pub blacklist_row: adw::ActionRow,
    pub steam_toggle: gtk::Switch,
    pub gdu_toggle: gtk::Switch,
    pub blacklist_toggle: gtk::Switch,
    pub steam_subtitle: RefCell<String>,
    pub gdu_subtitle: RefCell<String>,
    pub blacklist_subtitle: RefCell<String>,
    pub apply_bar: gtk::Box,
    pub apply_label: gtk::Label,
    pub apply_button: gtk::Button,
    pub spinner: gtk::Spinner,
    pub master_switch: gtk::Switch,
    pub state: RefCell<State>,
    pub external: RefCell<ExternalRules>,
    pub monitor: RefCell<Option<UdevMonitor>>,
    pub monitor_dirty: Arc<AtomicBool>,
    pub closing: Cell<bool>,
    pub busy: Cell<bool>,
    pub updating: Cell<bool>,
    pub generation: Cell<u64>,
    pub detecting: Cell<bool>,
    pub file_dialog_open: Cell<bool>,
    pub hidden_dialog: RefCell<Option<adw::Window>>,
    pub installed_dialog: RefCell<Option<adw::Window>>,
    pub test_dialog: RefCell<Option<adw::Window>>,
    pub emoji_dialog: RefCell<Option<adw::Window>>,
    pub device_test: RefCell<Option<adw::Window>>,
    pub device_rows: RefCell<Vec<adw::ActionRow>>,
    pub ignored_rows: RefCell<Vec<adw::ActionRow>>,
}

/// Nombres finales de las reglas de un preset: primero los archivos retenidos
/// por el usuario y, si no hay, los del ZIP incluido en la aplicación.
fn preset_rule_names(external: &ExternalRules, preset: &Preset) -> Vec<String> {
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

fn preset_by_id(id: &str) -> Preset {
    presets()
        .into_iter()
        .find(|preset| preset.id == id)
        .unwrap_or_default()
}

fn link_markup(url: &str) -> String {
    let escaped = markup_escape(url);
    format!("<a href=\"{escaped}\">{escaped}</a>")
}

/// Filas de la sección Ignorados y su estado deseado (ON = deshabilitado).
fn ignored_entries(
    records: &[KnownDevice],
    connected: &[Joystick],
    pending_ignored: &indexmap::IndexMap<String, bool>,
) -> Vec<(Joystick, Option<KnownDevice>, bool)> {
    let ignored_ids: std::collections::HashSet<String> = connected
        .iter()
        .filter(|device| device.is_ignorable())
        .map(device_identity)
        .collect();
    let mut items: Vec<(Joystick, Option<KnownDevice>, bool)> = Vec::new();
    let known_ids: std::collections::HashSet<String> = records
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

impl Ui {
    pub fn new(app: adw::Application) -> Rc<Ui> {
        let window = adw::ApplicationWindow::builder()
            .application(&app)
            .title(tr!(APP_NAME))
            .default_width(780)
            .default_height(760)
            .build();

        let devices_group = adw::PreferencesGroup::new();
        let ignored_group = adw::PreferencesGroup::new();
        let external_group = adw::PreferencesGroup::new();
        let steam_row = adw::ActionRow::new();
        let gdu_row = adw::ActionRow::new();
        let blacklist_row = adw::ActionRow::new();
        let steam_toggle = gtk::Switch::new();
        let gdu_toggle = gtk::Switch::new();
        let blacklist_toggle = gtk::Switch::new();
        let apply_bar = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let apply_label = gtk::Label::new(None);
        let apply_button = gtk::Button::with_label(&tr!("Aplicar cambios"));
        let spinner = gtk::Spinner::new();
        let master_switch = gtk::Switch::new();
        let toast = adw::ToastOverlay::new();

        let ui = Rc::new(Ui {
            app,
            window,
            toast,
            devices_group,
            ignored_group,
            external_group,
            steam_row,
            gdu_row,
            blacklist_row,
            steam_toggle,
            gdu_toggle,
            blacklist_toggle,
            steam_subtitle: RefCell::new(String::new()),
            gdu_subtitle: RefCell::new(String::new()),
            blacklist_subtitle: RefCell::new(String::new()),
            apply_bar,
            apply_label,
            apply_button,
            spinner,
            master_switch,
            state: RefCell::new(State::new()),
            external: RefCell::new(ExternalRules::new(None)),
            monitor: RefCell::new(None),
            monitor_dirty: Arc::new(AtomicBool::new(false)),
            closing: Cell::new(false),
            busy: Cell::new(false),
            updating: Cell::new(false),
            generation: Cell::new(0),
            detecting: Cell::new(false),
            file_dialog_open: Cell::new(false),
            hidden_dialog: RefCell::new(None),
            installed_dialog: RefCell::new(None),
            test_dialog: RefCell::new(None),
            emoji_dialog: RefCell::new(None),
            device_test: RefCell::new(None),
            device_rows: RefCell::new(Vec::new()),
            ignored_rows: RefCell::new(Vec::new()),
        });
        ui.build_ui();
        ui
    }

    fn build_ui(self: &Rc<Ui>) {
        let toolbar = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        let title = adw::WindowTitle::new(&tr!(APP_NAME), "");
        header.set_title_widget(Some(&title));

        let menu = gio::Menu::new();
        menu.append(Some(&tr!("Exportar")), Some("app.export"));
        menu.append(Some(&tr!("Importar")), Some("app.import"));
        menu.append(Some(&tr!("Dispositivos ocultos")), Some("app.hidden"));
        menu.append(Some(&tr!("Test de reglas")), Some("app.test"));
        if crate::test_mode_enabled() {
            menu.append(Some(&tr!("Ver emoji")), Some("app.emoji"));
        }
        menu.append(Some(&tr!("Acerca de")), Some("app.about"));
        menu.append(Some(&tr!("Eliminar todos los datos")), Some("app.clear"));
        let menu_button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text(tr!("Menú principal"))
            .menu_model(&menu)
            .build();
        menu_button.add_css_class("flat");
        header.pack_end(&menu_button);
        toolbar.add_top_bar(&header);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
        content.set_margin_top(18);
        content.set_margin_bottom(24);
        content.set_margin_start(18);
        content.set_margin_end(18);

        // --- Gestionar dispositivos ---
        self.devices_group.set_title(&tr!("Gestionar dispositivos"));
        self.devices_group.set_description(Some(&tr!(
            "Activá o desactivá las reglas guardadas.  Los mandos conectados llevan una etiqueta verde."
        )));
        self.master_switch.set_valign(gtk::Align::Center);
        self.master_switch
            .set_tooltip_text(Some(&tr!("Poner todos los interruptores en ON o en OFF")));
        // Alinear el interruptor maestro con el borde derecho de los de las filas.
        self.master_switch.set_margin_end(14);
        self.master_switch.set_sensitive(false);
        self.master_switch.set_visible(false);
        self.devices_group
            .set_header_suffix(Some(&self.master_switch));
        content.append(&self.devices_group);

        // --- Ignorados ---
        self.ignored_group.set_title(&tr!("Ignorados"));
        self.ignored_group.set_description(Some(&tr!(
            "Dispositivos que el kernel expone como joystick pero udev no reconoce como tales. Prendé su interruptor para deshabilitarlos y liberar el nodo js."
        )));
        self.ignored_group.set_visible(false);
        content.append(&self.ignored_group);

        // --- Reglas externas ---
        self.external_group.set_title(&tr!("Reglas externas"));
        self.external_group.set_description(Some(&tr!(
            "Reglas de terceros para mejorar mandos en Steam/SteamVR u ocultar falsos joysticks. Usá el interruptor para las incluidas o la carpeta para tu propio ZIP/TAR.GZ."
        )));
        *self.steam_subtitle.borrow_mut() = tr!(
            "Añade las reglas udev de Valve para usar Steam Input y SteamVR. · {url} (MIT)",
            "url" => link_markup(STEAM_DEVICES_URL)
        );
        *self.gdu_subtitle.borrow_mut() = tr!(
            "Añade las reglas udev del repositorio de Fabian Bornschein fabiscafe/game-devices-udev (MIT) · {url}",
            "url" => link_markup(GAME_DEVICES_URL)
        );
        *self.blacklist_subtitle.borrow_mut() = tr!(
            "Evita que teclados, ratones, tabletas y controladores de LED que el kernel expone como joysticks aparezcan como mandos. Dominio público · {url}",
            "url" => link_markup(JOYSTICK_BLACKLIST_URL)
        );
        self.setup_preset_row(
            &self.steam_row,
            &self.steam_toggle,
            PRESET_STEAM,
            &self.steam_subtitle.borrow(),
        );
        self.setup_preset_row(
            &self.gdu_row,
            &self.gdu_toggle,
            PRESET_GDU,
            &self.gdu_subtitle.borrow(),
        );
        self.setup_preset_row(
            &self.blacklist_row,
            &self.blacklist_toggle,
            PRESET_BLACKLIST,
            &self.blacklist_subtitle.borrow(),
        );
        content.append(&self.external_group);

        let clamp = adw::Clamp::builder()
            .maximum_size(720)
            .tightening_threshold(600)
            .hexpand(true)
            .child(&content)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .vexpand(true)
            .hexpand(true)
            .build();
        self.toast.set_child(Some(&scroller));
        toolbar.set_content(Some(&self.toast));
        self.window.set_content(Some(&toolbar));

        // --- Barra de cambios pendientes ---
        self.apply_bar.set_margin_top(10);
        self.apply_bar.set_margin_bottom(10);
        self.apply_bar.set_margin_start(14);
        self.apply_bar.set_margin_end(14);
        self.apply_label.set_xalign(0.0);
        self.apply_label.set_hexpand(true);
        self.apply_label.add_css_class("dim-label");
        self.spinner.set_visible(false);
        self.apply_button.add_css_class("suggested-action");
        self.apply_button.set_sensitive(false);
        self.apply_bar.append(&self.apply_label);
        self.apply_bar.append(&self.spinner);
        self.apply_bar.append(&self.apply_button);
        self.apply_bar.set_visible(false);
        toolbar.add_bottom_bar(&self.apply_bar);

        // --- Señales ---
        {
            let ui = Rc::clone(self);
            self.apply_button.connect_clicked(move |_| {
                apply_pending(&ui);
            });
        }
        {
            let ui = Rc::clone(self);
            self.master_switch.connect_active_notify(move |switch| {
                debug_log(&format!(
                    "master notify active={} updating={}",
                    switch.is_active(),
                    ui.updating.get()
                ));
                if ui.updating.get() {
                    return;
                }
                let active = switch.is_active();
                set_all_pending(&ui, active);
            });
        }
        {
            let ui = Rc::clone(self);
            self.steam_toggle.connect_active_notify(move |row| {
                debug_log(&format!(
                    "preset steam-devices notify active={} updating={}",
                    row.is_active(),
                    ui.updating.get()
                ));
                if ui.updating.get() {
                    return;
                }
                ui.state
                    .borrow_mut()
                    .pending
                    .presets
                    .insert(PRESET_STEAM.into(), row.is_active());
                update_pending_ui(&ui);
            });
        }
        {
            let ui = Rc::clone(self);
            self.gdu_toggle.connect_active_notify(move |row| {
                debug_log(&format!(
                    "preset game-devices-udev notify active={} updating={}",
                    row.is_active(),
                    ui.updating.get()
                ));
                if ui.updating.get() {
                    return;
                }
                ui.state
                    .borrow_mut()
                    .pending
                    .presets
                    .insert(PRESET_GDU.into(), row.is_active());
                update_pending_ui(&ui);
            });
        }
        {
            let ui = Rc::clone(self);
            self.blacklist_toggle.connect_active_notify(move |row| {
                debug_log(&format!(
                    "preset joystick-blacklist notify active={} updating={}",
                    row.is_active(),
                    ui.updating.get()
                ));
                if ui.updating.get() {
                    return;
                }
                ui.state
                    .borrow_mut()
                    .pending
                    .presets
                    .insert(PRESET_BLACKLIST.into(), row.is_active());
                update_pending_ui(&ui);
            });
        }
        {
            let ui = Rc::clone(self);
            self.window.connect_close_request(move |_| {
                ui.shutdown();
                glib::Propagation::Proceed
            });
        }
        {
            let ui = Rc::clone(self);
            let controller = gtk::EventControllerKey::new();
            controller.connect_key_pressed(move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    ui.window.close();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            self.window.add_controller(controller);
        }
    }

    fn setup_preset_row(
        self: &Rc<Ui>,
        row: &adw::ActionRow,
        toggle: &gtk::Switch,
        preset_id: &str,
        subtitle: &str,
    ) {
        let title = preset_by_id(preset_id).title;
        row.set_title(if title.is_empty() { preset_id } else { &title });
        row.set_subtitle(subtitle);
        row.set_use_markup(true);
        row.set_activatable(true);
        row.add_css_class("device-card");
        let folder = gtk::Button::builder()
            .icon_name("folder-open-symbolic")
            .tooltip_text(tr!("Elegir un ZIP o TAR.GZ de reglas"))
            .valign(gtk::Align::Center)
            .build();
        folder.add_css_class("flat");
        folder.add_css_class("preset-zip-button");
        {
            let ui = Rc::clone(self);
            let preset_id = preset_id.to_string();
            folder.connect_clicked(move |_| {
                choose_preset_zip(&ui, &preset_id);
            });
        }
        row.add_suffix(&folder);
        // El interruptor va siempre al final para que todos queden alineados.
        toggle.set_valign(gtk::Align::Center);
        toggle.set_active(false);
        row.add_suffix(toggle);
        let toggle_clone = toggle.clone();
        row.connect_activated(move |_| {
            toggle_clone.set_active(!toggle_clone.is_active());
        });
        self.external_group.add(row);
    }

    pub fn toast(&self, message: &str) {
        let toast = adw::Toast::new(&markup_escape(message));
        toast.set_timeout(5);
        self.toast.add_toast(toast);
    }

    pub fn refresh(self: &Rc<Ui>, silent: bool, notify: bool) {
        if self.closing.get() || (!silent && self.detecting.get()) {
            return;
        }
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.detecting.set(true);
        let host = host();
        spawn_job(
            move || {
                let detection = detect_state(&host);
                let steam = steam_running(&host);
                (detection, steam)
            },
            {
                let ui = Rc::clone(self);
                move |(detection, steam): (udev_rule_generator_core::devices::Detection, bool)| {
                    ui.detecting.set(false);
                    if ui.closing.get() || generation != ui.generation.get() {
                        return;
                    }
                    let previous: Vec<Joystick> = ui.state.borrow().connected.clone();
                    let previous_keys: Vec<String> =
                        previous.iter().map(|device| device.key.clone()).collect();
                    let new_keys: Vec<String> = detection
                        .joysticks
                        .iter()
                        .map(|device| device.key.clone())
                        .collect();
                    let added: Vec<Joystick> = detection
                        .joysticks
                        .iter()
                        .filter(|device| !previous_keys.contains(&device.key))
                        .cloned()
                        .collect();
                    let removed: Vec<Joystick> = previous
                        .into_iter()
                        .filter(|device| !new_keys.contains(&device.key))
                        .collect();
                    let first = ui.state.borrow().first_detection;
                    let fingerprint = detection_fingerprint(&detection);
                    let changed = {
                        let mut state = ui.state.borrow_mut();
                        let changed = state.fingerprint != fingerprint;
                        state.fingerprint = fingerprint;
                        state.connected = detection.joysticks.clone();
                        state.hid = detection.hid_devices.clone();
                        state.usb = detection.usb_devices.clone();
                        state.first_detection = false;
                        changed
                    };
                    if changed {
                        ui.reload();
                    }
                    if notify && !first && !steam {
                        for device in added {
                            notify_device(&ui, &device, true);
                        }
                        for device in removed {
                            notify_device(&ui, &device, false);
                        }
                    }
                    ui.refresh_metadata();
                }
            },
        );
    }

    pub fn refresh_metadata(self: &Rc<Ui>) {
        if self.closing.get() {
            return;
        }
        let host = host();
        spawn_job(
            move || {
                let rules = list_installed_rules(&host);
                let available = uinput_available(&host);
                (rules, available)
            },
            {
                let ui = Rc::clone(self);
                move |(rules, available): (Vec<InstalledRule>, bool)| {
                    if ui.closing.get() {
                        return;
                    }
                    debug_log(&format!(
                        "refresh_metadata rules={}",
                        rules
                            .iter()
                            .map(|rule| rule.filename.as_str())
                            .collect::<Vec<_>>()
                            .join(",")
                    ));
                    {
                        let mut state = ui.state.borrow_mut();
                        state.uinput = available;
                        state.installed = rules.clone();
                        state.store.reconcile(&rules);
                    }
                    ui.update_preset_switches(&rules);
                    ui.update_uinput();
                    ui.reload();
                }
            },
        );
    }

    fn update_uinput(self: &Rc<Ui>) {
        let available = self.state.borrow().uinput;
        if available {
            self.steam_row.remove_css_class("uinput-error");
            self.steam_row.set_subtitle(&self.steam_subtitle.borrow());
        } else {
            self.steam_row.add_css_class("uinput-error");
            self.steam_row.set_subtitle(&tr!(
                "uinput no está activo. Para habilitar estas reglas udev, activá el módulo uinput en tu sistema operativo."
            ));
        }
        self.steam_toggle
            .set_sensitive(!self.busy.get() && available);
    }

    fn preset_names(&self, preset: &Preset) -> Vec<String> {
        preset_rule_names(&self.external.borrow(), preset)
    }

    fn update_preset_switches(self: &Rc<Ui>, rules: &[InstalledRule]) {
        let installed: std::collections::HashSet<String> = rules
            .iter()
            .filter(|rule| rule.kind == "preset")
            .map(|rule| rule.filename.clone())
            .collect();
        let mut state = self.state.borrow_mut();
        let mut counts = HashMap::new();
        let mut flags = Vec::new();
        for preset in presets() {
            drop(state);
            let names = self.preset_names(&preset);
            state = self.state.borrow_mut();
            let total = names.len();
            let count = names
                .iter()
                .filter(|name| installed.contains(*name))
                .count();
            let complete = total > 0 && count == total;
            counts.insert(preset.id.clone(), (count, total));
            flags.push((preset.id.clone(), complete));
        }
        state.preset_counts = counts;
        for (id, complete) in flags {
            let pending = state.pending.presets.get(&id).copied();
            match id.as_str() {
                PRESET_STEAM => state.steam_installed = complete,
                PRESET_GDU => state.gdu_installed = complete,
                _ => state.blacklist_installed = complete,
            }
            let active = pending.unwrap_or(complete);
            let row = match id.as_str() {
                PRESET_STEAM => self.steam_row.clone(),
                PRESET_GDU => self.gdu_row.clone(),
                _ => self.blacklist_row.clone(),
            };
            let toggle = match id.as_str() {
                PRESET_STEAM => self.steam_toggle.clone(),
                PRESET_GDU => self.gdu_toggle.clone(),
                _ => self.blacklist_toggle.clone(),
            };
            let before = toggle.is_active();
            self.updating.set(true);
            toggle.set_active(active);
            self.updating.set(false);
            debug_log(&format!(
                "update_preset_switches {id}: pending={pending:?} complete={complete} before={before} after={}",
                toggle.is_active()
            ));
            let (count, total) = state.preset_counts.get(&id).copied().unwrap_or((0, 0));
            let text = if total == 1 {
                tr!(
                    "{count} de {total} archivo instalado",
                    "count" => count,
                    "total" => total
                )
            } else {
                tr!(
                    "{count} de {total} archivos instalados",
                    "count" => count,
                    "total" => total
                )
            };
            let mut tooltip = vec![text];
            if id == PRESET_STEAM && !state.uinput {
                tooltip.push(tr!("Requiere el módulo uinput del kernel."));
            }
            row.set_tooltip_text(Some(&tooltip.join("\n")));
            toggle.set_sensitive(!self.busy.get() && (id != PRESET_STEAM || state.uinput));
        }
        drop(state);
        update_pending_ui(self);
    }

    pub fn reload(self: &Rc<Ui>) {
        let previous: Vec<adw::ActionRow> = self.device_rows.borrow_mut().drain(..).collect();
        for row in previous {
            self.devices_group.remove(&row);
        }
        let previous: Vec<adw::ActionRow> = self.ignored_rows.borrow_mut().drain(..).collect();
        for row in previous {
            self.ignored_group.remove(&row);
        }

        let (records, connected, pending, hid) = {
            let state = self.state.borrow();
            (
                state.store.devices(),
                state.connected.clone(),
                PendingSnapshot {
                    known: state.pending.known.clone(),
                    unknown: state.pending.unknown.clone(),
                    ignored: state.pending.ignored.clone(),
                },
                state.hid.clone(),
            )
        };
        let ignored_ids: std::collections::HashSet<String> = connected
            .iter()
            .filter(|device| device.is_ignorable())
            .map(device_identity)
            .collect();
        let mut connected_by_id: HashMap<String, Joystick> = HashMap::new();
        for device in &connected {
            connected_by_id.insert(device_identity(device), device.clone());
        }
        let mut shown: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut entries = 0usize;
        for record in records {
            if record.action != "allow" || record.hidden {
                continue;
            }
            if record.ignorable || ignored_ids.contains(&record.id) {
                continue;
            }
            if !has_hardware_id(&record.vendor_id, &record.product_id) {
                continue;
            }
            let device = connected_by_id.get(&record.id).cloned();
            shown.insert(record.id.clone());
            entries += 1;
            let row = self.known_row(&record, device.as_ref(), &pending, &hid);
            self.devices_group.add(&row);
            self.device_rows.borrow_mut().push(row);
        }
        for device in &connected {
            let identity = device_identity(device);
            if shown.contains(&identity) || device.is_ignorable() {
                continue;
            }
            if !has_hardware_id(&device.vendor_id, &device.product_id) {
                continue;
            }
            entries += 1;
            let row = self.unknown_row(device, &pending);
            self.devices_group.add(&row);
            self.device_rows.borrow_mut().push(row);
        }
        if entries == 0 {
            let row = adw::ActionRow::builder()
                .title(tr!("No hay dispositivos guardados"))
                .subtitle(tr!("Conectá un mando para crear su primera regla."))
                .build();
            row.set_activatable(false);
            row.add_css_class("device-card");
            self.devices_group.add(&row);
            self.device_rows.borrow_mut().push(row);
        }
        self.master_switch.set_visible(true);
        self.rebuild_ignored(&pending);
        update_pending_ui(self);
    }

    fn rebuild_ignored(self: &Rc<Ui>, pending: &PendingSnapshot) {
        let (records, connected) = {
            let state = self.state.borrow();
            (state.store.devices(), state.connected.clone())
        };
        let items = ignored_entries(&records, &connected, &pending.ignored);
        if items.is_empty() {
            self.ignored_group.set_visible(false);
            return;
        }
        self.ignored_group.set_visible(true);
        for (device, record, ignored) in items {
            let identity = device_identity(&device);
            let subtitle = format!(
                "{} · {} · {}",
                device.bus_label(),
                device.identifier(),
                if ignored {
                    tr!("Deshabilitado")
                } else {
                    tr!("Habilitado")
                }
            );
            let row = adw::ActionRow::builder()
                .title(markup_escape(&device.display_name()))
                .subtitle(markup_escape(&subtitle))
                .build();
            row.set_activatable(false);
            row.add_css_class("device-card");
            if ignored {
                row.add_css_class("ignored-disabled");
                let badge = gtk::Label::new(Some(&tr!("Ignorado")));
                badge.add_css_class("device-badge");
                badge.add_css_class("device-badge-disabled");
                badge.set_valign(gtk::Align::Center);
                badge.set_tooltip_text(Some(&tr!(
                    "El driver HID está desvinculado y el nodo js está liberado."
                )));
                row.add_suffix(&badge);
            }
            let switch = gtk::Switch::new();
            switch.set_valign(gtk::Align::Center);
            switch.set_active(ignored);
            let switch_tooltip = if ignored {
                tr!("Volver a habilitar y recuperar el nodo js")
            } else {
                tr!("Deshabilitar y liberar el nodo js")
            };
            switch.set_tooltip_text(Some(&switch_tooltip));
            {
                let ui = Rc::clone(self);
                let identity = identity.clone();
                let device = device.clone();
                switch.connect_active_notify(move |switch| {
                    if ui.updating.get() {
                        return;
                    }
                    let mut state = ui.state.borrow_mut();
                    state
                        .pending
                        .ignored
                        .insert(identity.clone(), switch.is_active());
                    state
                        .pending
                        .ignored_joysticks
                        .insert(identity.clone(), device.clone());
                    drop(state);
                    update_pending_ui(&ui);
                });
            }
            row.add_suffix(&switch);
            let _ = record;
            self.ignored_group.add(&row);
            self.ignored_rows.borrow_mut().push(row);
        }
    }

    fn known_row(
        self: &Rc<Ui>,
        record: &KnownDevice,
        connected: Option<&Joystick>,
        pending: &PendingSnapshot,
        hid: &[udev_rule_generator_core::devices::HidDevice],
    ) -> adw::ActionRow {
        let _ = hid;
        let alias = self.state.borrow().store.alias_for(&record.id);
        let title = if alias.is_empty() {
            record.name.clone()
        } else {
            alias.clone()
        };
        let status = if connected.is_some() {
            tr!("Conectado")
        } else {
            tr!("Guardado · desconectado")
        };
        let rule_state = if record.active {
            tr!("Habilitada")
        } else {
            tr!("Deshabilitada")
        };
        let subtitle = format!(
            "{} · {} · {} · {}",
            record.bus_label(),
            record.identifier(),
            status,
            rule_state
        );
        let row = adw::ActionRow::builder()
            .title(markup_escape(&title))
            .subtitle(markup_escape(&subtitle))
            .build();
        row.set_activatable(false);
        row.add_css_class("device-card");

        row.add_prefix(&self.icon_button(&record.id));
        let alias_active = self.add_alias_control(&row, &record.id, &record.name);
        self.add_connection_control(&row, &record.id, connected, Some(record));

        let hide = gtk::Button::builder()
            .icon_name("view-conceal-symbolic")
            .tooltip_text(tr!("Ocultar este dispositivo"))
            .valign(gtk::Align::Center)
            .build();
        hide.add_css_class("flat");
        {
            let ui = Rc::clone(self);
            let record = record.clone();
            hide.connect_clicked(move |_| {
                confirm_hide(&ui, &record);
            });
        }
        row.add_suffix(&hide);
        add_hover_button(&row, &hide, 1.0);

        if let Some(device) = connected {
            let label = if device.js_devices.is_empty() {
                tr!("Conectado")
            } else {
                format!("{} · {}", tr!("Conectado"), js_nodes_label(device))
            };
            let badge = gtk::Label::new(Some(&label));
            badge.add_css_class("device-badge");
            badge.add_css_class("device-badge-connected");
            badge.set_valign(gtk::Align::Center);
            row.add_suffix(&badge);
        }

        let switch = gtk::Switch::new();
        switch.set_valign(gtk::Align::Center);
        switch.set_active(
            pending
                .known
                .get(&record.id)
                .copied()
                .unwrap_or(record.active),
        );
        {
            let ui = Rc::clone(self);
            let identity = record.id.clone();
            switch.connect_active_notify(move |switch| {
                if ui.updating.get() {
                    return;
                }
                let mut state = ui.state.borrow_mut();
                state
                    .pending
                    .known
                    .insert(identity.clone(), switch.is_active());
                state.pending.unknown.shift_remove(&identity);
                drop(state);
                update_pending_ui(&ui);
            });
        }
        {
            let switch_clone = switch.clone();
            let alias_active = Rc::clone(&alias_active);
            row.connect_activated(move |_| {
                if alias_active.get() {
                    return;
                }
                switch_clone.set_active(!switch_clone.is_active());
            });
        }
        row.add_suffix(&switch);
        row
    }

    fn unknown_row(self: &Rc<Ui>, device: &Joystick, pending: &PendingSnapshot) -> adw::ActionRow {
        let identity = device_identity(device);
        let subtitle = format!(
            "{} · {} · {}",
            device.bus_label(),
            device.identifier(),
            tr!("Conectado · sin regla guardada")
        );
        let row = adw::ActionRow::builder()
            .title(markup_escape(&device.display_name()))
            .subtitle(markup_escape(&subtitle))
            .build();
        row.set_activatable(false);
        row.add_css_class("device-card");
        row.add_prefix(&self.icon_button(&identity));
        let alias_active = self.add_alias_control(&row, &identity, &device.display_name());
        self.add_connection_control(&row, &identity, Some(device), None);

        let badge = gtk::Label::new(Some(&tr!("Conectado")));
        badge.add_css_class("device-badge");
        badge.add_css_class("device-badge-connected");
        badge.set_valign(gtk::Align::Center);
        row.add_suffix(&badge);

        let switch = gtk::Switch::new();
        switch.set_valign(gtk::Align::Center);
        switch.set_active(pending.unknown.contains_key(&identity));
        {
            let ui = Rc::clone(self);
            let identity = identity.clone();
            let device = device.clone();
            switch.connect_active_notify(move |switch| {
                if ui.updating.get() {
                    return;
                }
                let mut state = ui.state.borrow_mut();
                if switch.is_active() {
                    state
                        .pending
                        .unknown
                        .insert(identity.clone(), device.clone());
                    state.pending.known.insert(identity.clone(), true);
                } else {
                    state.pending.unknown.shift_remove(&identity);
                    state.pending.known.shift_remove(&identity);
                }
                drop(state);
                update_pending_ui(&ui);
            });
        }
        {
            let switch_clone = switch.clone();
            let alias_active = Rc::clone(&alias_active);
            row.connect_activated(move |_| {
                if alias_active.get() {
                    return;
                }
                switch_clone.set_active(!switch_clone.is_active());
            });
        }
        row.add_suffix(&switch);
        row
    }

    fn icon_button(self: &Rc<Ui>, device_id: &str) -> gtk::MenuButton {
        let (icon_id, color_id) = {
            let state = self.state.borrow();
            (
                state.store.icon_for(device_id),
                normalize_color(&state.store.color_for(device_id)),
            )
        };
        let button = gtk::MenuButton::new();
        button.add_css_class("flat");
        button.add_css_class("device-icon-button");
        button.set_valign(gtk::Align::Center);
        button.set_size_request(36, 36);
        button.set_has_frame(false);
        button.set_tooltip_text(Some(&tr!("Elegir icono")));
        let icon_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        icon_box.set_size_request(34, 34);
        icon_box.set_valign(gtk::Align::Center);
        icon_box.add_css_class("device-icon-color");
        icon_box.add_css_class(&format!("device-color-{color_id}"));
        let image = gtk::Image::from_icon_name(&icon_name(&icon_id));
        image.set_pixel_size(18);
        image.set_halign(gtk::Align::Center);
        image.set_valign(gtk::Align::Center);
        image.set_hexpand(true);
        image.set_vexpand(true);
        icon_box.append(&image);
        button.set_child(Some(&icon_box));

        let popover = gtk::Popover::new();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        content.set_margin_top(8);
        content.set_margin_bottom(8);
        content.set_margin_start(8);
        content.set_margin_end(8);
        let icon_grid = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(5)
            .max_children_per_line(5)
            .build();
        for (choice_id, choice_icon) in ICONS {
            let cell = gtk::Button::builder()
                .icon_name(*choice_icon)
                .tooltip_text(*choice_id)
                .build();
            cell.add_css_class("flat");
            if *choice_id == icon_id {
                cell.add_css_class("device-icon-selected");
            }
            {
                let ui = Rc::clone(self);
                let device_id = device_id.to_string();
                let choice_id = (*choice_id).to_string();
                cell.connect_clicked(move |_| {
                    let mut state = ui.state.borrow_mut();
                    let _ = state.store.set_icon(&device_id, &choice_id);
                    drop(state);
                    ui.reload();
                });
            }
            icon_grid.append(&cell);
        }
        content.append(&icon_grid);
        let color_grid = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(5)
            .max_children_per_line(5)
            .build();
        for choice in COLORS {
            let cell = gtk::Button::new();
            cell.add_css_class("device-color-swatch");
            cell.add_css_class(&format!("device-color-{choice}"));
            cell.set_tooltip_text(Some(choice));
            if *choice == color_id {
                cell.add_css_class("device-color-selected");
            }
            {
                let ui = Rc::clone(self);
                let device_id = device_id.to_string();
                let choice = (*choice).to_string();
                let icon_box = icon_box.clone();
                cell.connect_clicked(move |_| {
                    let mut state = ui.state.borrow_mut();
                    let _ = state.store.set_color(&device_id, &choice);
                    drop(state);
                    for color in COLORS {
                        icon_box.remove_css_class(&format!("device-color-{color}"));
                    }
                    icon_box.add_css_class(&format!("device-color-{choice}"));
                    ui.reload();
                });
            }
            color_grid.append(&cell);
        }
        content.append(&color_grid);
        popover.set_child(Some(&content));
        button.set_popover(Some(&popover));
        button
    }

    fn add_alias_control(
        self: &Rc<Ui>,
        row: &adw::ActionRow,
        device_id: &str,
        name: &str,
    ) -> Rc<Cell<bool>> {
        let alias_active = Rc::new(Cell::new(false));
        let button = gtk::Button::builder()
            .icon_name("document-edit-symbolic")
            .tooltip_text(tr!("Editar alias"))
            .valign(gtk::Align::Center)
            .build();
        button.add_css_class("flat");
        {
            let ui = Rc::clone(self);
            let device_id = device_id.to_string();
            let name = name.to_string();
            let alias_active = Rc::clone(&alias_active);
            button.connect_clicked(move |_| {
                alias_active.set(true);
                edit_alias(&ui, &device_id, &name, Rc::clone(&alias_active));
            });
        }
        row.add_suffix(&button);
        add_hover_button(row, &button, 0.55);
        alias_active
    }

    fn add_connection_control(
        self: &Rc<Ui>,
        row: &adw::ActionRow,
        device_id: &str,
        connected: Option<&Joystick>,
        record: Option<&KnownDevice>,
    ) {
        let (vendor_id, product_id, serial, usb_path) = if let Some(device) = connected {
            (
                device.vendor_id.clone(),
                device.product_id.clone(),
                device.serial.clone(),
                usb_sysname_from_devpaths(&device.devpaths),
            )
        } else if let Some(record) = record {
            (
                record.vendor_id.clone(),
                record.product_id.clone(),
                record.serial.clone(),
                record.usb_path.clone(),
            )
        } else {
            return;
        };
        let (found, disabled) = {
            let state = self.state.borrow();
            let usb = find_usb_power(
                &state.usb,
                &vendor_id,
                &product_id,
                &serial,
                &usb_path,
                true,
            );
            let disabled = if record.is_some() {
                read_usb_port_disabled(&host(), &usb_path, "/sys/bus/usb/devices")
            } else {
                None
            };
            (usb, disabled)
        };
        let Some(usb) = found else {
            return;
        };
        let button = gtk::Button::builder()
            .icon_name(if usb.authorized {
                "system-shutdown-symbolic"
            } else {
                "system-reboot-symbolic"
            })
            .tooltip_text(if usb.authorized {
                tr!("Desconectar este dispositivo")
            } else {
                tr!("Conectar este dispositivo")
            })
            .valign(gtk::Align::Center)
            .build();
        button.add_css_class("flat");
        let _ = disabled;
        let name = record
            .map(|record| record.name.clone())
            .or_else(|| connected.map(Joystick::display_name))
            .unwrap_or_default();
        {
            let ui = Rc::clone(self);
            let device_id = device_id.to_string();
            button.connect_clicked(move |_| {
                confirm_connection(&ui, &usb, &name, &device_id);
            });
        }
        row.add_suffix(&button);
        add_hover_button(row, &button, 1.0);
    }

    pub fn shutdown(&self) {
        if self.closing.get() {
            return;
        }
        self.closing.set(true);
        if let Some(monitor) = self.monitor.borrow_mut().as_mut() {
            monitor.stop();
        }
    }

    pub fn start_monitor(self: &Rc<Ui>) {
        let dirty = Arc::clone(&self.monitor_dirty);
        let host = host();
        let mut monitor = UdevMonitor::new(
            host,
            move |_event| {
                dirty.store(true, Ordering::SeqCst);
            },
            Some(|| {}),
        );
        monitor.start();
        *self.monitor.borrow_mut() = Some(monitor);

        {
            let ui = Rc::clone(self);
            glib::timeout_add_local(Duration::from_millis(500), move || {
                if ui.closing.get() {
                    return glib::ControlFlow::Break;
                }
                if ui.monitor_dirty.swap(false, Ordering::SeqCst) {
                    ui.refresh(true, true);
                }
                glib::ControlFlow::Continue
            });
        }
        {
            let ui = Rc::clone(self);
            glib::timeout_add_seconds_local(5, move || {
                if ui.closing.get() {
                    return glib::ControlFlow::Break;
                }
                ui.refresh(true, true);
                glib::ControlFlow::Continue
            });
        }
    }
}

#[derive(Clone, Default)]
struct PendingSnapshot {
    known: indexmap::IndexMap<String, bool>,
    unknown: indexmap::IndexMap<String, Joystick>,
    ignored: indexmap::IndexMap<String, bool>,
}

pub fn host() -> Host {
    Host::system()
}

fn detection_fingerprint(detection: &udev_rule_generator_core::devices::Detection) -> String {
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

fn has_hardware_id(vendor_id: &str, product_id: &str) -> bool {
    let vendor = vendor_id.to_lowercase();
    let product = product_id.to_lowercase();
    let hex = |value: &str| value.len() == 4 && value.chars().all(|c| c.is_ascii_hexdigit());
    hex(&vendor) && hex(&product) && vendor != "0000" && product != "0000"
}

fn set_hover_opacity(button: &gtk::Button, visible: bool, opacity: f64) {
    button.set_opacity(if visible { opacity } else { 0.0 });
    button.set_can_target(visible);
    button.set_focusable(visible);
}

/// Muestra un botón solo mientras el puntero está sobre la fila.
fn add_hover_button(row: &adw::ActionRow, button: &gtk::Button, opacity: f64) {
    let motion = gtk::EventControllerMotion::new();
    let enter_button = button.clone();
    motion.connect_enter(move |_, _, _| {
        enter_button.set_opacity(opacity);
        enter_button.set_can_target(true);
        enter_button.set_focusable(true);
    });
    let leave_button = button.clone();
    motion.connect_leave(move |_| {
        leave_button.set_opacity(0.0);
        leave_button.set_can_target(false);
        leave_button.set_focusable(false);
    });
    row.add_controller(motion);
    set_hover_opacity(button, false, opacity);
}

fn js_nodes_label(device: &Joystick) -> String {
    let mut names: Vec<String> = Vec::new();
    for node in &device.js_devices {
        let name = node.rsplit('/').next().unwrap_or("").to_string();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(", ")
}

fn notify_device(ui: &Rc<Ui>, device: &Joystick, connected: bool) {
    if device.is_ignorable() || device.vendor_id.is_empty() || device.product_id.is_empty() {
        return;
    }
    let title = if connected {
        tr!("Joystick conectado")
    } else {
        tr!("Joystick desconectado")
    };
    let notification = gio::Notification::new(&title);
    let display_name = device
        .display_name()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    notification.set_body(Some(&format!(
        "{} · {} · {}",
        display_name,
        device.bus_label(),
        device.identifier()
    )));
    notification.set_icon(&gio::ThemedIcon::new("input-gaming-symbolic"));
    notification.set_priority(gio::NotificationPriority::Normal);
    notification.set_default_action("app.show");
    // Un ID estable por dispositivo hace que la notificación nueva reemplace
    // a la anterior (conectado/desconectado).
    let notification_id = format!(
        "joystick-{:x}",
        device.key.bytes().fold(0u64, |hash, byte| {
            hash.wrapping_mul(31).wrapping_add(byte as u64)
        })
    );
    ui.app
        .send_notification(Some(&notification_id), &notification);
}

/// Estados de todos los interruptores que controla el maestro: dispositivos
/// visibles, conectados sin guardar, ignorados y las tres reglas externas.
fn collect_master_switches(
    devices: &[KnownDevice],
    connected: &[Joystick],
    pending_known: &indexmap::IndexMap<String, bool>,
    pending_unknown: &indexmap::IndexMap<String, Joystick>,
    pending_ignored: &indexmap::IndexMap<String, bool>,
    presets: [bool; 3],
) -> Vec<bool> {
    let ignorable: std::collections::HashSet<String> = connected
        .iter()
        .filter(|device| device.is_ignorable())
        .map(device_identity)
        .collect();
    let mut switches: Vec<bool> = Vec::new();
    let mut device_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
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
    let mut known_ignored: std::collections::HashSet<String> = std::collections::HashSet::new();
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

fn debug_enabled() -> bool {
    std::env::var_os("UDEV_RULE_GENERATOR_GUI_DEBUG").is_some()
}

fn debug_log(message: &str) {
    if debug_enabled() {
        eprintln!("[debug] {message}");
    }
}

fn update_pending_ui(ui: &Rc<Ui>) {
    let pending = ui.state.borrow().has_pending();
    ui.apply_bar.set_visible(pending || ui.busy.get());
    let pending_text = if pending {
        tr!("Cambios pendientes")
    } else {
        String::new()
    };
    ui.apply_label.set_text(&pending_text);
    ui.apply_button.set_sensitive(pending && !ui.busy.get());

    let (
        devices,
        connected,
        pending_known,
        pending_unknown,
        pending_ignored,
        pending_presets,
        steam,
        gdu,
        blacklist,
    ) = {
        let state = ui.state.borrow();
        (
            state.store.devices(),
            state.connected.clone(),
            state.pending.known.clone(),
            state.pending.unknown.clone(),
            state.pending.ignored.clone(),
            state.pending.presets.clone(),
            state.steam_installed,
            state.gdu_installed,
            state.blacklist_installed,
        )
    };
    let switches = collect_master_switches(
        &devices,
        &connected,
        &pending_known,
        &pending_unknown,
        &pending_ignored,
        [
            pending_presets.get(PRESET_STEAM).copied().unwrap_or(steam),
            pending_presets.get(PRESET_GDU).copied().unwrap_or(gdu),
            pending_presets
                .get(PRESET_BLACKLIST)
                .copied()
                .unwrap_or(blacklist),
        ],
    );
    let all_on = switches.iter().all(|active| *active);
    ui.master_switch.set_sensitive(!ui.busy.get());
    ui.updating.set(true);
    ui.master_switch.set_active(all_on);
    ui.updating.set(false);
}

/// Estado pendiente que hay que guardar para una regla externa.
///
/// `visible` es el estado actual del interruptor (lo que ve el usuario),
/// `active` el valor que impone el maestro y `available` si la regla puede
/// funcionar (steam-devices necesita uinput). `None` significa "sin cambio".
fn preset_pending(visible: bool, active: bool, available: bool) -> Option<bool> {
    if active && !available {
        return None;
    }
    if visible == active {
        None
    } else {
        Some(active)
    }
}

fn set_all_pending(ui: &Rc<Ui>, active: bool) {
    debug_log(&format!("set_all_pending active={active}"));
    let (devices, connected, uinput) = {
        let state = ui.state.borrow();
        (state.store.devices(), state.connected.clone(), state.uinput)
    };
    let ignorable: std::collections::HashSet<String> = connected
        .iter()
        .filter(|device| device.is_ignorable())
        .map(device_identity)
        .collect();
    let known_ids: std::collections::HashSet<String> = devices
        .iter()
        .filter(|record| {
            !record.hidden
                && !record.ignorable
                && !ignorable.contains(&record.id)
                && has_hardware_id(&record.vendor_id, &record.product_id)
        })
        .map(|record| record.id.clone())
        .collect();
    let mut state = ui.state.borrow_mut();
    for record in &devices {
        if !known_ids.contains(&record.id) {
            continue;
        }
        if record.active != active {
            state.pending.known.insert(record.id.clone(), active);
        } else {
            state.pending.known.shift_remove(&record.id);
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
            state
                .pending
                .unknown
                .insert(identity.clone(), device.clone());
            state.pending.known.insert(identity, true);
        }
    } else {
        state.pending.unknown.clear();
        let unknown_ids: Vec<String> = state
            .pending
            .known
            .keys()
            .filter(|identity| !known_ids.contains(*identity))
            .cloned()
            .collect();
        for identity in unknown_ids {
            state.pending.known.shift_remove(&identity);
        }
    }
    // Se usa el estado visible de cada interruptor (no solo el flag de
    // "instalado"), así el maestro apaga todo aunque una detección previa
    // haya dejado un flag desactualizado.
    for (id, toggle, available) in [
        (PRESET_STEAM, &ui.steam_toggle, uinput),
        (PRESET_GDU, &ui.gdu_toggle, true),
        (PRESET_BLACKLIST, &ui.blacklist_toggle, true),
    ] {
        let visible = toggle.is_active();
        if active {
            match preset_pending(visible, true, available) {
                Some(value) => {
                    debug_log(&format!(
                        "preset {id}: visible={visible} available={available} -> pending={value}"
                    ));
                    state.pending.presets.insert(id.to_string(), value);
                }
                None => {
                    debug_log(&format!(
                        "preset {id}: visible={visible} available={available} -> sin cambio"
                    ));
                    state.pending.presets.shift_remove(id);
                }
            }
        } else {
            // Apagar el maestro siempre es autoritativo: aunque el estado
            // visible quedara desincronizado, la regla externa se apaga.
            debug_log(&format!(
                "preset {id}: visible={visible} -> pending=false (maestro off)"
            ));
            state.pending.presets.insert(id.to_string(), false);
        }
    }
    // Interruptores de Ignorados: ON deshabilita y libera el nodo js.
    let mut known_ignored: std::collections::HashSet<String> = std::collections::HashSet::new();
    for record in &devices {
        if !(record.ignorable || ignorable.contains(&record.id)) || record.hidden {
            continue;
        }
        known_ignored.insert(record.id.clone());
        if record.ignored == active {
            state.pending.ignored.shift_remove(&record.id);
            state.pending.ignored_joysticks.shift_remove(&record.id);
        } else {
            let joystick = connected
                .iter()
                .find(|device| device_identity(device) == record.id)
                .cloned()
                .unwrap_or_else(|| record.to_joystick());
            state.pending.ignored.insert(record.id.clone(), active);
            state
                .pending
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
            state.pending.ignored.insert(identity.clone(), true);
            state
                .pending
                .ignored_joysticks
                .insert(identity, device.clone());
        } else {
            state.pending.ignored.shift_remove(&identity);
            state.pending.ignored_joysticks.shift_remove(&identity);
        }
    }
    drop(state);
    ui.reload();
    // Refresca los interruptores de las reglas externas para reflejar el
    // maestro de inmediato.
    let rules = ui.state.borrow().installed.clone();
    ui.update_preset_switches(&rules);
    update_pending_ui(ui);
}

fn edit_alias(ui: &Rc<Ui>, device_id: &str, name: &str, active: Rc<Cell<bool>>) {
    let name = name.to_string();
    let dialog = adw::AlertDialog::builder()
        .heading(tr!("Alias del dispositivo"))
        .body(tr!("Dejá el campo vacío para quitar el alias."))
        .build();
    let entry = gtk::Entry::new();
    entry.set_placeholder_text(Some(&name));
    entry.set_margin_top(8);
    entry.set_margin_bottom(8);
    entry.set_margin_start(8);
    entry.set_margin_end(8);
    {
        let current = ui.state.borrow().store.alias_for(device_id);
        if !current.is_empty() {
            entry.set_text(&current);
        }
    }
    dialog.set_extra_child(Some(&entry));
    {
        // Enter en el campo acepta el alias, como el botón Guardar.
        let dialog = dialog.clone();
        entry.connect_activate(move |_| {
            dialog.emit_by_name::<()>("response", &[&"save"]);
            dialog.close();
        });
    }
    dialog.add_response("cancel", &tr!("Cancelar"));
    dialog.add_response("save", &tr!("Guardar"));
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    {
        let ui = Rc::clone(ui);
        let device_id = device_id.to_string();
        let name = name.clone();
        dialog.connect_response(None, move |dialog, response| {
            if response == "save" {
                let text = dialog
                    .extra_child()
                    .and_then(|child| child.downcast::<gtk::Entry>().ok())
                    .map(|entry| entry.text().to_string())
                    .unwrap_or_default();
                let mut state = ui.state.borrow_mut();
                let result = if text.trim().is_empty() {
                    state.store.clear_alias(&device_id)
                } else {
                    state.store.set_alias(&device_id, text.trim())
                };
                drop(state);
                match result {
                    Ok(()) => {
                        ui.reload();
                        ui.toast(&tr!("Alias guardado: {name} → {alias}",
                            "name" => name.to_string(),
                            "alias" => text.trim().to_string()));
                    }
                    Err(error) => alert(
                        Some(ui.window.upcast_ref()),
                        &tr!("No se pudo guardar el alias"),
                        &error,
                    ),
                }
            }
            active.set(false);
        });
    }
    dialog.present(Some(&ui.window));
    entry.grab_focus();
}

fn confirm_hide(ui: &Rc<Ui>, record: &KnownDevice) {
    let dialog = adw::AlertDialog::builder()
        .heading(tr!("¿Ocultar «{name}»?", "name" => record.name.clone()))
        .body(tr!(
            "El dispositivo dejará de aparecer en la lista. Si su regla está activa, también se eliminará. Podés restaurarlo desde «Dispositivos ocultos»."
        ))
        .build();
    dialog.add_response("cancel", &tr!("Cancelar"));
    dialog.add_response("hide", &tr!("Ocultar"));
    dialog.set_response_appearance("hide", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    {
        let ui = Rc::clone(ui);
        let record = record.clone();
        dialog.connect_response(None, move |_, response| {
            if response != "hide" {
                return;
            }
            let ui = Rc::clone(&ui);
            let record = record.clone();
            let host = host();
            let filename = record.filename.clone();
            let remove = record.active && !filename.is_empty();
            let record_id = record.id.clone();
            let name = record.name.clone();
            spawn_job(
                move || -> Result<(), String> {
                    if remove {
                        remove_rule_files(&host, std::slice::from_ref(&filename))?;
                    }
                    Ok(())
                },
                {
                    let ui = Rc::clone(&ui);
                    move |result: Result<(), String>| match result {
                        Ok(()) => {
                            let mut devices = ui.state.borrow_mut();
                            devices.store.set_hidden(&record_id, true);
                            let _ = devices
                                .store
                                .mark_inactive_by_filenames(std::slice::from_ref(&record.filename));
                            drop(devices);
                            ui.reload();
                            ui.toast(&tr!("Dispositivo oculto: {name}", "name" => name.clone()));
                            ui.refresh_metadata();
                        }
                        Err(error) => alert(
                            Some(ui.window.upcast_ref()),
                            &tr!("No se pudo ocultar el dispositivo"),
                            &error,
                        ),
                    }
                },
            );
        });
    }
    dialog.present(Some(&ui.window));
}

fn confirm_connection(ui: &Rc<Ui>, usb: &UsbPowerDevice, name: &str, _device_id: &str) {
    let name = name.to_string();
    let connected = usb.authorized;
    let heading = if connected {
        tr!("¿Desconectar «{name}»?", "name" => name.to_string())
    } else {
        tr!("¿Conectar «{name}»?", "name" => name.to_string())
    };
    let body = if connected {
        tr!("El dispositivo se desconectará del sistema.")
    } else {
        tr!("El dispositivo se volverá a conectar al sistema.")
    };
    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .build();
    dialog.add_response("cancel", &tr!("Cancelar"));
    let apply_label = if connected {
        tr!("Desconectar")
    } else {
        tr!("Conectar")
    };
    dialog.add_response("apply", &apply_label);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    {
        let ui = Rc::clone(ui);
        let sysname = usb.sysname.clone();
        dialog.connect_response(None, move |_, response| {
            if response != "apply" {
                return;
            }
            let ui = Rc::clone(&ui);
            let sysname = sysname.clone();
            let host = host();
            spawn_job(
                move || set_usb_connection(&host, &sysname, !connected, "/sys/bus/usb/devices"),
                {
                    let ui = Rc::clone(&ui);
                    move |result: Result<(), String>| match result {
                        Ok(()) => {
                            let message = if connected {
                                tr!("Dispositivo desconectado")
                            } else {
                                tr!("Dispositivo conectado")
                            };
                            ui.toast(&message);
                            ui.refresh(true, false);
                        }
                        Err(error) => alert(
                            Some(ui.window.upcast_ref()),
                            &tr!("No se pudo cambiar la conexión del dispositivo"),
                            &error,
                        ),
                    }
                },
            );
        });
    }
    dialog.present(Some(&ui.window));
}

fn choose_preset_zip(ui: &Rc<Ui>, preset_id: &str) {
    let preset_id = preset_id.to_string();
    if ui.file_dialog_open.get() {
        return;
    }
    ui.file_dialog_open.set(true);
    let preset = preset_by_id(&preset_id);
    let dialog = gtk::FileDialog::builder()
        .title(tr!("Elegir reglas de {name}", "name" => preset.title.clone()))
        .modal(true)
        .build();
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    let zip_filter = gtk::FileFilter::new();
    zip_filter.set_name(Some(&tr!("Archivos ZIP y TAR.GZ")));
    zip_filter.add_pattern("*.zip");
    zip_filter.add_pattern("*.tar.gz");
    zip_filter.add_pattern("*.tgz");
    filters.append(&zip_filter);
    let all_filter = gtk::FileFilter::new();
    all_filter.set_name(Some(&tr!("Todos los archivos")));
    all_filter.add_pattern("*");
    filters.append(&all_filter);
    dialog.set_filters(Some(&filters));
    dialog.set_default_filter(Some(&zip_filter));
    let ui_clone = Rc::clone(ui);
    dialog.open(Some(&ui.window), gio::Cancellable::NONE, move |result| {
        ui_clone.file_dialog_open.set(false);
        let Ok(file) = result else {
            return;
        };
        let Some(path) = file.path() else {
            return;
        };
        let preset = preset_by_id(&preset_id);
        let filename = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !matches_zip_name(&preset, &filename) {
            alert(
                Some(ui_clone.window.upcast_ref()),
                &tr!("El archivo no corresponde a este paquete"),
                &tr!(
                    "Elegí el ZIP o TAR.GZ de {name}.",
                    "name" => preset.title.clone()
                ),
            );
            return;
        }
        install_preset_zip(&ui_clone, preset, path);
    });
}

fn install_preset_zip(ui: &Rc<Ui>, preset: Preset, path: PathBuf) {
    let ui_clone = Rc::clone(ui);
    ui_clone.toast(&tr!("Instalando reglas de {name}…", "name" => preset.title.clone()));
    let host = host();
    let preset_for_job = preset.clone();
    spawn_job(
        move || -> Result<Vec<String>, String> {
            let preset = preset_for_job;
            let data = std::fs::read(&path).map_err(|error| error.to_string())?;
            if !archive_matches_preset(&data, &preset) {
                return Err(tr!(
                    "El contenido del archivo no corresponde a {name}.",
                    "name" => preset.title.clone()
                ));
            }
            let discovery = discover_archive(&data, &preset)?;
            let mut external = ExternalRules::new(None);
            let names: Vec<String> = discovery.names();
            external.store(&preset, &data, &names, ".archive")?;
            let trigger = presets_trigger(std::slice::from_ref(&preset));
            apply_rule_changes(&host, &discovery.files, &[], &[], &[], &trigger)?;
            Ok(names)
        },
        {
            let ui = Rc::clone(&ui_clone);
            move |result: Result<Vec<String>, String>| match result {
                Ok(names) => {
                    ui.toast(&tr!(
                        "Reglas de {name} instaladas ({count} archivos).",
                        "name" => preset.title.clone(),
                        "count" => names.len()
                    ));
                    *ui.external.borrow_mut() = ExternalRules::new(None);
                    ui.refresh_metadata();
                }
                Err(error) => alert(
                    Some(ui.window.upcast_ref()),
                    &tr!("No se pudieron instalar las reglas"),
                    &error,
                ),
            }
        },
    );
}

struct ApplyPlan {
    removed: Vec<String>,
    updated: Vec<KnownDevice>,
    ignored_updates: Vec<(String, bool, Joystick, String)>,
    message: String,
}

fn apply_pending(ui: &Rc<Ui>) {
    if ui.busy.get() {
        return;
    }
    let (store, pending, connected, hid) = {
        let state = ui.state.borrow();
        (
            state.store.clone(),
            Pending {
                known: state.pending.known.clone(),
                unknown: state.pending.unknown.clone(),
                ignored: state.pending.ignored.clone(),
                ignored_joysticks: state.pending.ignored_joysticks.clone(),
                presets: state.pending.presets.clone(),
            },
            state.connected.clone(),
            state.hid.clone(),
        )
    };
    if !pending.known.is_empty()
        || !pending.unknown.is_empty()
        || !pending.ignored.is_empty()
        || !pending.presets.is_empty()
    {
        let preparing = pending.presets.values().any(|desired| *desired);
        set_busy(
            ui,
            true,
            if preparing {
                Some(tr!("Preparando reglas externas…"))
            } else {
                None
            },
        );
        let host = host();
        spawn_job(
            move || -> Result<ApplyPlan, String> {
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

                let ignored_ids: std::collections::HashSet<String> = pending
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
                        &host,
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
            },
            {
                let ui = Rc::clone(ui);
                move |result: Result<ApplyPlan, String>| match result {
                    Ok(plan) => {
                        set_busy(&ui, false, None);
                        {
                            let mut state = ui.state.borrow_mut();
                            if !plan.updated.is_empty() {
                                state.store.update_many(&plan.updated);
                            }
                            if !plan.removed.is_empty() {
                                let _ = state.store.mark_inactive_by_filenames(&plan.removed);
                            }
                            for (device_id, ignored, joystick, driver) in &plan.ignored_updates {
                                let _ = state.store.set_ignored(
                                    device_id,
                                    *ignored,
                                    Some(joystick),
                                    driver,
                                );
                            }
                            state.pending = Pending::default();
                        }
                        ui.reload();
                        ui.toast(&plan.message);
                        ui.refresh_metadata();
                        ui.refresh(true, false);
                    }
                    Err(error) => {
                        set_busy(&ui, false, None);
                        {
                            let mut state = ui.state.borrow_mut();
                            state.pending.presets.clear();
                        }
                        ui.reload();
                        ui.refresh_metadata();
                        alert(
                            Some(ui.window.upcast_ref()),
                            &tr!("No se pudieron aplicar los cambios"),
                            &error,
                        );
                    }
                }
            },
        );
    }
}

fn set_busy(ui: &Rc<Ui>, busy: bool, message: Option<String>) {
    ui.busy.set(busy);
    let sensitivity = !busy;
    ui.devices_group.set_sensitive(sensitivity);
    ui.ignored_group.set_sensitive(sensitivity);
    ui.master_switch.set_sensitive(sensitivity);
    let uinput = ui.state.borrow().uinput;
    ui.steam_toggle.set_sensitive(sensitivity && uinput);
    ui.gdu_toggle.set_sensitive(sensitivity);
    ui.blacklist_toggle.set_sensitive(sensitivity);
    ui.spinner.set_visible(busy);
    if busy {
        ui.spinner.start();
        ui.apply_bar.set_visible(true);
        ui.apply_label.set_text(
            &message
                .unwrap_or_else(|| tr!("Esperando el diálogo de autenticación de GNOME/polkit…")),
        );
        ui.apply_button.set_sensitive(false);
    } else {
        ui.spinner.stop();
        update_pending_ui(ui);
    }
}

/// Exporta la copia de seguridad a `path`.
pub fn export_backup_to(ui: &Rc<Ui>, path: PathBuf) {
    if ui.busy.get() {
        return;
    }
    ui.busy.set(true);
    ui.toast(&tr!("Exportando copia de seguridad…"));
    let host = host();
    let mut store = ui.state.borrow().store.clone();
    spawn_job(
        move || -> Result<String, String> {
            let (data, _info) = create_backup(&host, &mut store).map_err(|error| error.0)?;
            std::fs::write(&path, data).map_err(|error| error.to_string())?;
            Ok(path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default())
        },
        {
            let ui = Rc::clone(ui);
            move |result: Result<String, String>| {
                ui.busy.set(false);
                match result {
                    Ok(filename) => {
                        ui.toast(&tr!(
                            "Copia de seguridad exportada: {filename}",
                            "filename" => filename
                        ));
                        ui.refresh_metadata();
                    }
                    Err(error) => alert(
                        Some(ui.window.upcast_ref()),
                        &tr!("No se pudo exportar la copia de seguridad"),
                        &error,
                    ),
                }
            }
        },
    );
}

/// Importa una copia de seguridad desde `path`.
pub fn import_backup_from(ui: &Rc<Ui>, path: PathBuf) {
    if ui.busy.get() {
        return;
    }
    ui.busy.set(true);
    ui.toast(&tr!("Importando copia de seguridad…"));
    let host = host();
    let mut store = ui.state.borrow().store.clone();
    spawn_job(
        move || -> Result<(usize, usize), String> {
            let data = std::fs::read(&path).map_err(|error| error.to_string())?;
            let result = import_backup(&host, &mut store, &data).map_err(|error| error.0)?;
            Ok((result.devices, result.aliases))
        },
        {
            let ui = Rc::clone(ui);
            move |result: Result<(usize, usize), String>| {
                ui.busy.set(false);
                match result {
                    Ok((devices, aliases)) => {
                        ui.state.borrow_mut().store.load();
                        ui.reload();
                        ui.refresh_metadata();
                        ui.refresh(true, false);
                        ui.toast(&tr!(
                            "Datos importados: {devices} dispositivos y {aliases} alias. Ninguna regla fue activada.",
                            "devices" => devices,
                            "aliases" => aliases
                        ));
                    }
                    Err(error) => alert(
                        Some(ui.window.upcast_ref()),
                        &tr!("No se pudo importar la copia de seguridad"),
                        &error,
                    ),
                }
            }
        },
    );
}

/// Elimina todos los datos guardados y las reglas generadas.
pub fn clear_all(ui: &Rc<Ui>) {
    if ui.busy.get() {
        return;
    }
    let dialog = adw::AlertDialog::builder()
        .heading(tr!("¿Eliminar todos los datos?"))
        .body(tr!(
            "Se eliminarán los dispositivos guardados, sus alias, las reglas generadas y el estado de los dispositivos ocultos. Las reglas de steam-devices y game-devices-udev no se modifican. Esta acción no se puede deshacer."
        ))
        .build();
    dialog.add_response("cancel", &tr!("Cancelar"));
    dialog.add_response("clear", &tr!("Eliminar todos los datos"));
    dialog.set_response_appearance("clear", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    {
        let ui = Rc::clone(ui);
        dialog.connect_response(None, move |_, response| {
            if response != "clear" {
                return;
            }
            let ui = Rc::clone(&ui);
            let host = host();
            let (records, installed) = {
                let state = ui.state.borrow();
                (state.store.devices(), state.installed.clone())
            };
            ui.busy.set(true);
            ui.toast(&tr!("Eliminando todos los datos…"));
            spawn_job(
                move || -> Result<(), String> {
                    let filenames: Vec<String> = installed
                        .iter()
                        .filter(|rule| rule.kind == "generated")
                        .map(|rule| rule.filename.clone())
                        .collect();
                    let hid_changes: Vec<HidBindingChange> = records
                        .iter()
                        .filter(|record| {
                            record.ignored
                                && !record.vendor_id.is_empty()
                                && !record.product_id.is_empty()
                        })
                        .map(|record| HidBindingChange {
                            vendor_id: record.vendor_id.clone(),
                            product_id: record.product_id.clone(),
                            bound: true,
                            driver: if record.hid_driver.is_empty() {
                                "hid-generic".to_string()
                            } else {
                                record.hid_driver.clone()
                            },
                        })
                        .collect();
                    if !filenames.is_empty() || !hid_changes.is_empty() {
                        apply_rule_changes(
                            &host,
                            &FileMap::new(),
                            &filenames,
                            &hid_changes,
                            &[],
                            "change",
                        )?;
                    }
                    Ok(())
                },
                {
                    let ui = Rc::clone(&ui);
                    move |result: Result<(), String>| {
                        ui.busy.set(false);
                        match result {
                            Ok(()) => {
                                let mut state = ui.state.borrow_mut();
                                let _ = state.store.clear_all();
                                state.pending = Pending::default();
                                drop(state);
                                ui.reload();
                                ui.refresh_metadata();
                                ui.refresh(true, false);
                                ui.toast(&tr!("Todos los datos fueron eliminados."));
                            }
                            Err(error) => alert(
                                Some(ui.window.upcast_ref()),
                                &tr!("No se pudieron eliminar todos los datos"),
                                &error,
                            ),
                        }
                    }
                },
            );
        });
    }
    dialog.present(Some(&ui.window));
}

pub fn show_hidden(ui: &Rc<Ui>) {
    dialogs::show_hidden_dialog(ui);
}

pub fn show_rules_test(ui: &Rc<Ui>) {
    dialogs::show_rules_test(ui);
}

pub fn show_emoji(ui: &Rc<Ui>) {
    dialogs::show_emoji_catalog(ui);
}

pub fn show_installed(ui: &Rc<Ui>) {
    dialogs::show_installed(ui);
}

/// Ruta de los iconos de la aplicación (para el escritorio/Flatpak).
pub fn gui_data_dir() -> Option<PathBuf> {
    crate::util::icon_dir().and_then(|path| path.parent().map(Path::to_path_buf))
}

/// Fuerza la selección de renderizador antes de iniciar GTK.
pub fn prepare_renderer() -> bool {
    renderer::select_software_renderer()
}

/// Instala la hoja de estilos.
pub fn install_css(display: &gdk::Display) {
    let provider = gtk::CssProvider::new();
    provider.load_from_data(style::STYLESHEET);
    gtk::style_context_add_provider_for_display(
        display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// Número de mandos guardados (ayuda de arranque).
pub fn known_count(ui: &Rc<Ui>) -> usize {
    ui.state.borrow().store.len()
}

/// Escanea dispositivos USB sin abrir la ventana.
pub fn scan_usb(host: &Host) -> Vec<UsbPowerDevice> {
    scan_usb_power(host, "/sys/bus/usb/devices")
}

/// Lee un dispositivo USB puntual.
pub fn read_usb(
    host: &Host,
    sysname: &str,
    vendor_id: &str,
    product_id: &str,
    serial: &str,
) -> Option<UsbPowerDevice> {
    read_usb_power(
        host,
        sysname,
        vendor_id,
        product_id,
        serial,
        "/sys/bus/usb/devices",
    )
}

/// Detección de solo mandos (usada por pruebas).
pub fn detect_joysticks_only(host: &Host) -> Vec<Joystick> {
    detect_joysticks(host)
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
}
