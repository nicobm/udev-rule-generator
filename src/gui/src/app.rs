//! Estado y lógica de la aplicación COSMIC (arquitectura Elm de iced).
//!
//! Port de `gui/window.py`, `gui/device_manager.py` y de los diálogos.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

use cosmic::app::{Core, Task};
use cosmic::dialog::file_chooser::{self, FileFilter};
use cosmic::widget::{self, Toast, ToastId, Toasts};
use cosmic::{ApplicationExt, Element};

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
use udev_rule_generator_core::{FileMap, APP_ID, APP_NAME};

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
    Hide(KnownDevice),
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
    Tick,
    Noop,
    CheckTheme,
    ThemePreference(Option<bool>),
    WindowMinimize,
    WindowMaximize,
    WindowClose,
    Error(String),
    ToastClosed(ToastId),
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
    OpenDeviceTest(Joystick),
}

/// Ejecuta `job` en un hilo y entrega el resultado como mensaje.
fn job<T, F, M>(work: F, map: M) -> Task<Message>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
    M: FnOnce(T) -> Message + Send + 'static,
{
    cosmic::task::future(async move {
        let (sender, receiver) = cosmic::iced::futures::channel::oneshot::channel::<T>();
        std::thread::spawn(move || {
            let _ = sender.send(work());
        });
        match receiver.await {
            Ok(value) => map(value),
            Err(_) => Message::Noop,
        }
    })
}

pub fn host() -> Host {
    Host::system()
}

pub struct App {
    pub core: Core,
    pub state: State,
    pub external: ExternalRules,
    pub toasts: Toasts<Message>,
    pub dialog: Option<Dialog>,
    pub page: Option<ContextPage>,
    pub rules_test: Option<Arc<Vec<RulesTestResult>>>,
    pub device_test: Option<DeviceTest>,
    pub busy: bool,
    pub busy_message: String,
    monitor: Option<UdevMonitor>,
    monitor_dirty: Arc<AtomicBool>,
    detecting: bool,
    generation: u64,
    ticks: u32,
    watch_theme: bool,
    dark_theme: bool,
    portal_preference: Option<bool>,
}

impl cosmic::Application for App {
    type Executor = cosmic::executor::Default;
    type Flags = system_theme::InitialTheme;
    type Message = Message;

