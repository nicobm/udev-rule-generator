//! Estado y acciones de la aplicación (sin dependencias gráficas).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ashpd::desktop::file_chooser::{FileFilter, OpenFileRequest, SaveFileRequest};
use udev_rule_generator_core::backup::{create_backup, import_backup};
use udev_rule_generator_core::devices::{
    detect_joysticks, detect_state, parse_udev_properties, Detection, Joystick,
};
use udev_rule_generator_core::external::ExternalRules;
use udev_rule_generator_core::host::Host;
use udev_rule_generator_core::installed::{list_installed_rules, InstalledRule};
use udev_rule_generator_core::known::KnownDevice;
use udev_rule_generator_core::monitor::UdevMonitor;
use udev_rule_generator_core::power::set_usb_connection;
use udev_rule_generator_core::presets::{
    archive_matches_preset, discover_archive, matches_zip_name, presets, presets_trigger, Preset,
};
use udev_rule_generator_core::privileged::{
    apply_rule_changes, remove_rule_files, HidBindingChange, InstallResult,
};
use udev_rule_generator_core::steam::steam_running;
use udev_rule_generator_core::tr;
use udev_rule_generator_core::uinput::uinput_available;
use udev_rule_generator_core::userconfig::device_identity;
use udev_rule_generator_core::{FileMap, APP_NAME};

use crate::devtest;
use crate::logic::{
    compute_apply_plan, detection_fingerprint, preset_by_id, preset_rule_names, ApplyPlan, Pending,
    State, PRESET_GDU, PRESET_STEAM,
};
use crate::system_theme;

/// Resultado de probar las reglas de un mando con `udevadm info`.
pub type RulesTestResult = (Joystick, Option<HashMap<String, String>>, Option<String>);

/// Panel lateral (context drawer) activo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextPage {
    Menu,
    About,
    Hidden,
    Installed,
    RulesTest,
    DeviceTest,
    IconPicker(String),
}

/// Diálogo modal activo.
#[derive(Debug, Clone)]
pub enum Dialog {
    Alert {
        heading: String,
        body: String,
    },
    Alias {
        id: String,
        name: String,
        input: String,
    },
    Hide(Box<KnownDevice>),
    Connection {
        sysname: String,
        authorized: bool,
        name: String,
    },
    RemoveRule(InstalledRule),
    ClearAll,
}

/// Estado de la prueba de botones.
pub struct DeviceTest {
    pub name: String,
    pub status: String,
    pub axes: String,
    pub lines: VecDeque<String>,
    receiver: Option<Receiver<String>>,
    stop: Arc<AtomicBool>,
}

impl Drop for DeviceTest {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    ThemePreference(Option<bool>),
    Error(String),
    // Detección
    Detected(u64, bool, Arc<Detection>, bool),
    Metadata(Arc<(Vec<InstalledRule>, bool)>),
    // Interruptores
    MasterToggled(bool),
    KnownToggled(String, bool),
    UnknownToggled(String, bool),
    IgnoredToggled(String, bool),
    PresetToggled(String, bool),
    // Aplicar
    Apply,
    Applied(Arc<Result<ApplyPlan, String>>),
    // Personalización
    SetIcon(String, String),
    SetColor(String, String),
    // Diálogos
    ShowDialog(Dialog),
    AliasInput(String),
    DialogConfirm,
    DialogCancel,
    HideDone(Result<(), String>),
    ConnectionDone(Result<(), String>, bool),
    RuleRemoved(Result<InstallResult, String>),
    ClearDone(Result<(), String>),
    // Paneles
    ShowPage(ContextPage),
    CloseContext,
    Unhide(String),
    // Archivos
    ExportPick,
    ImportPick,
    PresetPick(String),
    ExportTo(PathBuf),
    ImportTo(PathBuf),
    PresetFile(String, PathBuf),
    ExportDone(Result<String, String>),
    ImportDone(Result<(usize, usize), String>),
    PresetInstalled(Result<(String, usize), String>),
    // Pruebas
    RulesTestDone(Arc<Vec<RulesTestResult>>),
    OpenDeviceTest(Box<Joystick>),
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub created: Instant,
}