    const APP_ID: &'static str = APP_ID;

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, flags: Self::Flags) -> (Self, Task<Self::Message>) {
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
            core,
            state: State::new(),
            external: ExternalRules::new(None),
            toasts: Toasts::new(Message::ToastClosed),
            dialog: None,
            page: None,
            rules_test: None,
            device_test: None,
            busy: false,
            busy_message: String::new(),
            monitor,
            monitor_dirty,
            detecting: false,
            generation: 0,
            ticks: 0,
            watch_theme: flags.watch,
            dark_theme: flags.dark,
            portal_preference: None,
        };
        app.core.window.show_close = false;
        app.core.window.show_maximize = false;
        app.core.window.show_minimize = false;
        app.set_header_title(tr!(APP_NAME));
        let title = app
            .core
            .main_window_id()
            .map(|id| app.set_window_title(tr!(APP_NAME), id))
            .unwrap_or_else(Task::none);
        let mut tasks = vec![title, app.refresh(false, true), app.refresh_metadata()];
        if flags.watch {
            tasks.push(cosmic::task::future(async {
                Message::ThemePreference(system_theme::portal_preference().await)
            }));
        }
        match std::env::var("UDEV_RULE_GENERATOR_GUI_OPEN").as_deref() {
            Ok("hidden") => tasks.push(app.open_page(ContextPage::Hidden)),
            Ok("installed") => tasks.push(app.open_page(ContextPage::Installed)),
            Ok("test") => tasks.push(app.open_page(ContextPage::RulesTest)),
            _ => {}
        }
        (app, Task::batch(tasks))
    }

    fn header_end(&self) -> Vec<Element<'_, Self::Message>> {
        let maximize_icon = if self.core.window.is_maximized {
            "window-restore-symbolic"
        } else {
            "window-maximize-symbolic"
        };
        vec![
            widget::button::icon(crate::views::icon_handle("open-menu-symbolic"))
                .padding(8)
                .class(cosmic::theme::Button::HeaderBar)
                .on_press(Message::ShowPage(ContextPage::Menu))
                .into(),
            widget::button::icon(crate::views::icon_handle("window-minimize-symbolic"))
                .padding(8)
                .class(cosmic::theme::Button::HeaderBar)
                .on_press(Message::WindowMinimize)
                .into(),
            widget::button::icon(crate::views::icon_handle(maximize_icon))
                .padding(8)
                .class(cosmic::theme::Button::HeaderBar)
                .on_press(Message::WindowMaximize)
                .into(),
            widget::button::icon(crate::views::icon_handle("window-close-symbolic"))
                .padding(8)
                .class(cosmic::theme::Button::HeaderBar)
                .on_press(Message::WindowClose)
                .into(),
        ]
    }

    fn view(&self) -> Element<'_, Self::Message> {
        self.view_main_content()
    }

    fn footer(&self) -> Option<Element<'_, Self::Message>> {
        self.view_footer()
    }

    fn dialog(&self) -> Option<Element<'_, Self::Message>> {
        self.view_dialog()
    }

    fn context_drawer(&self) -> widget::ContextDrawer<'_, Self::Message> {
        self.view_context_drawer()
    }

    fn on_escape(&mut self) -> Task<Self::Message> {
        if self.dialog.is_some() {
            self.dialog = None;
        } else if self.page.is_some() {
            return self.update(Message::CloseContext);
        }
        Task::none()
    }

    fn on_context_drawer(&mut self) -> Task<Self::Message> {
        if !self.core.show_context() {
            self.page = None;
            self.device_test = None;
        }
        Task::none()
    }

    fn subscription(&self) -> cosmic::iced::Subscription<Self::Message> {
        let mut subscriptions = vec![
            cosmic::iced::time::every(Duration::from_millis(100)).map(|_| Message::Tick),
        ];
        if self.watch_theme {
            subscriptions.push(
                cosmic::iced::time::every(Duration::from_secs(5))
                    .map(|_| Message::CheckTheme),
            );
        }
        cosmic::iced::Subscription::batch(subscriptions)
    }

    fn update(&mut self, message: Self::Message) -> Task<Self::Message> {
        match message {
            Message::Noop => {}
            Message::Tick => return self.on_tick(),
            Message::CheckTheme => return self.check_theme(),
            Message::ThemePreference(preference) => {
                self.portal_preference = preference;
                return self.sync_theme();
            }
            Message::WindowMinimize => return self.core.minimize(None),
            Message::WindowMaximize => return self.core.toggle_maximize(None),
            Message::WindowClose => {
                return self
                    .core
                    .main_window_id()
                    .map(cosmic::iced::window::close)
                    .unwrap_or_else(Task::none);
            }
            Message::Error(error) => {
                self.busy = false;
                self.dialog = Some(Dialog::Alert {
                    heading: tr!("Error"),
                    body: error,
                });
            }
            Message::ToastClosed(id) => self.toasts.remove(id),
            Message::Detected(generation, notify, detection, steam) => {
                return self.on_detected(generation, notify, &detection, steam);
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
            Message::Apply => return self.apply_pending(),
            Message::Applied(result) => return self.on_applied(&result),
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
            Message::DialogConfirm => return self.confirm_dialog(),
            Message::HideDone(result) => return self.on_hide_done(result),
            Message::ConnectionDone(result, connected) => match result {
                Ok(()) => {
                    let text = if connected {
                        tr!("Dispositivo desconectado")
                    } else {
                        tr!("Dispositivo conectado")
                    };
                    return Task::batch([self.toast(&text), self.refresh(true, false)]);
                }
                Err(error) => {
                    self.alert(&tr!("No se pudo cambiar la conexión del dispositivo"), &error)
                }
            },
            Message::RuleRemoved(result) => match result {
                Ok(result) => {
                    let _ = self.state.store.mark_inactive_by_filenames(&result.filenames);
                    let mut tasks = Vec::new();
                    for filename in &result.filenames {
                        tasks.push(self.toast(&tr!(
                            "Regla eliminada: {filename}",
                            "filename" => filename.clone()
                        )));
                    }
                    tasks.push(self.refresh_metadata());
                    return Task::batch(tasks);
                }
                Err(error) => self.alert(&tr!("No se pudo eliminar la regla"), &error),
            },
            Message::ClearDone(result) => {
                self.busy = false;
                match result {
                    Ok(()) => {
                        let _ = self.state.store.clear_all();
                        self.state.pending = Pending::default();
                        return Task::batch([
                            self.toast(&tr!("Todos los datos fueron eliminados.")),
                            self.refresh_metadata(),
                            self.refresh(true, false),
                        ]);
                    }
                    Err(error) => {
                        self.alert(&tr!("No se pudieron eliminar todos los datos"), &error)
                    }
                }
            }
            Message::ShowPage(page) => return self.open_page(page),
            Message::CloseContext => {
                self.core.set_show_context(false);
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
                return self.toast(&tr!("Dispositivo desocultado: {name}", "name" => name));
            }
            Message::ExportPick => return self.pick_export(),
            Message::ImportPick => return self.pick_import(),
            Message::PresetPick(id) => return self.pick_preset(id),
            Message::ExportTo(path) => return self.export_backup(path),
            Message::ImportTo(path) => return self.import_backup(path),
            Message::PresetFile(id, path) => return self.preset_file(&id, path),
            Message::ExportDone(result) => {
                self.busy = false;
                match result {
                    Ok(filename) => {
                        return Task::batch([
                            self.toast(&tr!(
                                "Copia de seguridad exportada: {filename}",
                                "filename" => filename
                            )),
                            self.refresh_metadata(),
                        ]);
                    }
                    Err(error) => {
                        self.alert(&tr!("No se pudo exportar la copia de seguridad"), &error)
                    }
                }
            }
            Message::ImportDone(result) => {
                self.busy = false;
                match result {
                    Ok((devices, aliases)) => {
                        self.state.store.load();
                        return Task::batch([
                            self.refresh_metadata(),
                            self.refresh(true, false),
                            self.toast(&tr!(
                                "Datos importados: {devices} dispositivos y {aliases} alias. Ninguna regla fue activada.",
                                "devices" => devices,
                                "aliases" => aliases
                            )),
                        ]);
                    }
                    Err(error) => {
                        self.alert(&tr!("No se pudo importar la copia de seguridad"), &error)
                    }
                }
            }
            Message::PresetInstalled(result) => match result {
                Ok((title, count)) => {
                    self.external = ExternalRules::new(None);
                    return Task::batch([
                        self.toast(&tr!(
                            "Reglas de {name} instaladas ({count} archivos).",
                            "name" => title,
                            "count" => count
                        )),
                        self.refresh_metadata(),
                    ]);
                }
                Err(error) => self.alert(&tr!("No se pudieron instalar las reglas"), &error),
            },
            Message::RulesTestDone(results) => self.rules_test = Some(results),
            Message::OpenDeviceTest(device) => self.open_device_test(&device),
        }
        Task::none()
    }

    fn on_app_exit(&mut self) -> Option<Self::Message> {
        if let Some(monitor) = self.monitor.as_mut() {
            monitor.stop();
        }
        None
    }
}

impl App {
    pub fn toast(&mut self, message: &str) -> Task<Message> {
        self.toasts
            .push(Toast::new(message.to_string()))
            .map(cosmic::Action::App)
    }

    pub fn alert(&mut self, heading: &str, body: &str) {
        self.busy = false;
        self.dialog = Some(Dialog::Alert {
            heading: heading.to_string(),
            body: body.to_string(),
        });
    }

    fn check_theme(&mut self) -> Task<Message> {
        if !self.watch_theme {
            return Task::none();
        }
        cosmic::task::future(async {
            Message::ThemePreference(system_theme::portal_preference().await)
        })
    }

    fn sync_theme(&mut self) -> Task<Message> {
        if !self.watch_theme {
            return Task::none();
        }
        let Some(dark) = self
            .portal_preference
            .or_else(system_theme::local_preference)
        else {
            return Task::none();
        };
        if self.dark_theme == dark {
            return Task::none();
        }
        self.dark_theme = dark;
        cosmic::command::set_theme::<Message>(if dark {
            cosmic::Theme::dark()
        } else {
            cosmic::Theme::light()
        })
    }

    fn on_tick(&mut self) -> Task<Message> {
        self.ticks = self.ticks.wrapping_add(1);
        self.drain_device_test();
        let mut tasks = Vec::new();
        if self.monitor_dirty.swap(false, Ordering::SeqCst) {
            tasks.push(self.refresh(true, true));
        } else if self.monitor.is_some() && self.ticks % 50 == 0 {
            tasks.push(self.refresh(true, true));
        }
        Task::batch(tasks)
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

    // --- Detección ---

    pub fn refresh(&mut self, silent: bool, notify: bool) -> Task<Message> {
        if !silent && self.detecting {
            return Task::none();
        }
        self.generation += 1;
        self.detecting = true;
        let generation = self.generation;
        let host = host();
        job(
            move || {
                let detection = detect_state(&host);
                let steam = steam_running(&host);
                (detection, steam)
            },
            move |(detection, steam)| {
                Message::Detected(generation, notify, Arc::new(detection), steam)
            },
        )
    }

    fn on_detected(
        &mut self,
        generation: u64,
        notify: bool,
        detection: &Detection,
        steam: bool,
    ) -> Task<Message> {
        self.detecting = false;
        if generation != self.generation {
            return Task::none();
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
        self.refresh_metadata()
    }

    pub fn refresh_metadata(&mut self) -> Task<Message> {
        let host = host();
        job(
            move || (list_installed_rules(&host), uinput_available(&host)),
            |data| Message::Metadata(Arc::new(data)),
        )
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

    // --- Paneles ---

    fn open_page(&mut self, page: ContextPage) -> Task<Message> {
        self.device_test = None;
        let mut task = Task::none();
        match &page {
            ContextPage::Installed => task = self.refresh_metadata(),
            ContextPage::RulesTest => {
                self.rules_test = None;
                task = self.run_rules_test();
            }
            _ => {}
        }
        self.page = Some(page);
        self.core.set_show_context(true);
        task
    }

    fn run_rules_test(&mut self) -> Task<Message> {
        let host = host();
        job(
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
        )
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
        self.core.set_show_context(true);
    }

    // --- Diálogos ---

    fn confirm_dialog(&mut self) -> Task<Message> {
        let Some(dialog) = self.dialog.take() else {
            return Task::none();
        };
        match dialog {
            Dialog::Alert { .. } => Task::none(),
            Dialog::Alias { id, name, input } => {
                let text = input.trim().to_string();
                let result = if text.is_empty() {
                    self.state.store.clear_alias(&id)
                } else {
                    self.state.store.set_alias(&id, &text)
                };
                match result {
                    Ok(()) => self.toast(&tr!(
                        "Alias guardado: {name} → {alias}",
                        "name" => name,
                        "alias" => text
                    )),
                    Err(error) => {
                        self.alert(&tr!("No se pudo guardar el alias"), &error);
                        Task::none()
                    }
                }
            }
            Dialog::Hide(record) => {
                let host = host();
                let filename = record.filename.clone();
                let remove = record.active && !filename.is_empty();
                self.state.pending_hide = Some(record);
                job(
                    move || -> Result<(), String> {
                        if remove {
                            remove_rule_files(&host, std::slice::from_ref(&filename))?;
                        }
                        Ok(())
                    },
                    Message::HideDone,
                )
            }
            Dialog::Connection {
                sysname,
                authorized,
                ..
            } => {
                let host = host();
                job(
                    move || set_usb_connection(&host, &sysname, !authorized, "/sys/bus/usb/devices"),
                    move |result| Message::ConnectionDone(result, authorized),
                )
            }
            Dialog::RemoveRule(rule) => {
                let host = host();
                job(
                    move || remove_rule_files(&host, std::slice::from_ref(&rule.filename)),
                    Message::RuleRemoved,
                )
            }
            Dialog::ClearAll => self.clear_all(),
        }
    }

    fn on_hide_done(&mut self, result: Result<(), String>) -> Task<Message> {
        let Some(record) = self.state.pending_hide.take() else {
            return Task::none();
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
                Task::batch([
                    self.toast(&tr!("Dispositivo oculto: {name}", "name" => record.name.clone())),
                    self.refresh_metadata(),
                ])
            }
            Err(error) => {
                self.alert(&tr!("No se pudo ocultar el dispositivo"), &error);
                Task::none()
            }
        }
    }

    fn clear_all(&mut self) -> Task<Message> {
        if self.busy {
            return Task::none();
        }
        let host = host();
        let records = self.state.store.devices();
        let installed = self.state.installed.clone();
        self.busy = true;
        self.busy_message = tr!("Eliminando todos los datos…");
        job(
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
        )
    }

    // --- Aplicar cambios ---

    fn apply_pending(&mut self) -> Task<Message> {
        if self.busy || !self.state.has_pending() {
            return Task::none();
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
        job(
            move || compute_apply_plan(&host, &store, &pending, &connected, &hid),
            |result| Message::Applied(Arc::new(result)),
        )
    }

    fn on_applied(&mut self, result: &Result<ApplyPlan, String>) -> Task<Message> {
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
                Task::batch([
                    self.toast(&plan.message),
                    self.refresh_metadata(),
                    self.refresh(true, false),
                ])
            }
            Err(error) => {
                self.alert(&tr!("No se pudieron aplicar los cambios"), error);
                self.refresh_metadata()
            }
        }
    }

    // --- Archivos ---

    fn backup_filter() -> FileFilter {
        FileFilter::new(&tr!("Copias de seguridad (.tar.gz)"))
            .glob("*.tar.gz")
            .glob("*.tgz")
    }

    fn pick_export(&mut self) -> Task<Message> {
        if self.busy {
            return Task::none();
        }
        let date = udev_rule_generator_core::pycompat::now_iso();
        let date = date.get(..10).unwrap_or("backup").to_string();
        cosmic::task::future(async move {
            let dialog = file_chooser::save::Dialog::new()
                .title(tr!("Exportar copia de seguridad"))
                .accept_label(tr!("Exportar"))
                .file_name(format!("udev-rule-generator-backup-{date}.tar.gz"))
                .filter(Self::backup_filter());
            match dialog.save_file().await {
                Ok(response) => match response.url().and_then(|url| url.to_file_path().ok()) {
                    Some(path) => Message::ExportTo(path),
                    None => Message::Noop,
                },
                Err(file_chooser::Error::Cancelled) => Message::Noop,
                Err(error) => Message::Error(error.to_string()),
            }
        })
    }

    fn pick_import(&mut self) -> Task<Message> {
        if self.busy {
            return Task::none();
        }
        cosmic::task::future(async move {
            let dialog = file_chooser::open::Dialog::new()
                .title(tr!("Importar copia de seguridad"))
                .accept_label(tr!("Importar"))
                .filter(Self::backup_filter());
            match dialog.open_file().await {
                Ok(response) => match response.url().to_file_path() {
                    Ok(path) => Message::ImportTo(path),
                    Err(()) => Message::Noop,
                },
                Err(file_chooser::Error::Cancelled) => Message::Noop,
                Err(error) => Message::Error(error.to_string()),
            }
        })
    }

    fn pick_preset(&mut self, preset_id: String) -> Task<Message> {
        let preset = preset_by_id(&preset_id);
        cosmic::task::future(async move {
            let filter = FileFilter::new(&tr!("Archivos ZIP y TAR.GZ"))
                .glob("*.zip")
                .glob("*.tar.gz")
                .glob("*.tgz");
            let dialog = file_chooser::open::Dialog::new()
                .title(tr!("Elegir reglas de {name}", "name" => preset.title.clone()))
                .filter(filter);
            match dialog.open_file().await {
                Ok(response) => match response.url().to_file_path() {
                    Ok(path) => Message::PresetFile(preset_id, path),
                    Err(()) => Message::Noop,
                },
                Err(file_chooser::Error::Cancelled) => Message::Noop,
                Err(error) => Message::Error(error.to_string()),
            }
        })
    }

    fn export_backup(&mut self, path: PathBuf) -> Task<Message> {
        self.busy = true;
        self.busy_message = tr!("Exportando copia de seguridad…");
        let host = host();
        let mut store = self.state.store.clone();
        job(
            move || -> Result<String, String> {
                let (data, _info) = create_backup(&host, &mut store).map_err(|error| error.0)?;
                std::fs::write(&path, data).map_err(|error| error.to_string())?;
                Ok(path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default())
            },
            Message::ExportDone,
        )
    }

    fn import_backup(&mut self, path: PathBuf) -> Task<Message> {
        self.busy = true;
        self.busy_message = tr!("Importando copia de seguridad…");
        let host = host();
        let mut store = self.state.store.clone();
        job(
            move || -> Result<(usize, usize), String> {
                let data = std::fs::read(&path).map_err(|error| error.to_string())?;
                let result = import_backup(&host, &mut store, &data).map_err(|error| error.0)?;
                Ok((result.devices, result.aliases))
            },
            Message::ImportDone,
        )
    }

    fn preset_file(&mut self, preset_id: &str, path: PathBuf) -> Task<Message> {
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
            return Task::none();
        }
        let toast = self.toast(&tr!(
            "Instalando reglas de {name}…",
            "name" => preset.title.clone()
        ));
        let host = host();
        Task::batch([
            toast,
            job(
                move || install_preset_zip(&host, &preset, &path),
                Message::PresetInstalled,
            ),
        ])
    }
}

fn install_preset_zip(
    host: &Host,
    preset: &Preset,
    path: &std::path::Path,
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