fn spawn_job<T, F, M>(tx: &Sender<Message>, work: F, map: M)
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
    M: FnOnce(T) -> Message + Send + 'static,
{
    let tx = tx.clone();
    std::thread::spawn(move || {
        let result = work();
        let _ = tx.send(map(result));
    });
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime")
        .block_on(future)
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok()?;
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                decoded.push(value);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    Some(PathBuf::from(OsString::from_vec(decoded)))
}

pub fn host() -> Host {
    Host::system()
}

pub struct App {
    pub state: State,
    pub external: ExternalRules,
    pub toasts: Vec<Toast>,
    pub dialog: Option<Dialog>,
    pub page: Option<ContextPage>,
    pub rules_test: Option<Arc<Vec<RulesTestResult>>>,
    pub device_test: Option<DeviceTest>,
    pub busy: bool,
    pub busy_message: String,
    pub dark_theme: bool,
    monitor: Option<UdevMonitor>,
    monitor_dirty: Arc<AtomicBool>,
    detecting: bool,
    generation: u64,
    ticks: u32,
    watch_theme: bool,
    portal_preference: Option<bool>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
}

impl App {
    pub fn new(flags: system_theme::InitialTheme) -> Self {
        let (tx, rx) = mpsc::channel();
        let monitor_dirty = Arc::new(AtomicBool::new(false));
        let mut monitor = None;
        if std::env::var_os("UDEV_RULE_GENERATOR_GUI_NO_MONITOR").is_none() {
            let dirty = Arc::clone(&monitor_dirty);
            let mut udev_monitor = UdevMonitor::new(
                host(),
                move |_event| {
                    dirty.store(true, Ordering::SeqCst);
                },
                Some(|| {}),
            );
            udev_monitor.start();
            monitor = Some(udev_monitor);
        }
        let mut app = App {
            state: State::new(),
            external: ExternalRules::new(None),
            toasts: Vec::new(),
            dialog: None,
            page: None,
            rules_test: None,
            device_test: None,
            busy: false,
            busy_message: String::new(),
            dark_theme: flags.dark,
            monitor,
            monitor_dirty,
            detecting: false,
            generation: 0,
            ticks: 0,
            watch_theme: flags.watch,
            portal_preference: None,
            tx,
            rx,
        };
        app.refresh(false, true);
        app.refresh_metadata();
        if flags.watch {
            app.spawn_theme_check();
        }
        match std::env::var("UDEV_RULE_GENERATOR_GUI_OPEN").as_deref() {
            Ok("hidden") => app.open_page(ContextPage::Hidden),
            Ok("installed") => app.open_page(ContextPage::Installed),
            Ok("test") => app.open_page(ContextPage::RulesTest),
            _ => {}
        }
        app
    }

    pub fn poll_messages(&mut self) -> bool {
        let mut any = false;
        while let Ok(message) = self.rx.try_recv() {
            any = true;
            self.update(message);
        }
        any
    }

    pub fn toast(&mut self, message: &str) {
        self.toasts.push(Toast { text: message.to_string(), created: Instant::now() });
        if self.toasts.len() > 4 {
            let excess = self.toasts.len() - 4;
            self.toasts.drain(..excess);
        }
    }

    pub fn alert(&mut self, heading: &str, body: &str) {
        self.busy = false;
        self.dialog = Some(Dialog::Alert { heading: heading.to_string(), body: body.to_string() });
    }

    fn spawn_theme_check(&self) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let preference = block_on(system_theme::portal_preference());
            let _ = tx.send(Message::ThemePreference(preference));
        });
    }

    fn sync_theme(&mut self) {
        if !self.watch_theme {
            return;
        }
        let Some(dark) = self.portal_preference.or_else(system_theme::local_preference) else {
            return;
        };
        self.dark_theme = dark;
    }

    pub fn on_tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        self.drain_device_test();
        let now = Instant::now();
        self.toasts.retain(|toast| now.duration_since(toast.created) < Duration::from_secs(4));
        if self.monitor_dirty.swap(false, Ordering::SeqCst)
            || (self.monitor.is_some() && self.ticks.is_multiple_of(50))
        {
            self.refresh(true, true);
        }
        if self.watch_theme && self.ticks.is_multiple_of(50) {
            self.spawn_theme_check();
        }
    }

    pub fn on_exit(&mut self) {
        if let Some(monitor) = self.monitor.as_mut() {
            monitor.stop();
        }
    }

    fn drain_device_test(&mut self) {
        let Some(test) = self.device_test.as_mut() else {
            return;
        };
        let Some(receiver) = test.receiver.as_ref() else {
            return;
        };
        loop {
            match receiver.try_recv() {
                Ok(line) => {
                    if let Some(values) = line.strip_prefix(devtest::AXES_PREFIX) {
                        test.axes = tr!("Ejes: {values}", "values" => values.to_string());
                    } else {
                        test.lines.push_back(line);
                        while test.lines.len() > 250 {
                            test.lines.pop_front();
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    test.receiver = None;
                    break;
                }
            }
        }
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::ThemePreference(preference) => {
                self.portal_preference = preference;
                self.sync_theme();
            }
            Message::Error(error) => self.alert(&tr!("Error"), &error),
            Message::Detected(generation, notify, detection, steam) => {
                self.on_detected(generation, notify, &detection, steam);
            }
            Message::Metadata(data) => {
                let (rules, available) = &*data;
                self.apply_metadata(rules, *available);
            }
            Message::MasterToggled(active) => self.state.set_all_pending(active),
            Message::KnownToggled(id, active) => {
                self.state.pending.known.insert(id.clone(), active);
                self.state.pending.unknown.shift_remove(&id);
            }
            Message::UnknownToggled(id, active) => {
                if active {
                    let device = self
                        .state
                        .connected
                        .iter()
                        .find(|device| device_identity(device) == id)
                        .cloned();
                    if let Some(device) = device {
                        self.state.pending.unknown.insert(id.clone(), device);
                        self.state.pending.known.insert(id, true);
                    }
                } else {
                    self.state.pending.unknown.shift_remove(&id);
                    self.state.pending.known.shift_remove(&id);
                }
            }
            Message::IgnoredToggled(id, active) => {
                let joystick = self
                    .state
                    .connected
                    .iter()
                    .find(|device| device_identity(device) == id)
                    .cloned()
                    .or_else(|| self.state.store.get(&id).map(|record| record.to_joystick()));
                if let Some(joystick) = joystick {
                    self.state.pending.ignored.insert(id.clone(), active);
                    self.state.pending.ignored_joysticks.insert(id, joystick);
                }
            }
            Message::PresetToggled(id, active) => {
                self.state.pending.presets.insert(id, active);
            }
            Message::Apply => self.apply_pending(),
            Message::Applied(result) => self.on_applied(&result),
            Message::SetIcon(id, icon) => {
                let _ = self.state.store.set_icon(&id, &icon);
            }
            Message::SetColor(id, color) => {
                let _ = self.state.store.set_color(&id, &color);
            }
            Message::ShowDialog(dialog) => self.dialog = Some(dialog),
            Message::AliasInput(text) => {
                if let Some(Dialog::Alias { input, .. }) = &mut self.dialog {
                    *input = text;
                }
            }
            Message::DialogCancel => self.dialog = None,
            Message::DialogConfirm => self.confirm_dialog(),
            Message::HideDone(result) => self.on_hide_done(result),
            Message::ConnectionDone(result, connected) => match result {
                Ok(()) => {
                    let text = if connected {
                        tr!("Dispositivo desconectado")
                    } else {
                        tr!("Dispositivo conectado")
                    };
                    self.toast(&text);
                    self.refresh(true, false);
                }
                Err(error) => {
                    self.alert(&tr!("No se pudo cambiar la conexión del dispositivo"), &error);
                }
            },
            Message::RuleRemoved(result) => match result {
                Ok(result) => {
                    let _ = self.state.store.mark_inactive_by_filenames(&result.filenames);
                    for filename in &result.filenames {
                        let text = tr!(
                            "Regla eliminada: {filename}",
                            "filename" => filename.clone()
                        );
                        self.toast(&text);
                    }
                    self.refresh_metadata();
                }
                Err(error) => self.alert(&tr!("No se pudo eliminar la regla"), &error),
            },
            Message::ClearDone(result) => {
                self.busy = false;
                match result {
                    Ok(()) => {
                        let _ = self.state.store.clear_all();
                        self.state.pending = Pending::default();
                        self.toast(&tr!("Todos los datos fueron eliminados."));
                        self.refresh_metadata();
                        self.refresh(true, false);
                    }
                    Err(error) => {
                        self.alert(&tr!("No se pudieron eliminar todos los datos"), &error);
                    }
                }
            }
            Message::ShowPage(page) => self.open_page(page),
            Message::CloseContext => {
                self.page = None;
                self.device_test = None;
            }
            Message::Unhide(id) => {
                let name = self
                    .state
                    .store
                    .get(&id)
                    .map(|record| record.name)
                    .unwrap_or_default();
                self.state.store.set_hidden(&id, false);
                let text = tr!("Dispositivo desocultado: {name}", "name" => name);
                self.toast(&text);
            }
            Message::ExportPick => self.pick_export(),
            Message::ImportPick => self.pick_import(),
            Message::PresetPick(id) => self.pick_preset(id),
            Message::ExportTo(path) => self.export_backup(path),
            Message::ImportTo(path) => self.import_backup(path),
            Message::PresetFile(id, path) => self.preset_file(&id, path),
            Message::ExportDone(result) => {
                self.busy = false;
                match result {
                    Ok(filename) => {
                        let text = tr!(
                            "Copia de seguridad exportada: {filename}",
                            "filename" => filename
                        );
                        self.toast(&text);
                        self.refresh_metadata();
                    }
                    Err(error) => {
                        self.alert(&tr!("No se pudo exportar la copia de seguridad"), &error);
                    }
                }
            }
            Message::ImportDone(result) => {
                self.busy = false;
                match result {
                    Ok((devices, aliases)) => {
                        self.state.store.load();
                        self.refresh_metadata();
                        self.refresh(true, false);
                        let text = tr!(
                            "Datos importados: {devices} dispositivos y {aliases} alias. Ninguna regla fue activada.",
                            "devices" => devices,
                            "aliases" => aliases
                        );
                        self.toast(&text);
                    }
                    Err(error) => {
                        self.alert(&tr!("No se pudo importar la copia de seguridad"), &error);
                    }
                }
            }
            Message::PresetInstalled(result) => match result {
                Ok((title, count)) => {
                    self.external = ExternalRules::new(None);
                    let text = tr!(
                        "Reglas de {name} instaladas ({count} archivos).",
                        "name" => title,
                        "count" => count
                    );
                    self.toast(&text);
                    self.refresh_metadata();
                }
                Err(error) => self.alert(&tr!("No se pudieron instalar las reglas"), &error),
            },
            Message::RulesTestDone(results) => self.rules_test = Some(results),
            Message::OpenDeviceTest(device) => self.open_device_test(&device),
        }
    }

    pub fn refresh(&mut self, silent: bool, notify: bool) {
        if !silent && self.detecting {
            return;
        }
        self.generation += 1;
        self.detecting = true;
        let generation = self.generation;
        let host = host();
        spawn_job(
            &self.tx,
            move || {
                let detection = detect_state(&host);
                let steam = steam_running(&host);
                (detection, steam)
            },
            move |(detection, steam)| Message::Detected(generation, notify, Arc::new(detection), steam),
        );
    }

    fn on_detected(&mut self, generation: u64, notify: bool, detection: &Detection, steam: bool) {
        self.detecting = false;
        if generation != self.generation {
            return;
        }
        let previous = self.state.connected.clone();
        let previous_keys: Vec<&str> = previous.iter().map(|d| d.key.as_str()).collect();
        let new_keys: Vec<&str> = detection.joysticks.iter().map(|d| d.key.as_str()).collect();
        let added: Vec<Joystick> = detection
            .joysticks
            .iter()
            .filter(|device| !previous_keys.contains(&device.key.as_str()))
            .cloned()
            .collect();
        let removed: Vec<Joystick> = previous
            .iter()
            .filter(|device| !new_keys.contains(&device.key.as_str()))
            .cloned()
            .collect();
        let first = self.state.first_detection;
        self.state.fingerprint = detection_fingerprint(detection);
        self.state.connected = detection.joysticks.clone();
        self.state.hid = detection.hid_devices.clone();
        self.state.usb = detection.usb_devices.clone();
        self.state.first_detection = false;
        if notify && !first && !steam {
            for device in added {
                notify_device(&device, true);
            }
            for device in removed {
                notify_device(&device, false);
            }
        }
        self.refresh_metadata();
    }

    pub fn refresh_metadata(&mut self) {
        let host = host();
        spawn_job(
            &self.tx,
            move || (list_installed_rules(&host), uinput_available(&host)),
            |data| Message::Metadata(Arc::new(data)),
        );
    }

    fn apply_metadata(&mut self, rules: &[InstalledRule], available: bool) {
        self.state.uinput = available;
        self.state.installed = rules.to_vec();
        self.state.store.reconcile(rules);
        let installed: HashSet<&str> = rules
            .iter()
            .filter(|rule| rule.kind == "preset")
            .map(|rule| rule.filename.as_str())
            .collect();
        let mut counts = HashMap::new();
        for preset in presets() {
            let names = preset_rule_names(&self.external, &preset);
            let total = names.len();
            let count = names
                .iter()
                .filter(|name| installed.contains(name.as_str()))
                .count();
            let complete = total > 0 && count == total;
            counts.insert(preset.id.clone(), (count, total));
            match preset.id.as_str() {
                PRESET_STEAM => self.state.steam_installed = complete,
                PRESET_GDU => self.state.gdu_installed = complete,
                _ => self.state.blacklist_installed = complete,
            }
        }
        self.state.preset_counts = counts;
    }

    fn open_page(&mut self, page: ContextPage) {
        self.device_test = None;
        match &page {
            ContextPage::Installed => self.refresh_metadata(),
            ContextPage::RulesTest => {
                self.rules_test = None;
                self.run_rules_test();
            }
            _ => {}
        }
        self.page = Some(page);
    }

    fn run_rules_test(&mut self) {
        let host = host();
        spawn_job(
            &self.tx,
            move || -> Vec<RulesTestResult> {
                let mut results = Vec::new();
                for device in detect_joysticks(&host) {
                    let target = device
                        .js_devices
                        .first()
                        .or_else(|| device.event_devices.first())
                        .cloned();
                    let Some(target) = target else {
                        results.push((device, None, Some(tr!("No tiene nodo de entrada visible."))));
                        continue;
                    };
                    let argv = vec![
                        "udevadm".to_string(),
                        "info".to_string(),
                        "--query=property".to_string(),
                        "--name".to_string(),
                        target,
                    ];
                    match host.run(&argv, None, 20.0, false) {
                        Err(error) => results.push((device, None, Some(error.message))),
                        Ok(result) if !result.ok() => {
                            let detail = if !result.stderr.trim().is_empty() {
                                result.stderr.trim().to_string()
                            } else if !result.stdout.trim().is_empty() {
                                result.stdout.trim().to_string()
                            } else {
                                tr!("udevadm no devolvió información.")
                            };
                            results.push((device, None, Some(detail)));
                        }
                        Ok(result) => {
                            let properties = parse_udev_properties(&result.stdout)
                                .into_iter()
                                .collect::<HashMap<String, String>>();
                            results.push((device, Some(properties), None));
                        }
                    }
                }
                results
            },
            |results| Message::RulesTestDone(Arc::new(results)),
        );
    }

    fn open_device_test(&mut self, device: &Joystick) {
        let alias = self.state.store.alias_for(&device_identity(device));
        let name = if alias.is_empty() {
            device.display_name()
        } else {
            alias
        };
        let node = device
            .event_devices
            .first()
            .cloned()
            .unwrap_or_else(|| tr!("sin nodo de evento"));
        let mut test = DeviceTest {
            name,
            status: tr!("Presioná un botón o mové un eje. Nodo: {node}", "node" => node),
            axes: String::new(),
            lines: VecDeque::new(),
            receiver: None,
            stop: Arc::new(AtomicBool::new(false)),
        };
        if let Some(path) = device.event_devices.first() {
            let (receiver, stop) = devtest::spawn_reader(path.clone());
            test.receiver = Some(receiver);
            test.stop = stop;
        } else {
            test.status = tr!("Este dispositivo no tiene un nodo de evento visible.");
        }
        self.device_test = Some(test);
        self.page = Some(ContextPage::DeviceTest);
    }

    fn confirm_dialog(&mut self) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        match dialog {
            Dialog::Alert { .. } => {}
            Dialog::Alias { id, name, input } => {
                let text = input.trim().to_string();
                let result = if text.is_empty() {
                    self.state.store.clear_alias(&id)
                } else {
                    self.state.store.set_alias(&id, &text)
                };
                match result {
                    Ok(()) => {
                        let message = tr!(
                            "Alias guardado: {name} → {alias}",
                            "name" => name,
                            "alias" => text
                        );
                        self.toast(&message);
                    }
                    Err(error) => self.alert(&tr!("No se pudo guardar el alias"), &error),
                }
            }
            Dialog::Hide(record) => {
                let host = host();
                let filename = record.filename.clone();
                let remove = record.active && !filename.is_empty();
                self.state.pending_hide = Some(*record);
                spawn_job(
                    &self.tx,
                    move || -> Result<(), String> {
                        if remove {
                            remove_rule_files(&host, std::slice::from_ref(&filename))?;
                        }
                        Ok(())
                    },
                    Message::HideDone,
                );
            }
            Dialog::Connection { sysname, authorized, .. } => {
                let host = host();
                spawn_job(
                    &self.tx,
                    move || set_usb_connection(&host, &sysname, !authorized, "/sys/bus/usb/devices"),
                    move |result| Message::ConnectionDone(result, authorized),
                );
            }
            Dialog::RemoveRule(rule) => {
                let host = host();
                spawn_job(
                    &self.tx,
                    move || remove_rule_files(&host, std::slice::from_ref(&rule.filename)),
                    Message::RuleRemoved,
                );
            }
            Dialog::ClearAll => self.clear_all(),
        }
    }

    fn on_hide_done(&mut self, result: Result<(), String>) {
        let Some(record) = self.state.pending_hide.take() else {
            return;
        };
        match result {
            Ok(()) => {
                if self.state.store.get(&record.id).is_none() {
                    self.state.store.update(record.clone());
                }
                self.state.store.set_hidden(&record.id, true);
                let _ = self
                    .state
                    .store
                    .mark_inactive_by_filenames(std::slice::from_ref(&record.filename));
                let message = tr!("Dispositivo oculto: {name}", "name" => record.name.clone());
                self.toast(&message);
                self.refresh_metadata();
            }
            Err(error) => {
                self.alert(&tr!("No se pudo ocultar el dispositivo"), &error);
            }
        }
    }

    fn clear_all(&mut self) {
        if self.busy {
            return;
        }
        let host = host();
        let records = self.state.store.devices();
        let installed = self.state.installed.clone();
        self.busy = true;
        self.busy_message = tr!("Eliminando todos los datos…");
        spawn_job(
            &self.tx,
            move || -> Result<(), String> {
                let filenames: Vec<String> = installed
                    .iter()
                    .filter(|rule| rule.kind == "generated")
                    .map(|rule| rule.filename.clone())
                    .collect();
                let hid_changes: Vec<HidBindingChange> = records
                    .iter()
                    .filter(|record| {
                        record.ignored && !record.vendor_id.is_empty() && !record.product_id.is_empty()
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
            Message::ClearDone,
        );
    }

    fn apply_pending(&mut self) {
        if self.busy || !self.state.has_pending() {
            return;
        }
        let preparing = self.state.pending.presets.values().any(|desired| *desired);
        self.busy = true;
        self.busy_message = if preparing {
            tr!("Preparando reglas externas…")
        } else {
            tr!("Esperando la autenticación de administrador (polkit)…")
        };
        let host = host();
        let store = self.state.store.clone();
        let pending = self.state.pending.clone();
        let connected = self.state.connected.clone();
        let hid = self.state.hid.clone();
        spawn_job(
            &self.tx,
            move || compute_apply_plan(&host, &store, &pending, &connected, &hid),
            |result| Message::Applied(Arc::new(result)),
        );
    }

    fn on_applied(&mut self, result: &Result<ApplyPlan, String>) {
        self.busy = false;
        match result {
            Ok(plan) => {
                if !plan.updated.is_empty() {
                    self.state.store.update_many(&plan.updated);
                }
                if !plan.removed.is_empty() {
                    let _ = self.state.store.mark_inactive_by_filenames(&plan.removed);
                }
                for (device_id, ignored, joystick, driver) in &plan.ignored_updates {
                    let _ = self
                        .state
                        .store
                        .set_ignored(device_id, *ignored, Some(joystick), driver);
                }
                self.state.pending = Pending::default();
                let message = plan.message.clone();
                self.toast(&message);
                self.refresh_metadata();
                self.refresh(true, false);
            }
            Err(error) => {
                self.alert(&tr!("No se pudieron aplicar los cambios"), error);
                self.refresh_metadata();
            }
        }
    }

    fn backup_filter() -> FileFilter {
        FileFilter::new(&tr!("Copias de seguridad (.tar.gz)"))
            .glob("*.tar.gz")
            .glob("*.tgz")
    }

    fn pick_export(&mut self) {
        if self.busy {
            return;
        }
        let date = udev_rule_generator_core::pycompat::now_iso();
        let date = date.get(..10).unwrap_or("backup").to_string();
        let tx = self.tx.clone();
        let title = tr!("Exportar copia de seguridad");
        let accept = tr!("Exportar");
        std::thread::spawn(move || {
            let filter = Self::backup_filter();
            let backup_name = format!("udev-rule-generator-backup-{date}.tar.gz");
            let future = async move {
                let request = SaveFileRequest::default()
                    .title(title.as_str())
                    .accept_label(accept.as_str())
                    .current_name(backup_name.as_str())
                    .filter(filter)
                    .modal(true);
                let request = request.send().await?;
                let selected = request.response()?;
                let uri = selected.uris().first().ok_or(ashpd::Error::NoResponse)?;
                uri_to_path(uri.as_str()).ok_or(ashpd::Error::NoResponse)
            };
            match block_on(future) {
                Ok(path) => {
                    let _ = tx.send(Message::ExportTo(path));
                }
                Err(error) => {
                    if !is_cancelled(&error) {
                        let _ = tx.send(Message::Error(error.to_string()));
                    }
                }
            }
        });
    }

    fn pick_import(&mut self) {
        if self.busy {
            return;
        }
        let tx = self.tx.clone();
        let title = tr!("Importar copia de seguridad");
        let accept = tr!("Importar");
        std::thread::spawn(move || {
            let filter = Self::backup_filter();
            let future = async move {
                let request = OpenFileRequest::default()
                    .title(title.as_str())
                    .accept_label(accept.as_str())
                    .filter(filter)
                    .modal(true);
                let request = request.send().await?;
                let selected = request.response()?;
                let uri = selected.uris().first().ok_or(ashpd::Error::NoResponse)?;
                uri_to_path(uri.as_str()).ok_or(ashpd::Error::NoResponse)
            };
            match block_on(future) {
                Ok(path) => {
                    let _ = tx.send(Message::ImportTo(path));
                }
                Err(error) => {
                    if !is_cancelled(&error) {
                        let _ = tx.send(Message::Error(error.to_string()));
                    }
                }
            }
        });
    }

    fn pick_preset(&mut self, preset_id: String) {
        let preset = preset_by_id(&preset_id);
        let tx = self.tx.clone();
        let title = tr!("Elegir reglas de {name}", "name" => preset.title.clone());
        std::thread::spawn(move || {
            let filter = FileFilter::new(&tr!("Archivos ZIP y TAR.GZ"))
                .glob("*.zip")
                .glob("*.tar.gz")
                .glob("*.tgz");
            let future = async move {
                let request = OpenFileRequest::default()
                    .title(title.as_str())
                    .filter(filter)
                    .modal(true);
                let request = request.send().await?;
                let selected = request.response()?;
                let uri = selected.uris().first().ok_or(ashpd::Error::NoResponse)?;
                uri_to_path(uri.as_str()).ok_or(ashpd::Error::NoResponse)
            };
            match block_on(future) {
                Ok(path) => {
                    let _ = tx.send(Message::PresetFile(preset_id, path));
                }
                Err(error) => {
                    if !is_cancelled(&error) {
                        let _ = tx.send(Message::Error(error.to_string()));
                    }
                }
            }
        });
    }

    fn export_backup(&mut self, path: PathBuf) {
        self.busy = true;
        self.busy_message = tr!("Exportando copia de seguridad…");
        let host = host();
        let mut store = self.state.store.clone();
        spawn_job(
            &self.tx,
            move || -> Result<String, String> {
                let (data, _info) = create_backup(&host, &mut store).map_err(|error| error.0)?;
                std::fs::write(&path, data).map_err(|error| error.to_string())?;
                Ok(path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default())
            },
            Message::ExportDone,
        );
    }

    fn import_backup(&mut self, path: PathBuf) {
        self.busy = true;
        self.busy_message = tr!("Importando copia de seguridad…");
        let host = host();
        let mut store = self.state.store.clone();
        spawn_job(
            &self.tx,
            move || -> Result<(usize, usize), String> {
                let data = std::fs::read(&path).map_err(|error| error.to_string())?;
                let result = import_backup(&host, &mut store, &data).map_err(|error| error.0)?;
                Ok((result.devices, result.aliases))
            },
            Message::ImportDone,
        );
    }

    fn preset_file(&mut self, preset_id: &str, path: PathBuf) {
        let preset = preset_by_id(preset_id);
        let filename = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !matches_zip_name(&preset, &filename) {
            self.alert(
                &tr!("El archivo no corresponde a este paquete"),
                &tr!(
                    "Elegí el ZIP o TAR.GZ de {name}.",
                    "name" => preset.title.clone()
                ),
            );
            return;
        }
        let toast = tr!(
            "Instalando reglas de {name}…",
            "name" => preset.title.clone()
        );
        self.toast(&toast);
        let host = host();
        spawn_job(
            &self.tx,
            move || install_preset_zip(&host, &preset, &path),
            Message::PresetInstalled,
        );
    }
}

fn is_cancelled(error: &ashpd::Error) -> bool {
    matches!(
        error,
        ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled)
    )
}

fn install_preset_zip(
    host: &Host,
    preset: &Preset,
    path: &Path,
) -> Result<(String, usize), String> {
    let data = std::fs::read(path).map_err(|error| error.to_string())?;
    if !archive_matches_preset(&data, preset) {
        return Err(tr!(
            "El contenido del archivo no corresponde a {name}.",
            "name" => preset.title.clone()
        ));
    }
    let discovery = discover_archive(&data, preset)?;
    let mut external = ExternalRules::new(None);
    let names: Vec<String> = discovery.names();
    external.store(preset, &data, &names, ".archive")?;
    let trigger = presets_trigger(std::slice::from_ref(preset));
    apply_rule_changes(host, &discovery.files, &[], &[], &[], &trigger)?;
    Ok((preset.title.clone(), names.len()))
}

/// Notificación de escritorio mediante el servicio D-Bus de notificaciones.
fn notify_device(device: &Joystick, connected: bool) {
    if device.is_ignorable() || device.vendor_id.is_empty() || device.product_id.is_empty() {
        return;
    }
    let title = if connected {
        tr!("Joystick conectado")
    } else {
        tr!("Joystick desconectado")
    };
    let display_name = device
        .display_name()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let body = format!(
        "{} · {} · {}",
        display_name,
        device.bus_label(),
        device.identifier()
    );
    std::thread::spawn(move || {
        let _ = zbus::block_on(async move {
            let connection = zbus::Connection::session().await?;
            let hints = std::collections::HashMap::<String, zbus::Variant<'_>>::new();
            let notification = (
                APP_NAME,
                0u32,
                "gamepad-symbolic",
                title,
                body,
                Vec::<String>::new(),
                hints,
                -1i32,
            );
            connection
                .call_method(
                    Some("org.freedesktop.Notifications"),
                    "/org/freedesktop/Notifications",
                    Some("org.freedesktop.Notifications"),
                    "Notify",
                    &notification,
                )
                .await?;
            Ok::<(), zbus::Error>(())
        });
    });
}
