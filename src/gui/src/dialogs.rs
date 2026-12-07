//! Diálogos de la GUI: ocultos, reglas instaladas, test de reglas, emoji y
//! prueba de botones.
//!
//! Port de `gui/hidden_dialog.py`, `gui/installed_dialog.py`,
//! `gui/rules_test_dialog.py`, `gui/device_test_dialog.py` y
//! `gui/emoji_dialog.py`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;

use crate::adw;
use adw::prelude::*;

use udev_rule_generator_core::devices::{detect_joysticks, parse_udev_properties, Joystick};
use udev_rule_generator_core::installed::{list_installed_rules, InstalledRule};
use udev_rule_generator_core::privileged::remove_rule_files;
use udev_rule_generator_core::tr;
use udev_rule_generator_core::userconfig::device_identity;

use crate::util::{alert, markup_escape, spawn_job};
use crate::window::{host, Ui};

const EMOJI_CANDIDATES: &[&str] = &[
    "controller-symbolic",
    "joystick-symbolic",
    "nintendo-switch-symbolic",
    "playstation-symbolic",
    "xbox-symbolic",
    "steam-symbolic",
    "headset-symbolic",
    "vr-symbolic",
    "dpad-symbolic",
    "trophy-symbolic",
    "dice-5-symbolic",
    "pc-display-symbolic",
    "motherboard-symbolic",
    "gpu-card-symbolic",
    "cpu-symbolic",
    "usb-drive-symbolic",
    "usb-plug-symbolic",
    "webcam-symbolic",
    "mouse-symbolic",
    "keyboard-symbolic",
    "input-gaming-symbolic",
    "applications-games-symbolic",
    "input-keyboard-symbolic",
    "input-mouse-symbolic",
    "input-tablet-symbolic",
    "input-touchpad-symbolic",
    "input-dialpad-symbolic",
    "audio-headphones-symbolic",
    "audio-input-microphone-symbolic",
    "multimedia-player-apple-ipod-touch-symbolic",
    "tablet-symbolic",
    "media-playback-start-symbolic",
    "media-playback-pause-symbolic",
    "media-skip-forward-symbolic",
    "media-skip-backward-symbolic",
    "media-eject-symbolic",
    "camera-photo-symbolic",
    "camera-video-symbolic",
    "video-display-symbolic",
    "computer-symbolic",
    "phone-symbolic",
    "tv-symbolic",
    "printer-symbolic",
    "scanner-symbolic",
    "drive-harddisk-symbolic",
    "drive-removable-media-symbolic",
    "folder-symbolic",
    "folder-download-symbolic",
    "folder-music-symbolic",
    "folder-pictures-symbolic",
    "folder-videos-symbolic",
    "text-x-generic-symbolic",
    "document-open-symbolic",
    "utilities-terminal-symbolic",
    "system-run-symbolic",
    "system-shutdown-symbolic",
    "device-power-symbolic",
    "preferences-system-symbolic",
    "view-grid-symbolic",
    "view-list-symbolic",
    "starred-symbolic",
    "non-starred-symbolic",
    "emblem-important-symbolic",
    "face-smile-symbolic",
    "face-cool-symbolic",
    "face-angel-symbolic",
    "weather-clear-symbolic",
    "weather-few-clouds-symbolic",
    "weather-storm-symbolic",
    "weather-snow-symbolic",
    "battery-good-symbolic",
    "battery-full-symbolic",
    "network-wireless-symbolic",
    "bluetooth-symbolic",
    "bluetooth-active-symbolic",
    "audio-volume-high-symbolic",
    "microphone-sensitivity-high-symbolic",
    "alarm-symbolic",
    "user-home-symbolic",
    "user-trash-symbolic",
];

fn dialog_window(ui: &Rc<Ui>, title: &str, width: i32, height: i32) -> adw::Window {
    let window = adw::Window::builder()
        .transient_for(&ui.window)
        .modal(true)
        .title(title)
        .default_width(width)
        .default_height(height)
        .build();
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    let window_title = adw::WindowTitle::new(title, "");
    header.set_title_widget(Some(&window_title));
    toolbar.add_top_bar(&header);
    let page = adw::PreferencesPage::new();
    page.set_vexpand(true);
    toolbar.set_content(Some(&page));
    window.set_content(Some(&toolbar));
    window
}

fn clear_group(group: &adw::PreferencesGroup, rows: &RefCell<Vec<adw::ActionRow>>) {
    let previous: Vec<adw::ActionRow> = rows.borrow_mut().drain(..).collect();
    for row in previous {
        group.remove(&row);
    }
}

type ReloadFn = Rc<dyn Fn()>;
type ReloadHolder = Rc<RefCell<Option<ReloadFn>>>;
type PopulateFn = Rc<dyn Fn(Vec<InstalledRule>)>;
type PopulateHolder = Rc<RefCell<Option<PopulateFn>>>;
type RulesTestResult = (Joystick, Option<HashMap<String, String>>, Option<String>);

pub fn show_hidden_dialog(ui: &Rc<Ui>) {
    if let Some(previous) = ui.hidden_dialog.borrow_mut().take() {
        previous.destroy();
    }
    let window = dialog_window(ui, &tr!("Dispositivos ocultos"), 520, 420);
    let page = window
        .content()
        .and_then(|content| content.downcast::<adw::ToolbarView>().ok())
        .and_then(|toolbar| toolbar.content())
        .and_then(|content| content.downcast::<adw::PreferencesPage>().ok())
        .expect("página de preferencias");
    let group = adw::PreferencesGroup::new();
    page.add(&group);
    window.present();
    let rows: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::new(RefCell::new(Vec::new()));

    let ui_clone = Rc::clone(ui);
    *ui.hidden_dialog.borrow_mut() = Some(window.clone());

    let reload_holder: ReloadHolder = Rc::new(RefCell::new(None));
    let reload: ReloadFn = {
        let ui = Rc::clone(&ui_clone);
        let group = group.clone();
        let holder = Rc::clone(&reload_holder);
        let rows = Rc::clone(&rows);
        Rc::new(move || {
            clear_group(&group, &rows);
            let hidden: Vec<_> = ui
                .state
                .borrow()
                .store
                .devices()
                .into_iter()
                .filter(|device| device.hidden)
                .collect();
            if hidden.is_empty() {
                group.set_description(Some(&tr!("No hay dispositivos ocultos")));
                return;
            }
            group.set_description(Some(&tr!(
                "Dispositivos que no se muestran en la ventana principal."
            )));
            for device in hidden {
                let state = if device.active {
                    tr!("Activa")
                } else {
                    tr!("Desactivada")
                };
                let alias = ui.state.borrow().store.alias_for(&device.id);
                let title = if alias.is_empty() {
                    device.name.clone()
                } else {
                    alias
                };
                let row = adw::ActionRow::builder()
                    .title(markup_escape(&title))
                    .subtitle(markup_escape(&format!(
                        "{} · {} · {}",
                        device.bus_label(),
                        device.identifier(),
                        state
                    )))
                    .build();
                row.set_activatable(false);
                row.add_css_class("device-card");
                let show = gtk::Button::builder()
                    .icon_name("view-reveal-symbolic")
                    .tooltip_text(tr!("Mostrar de nuevo"))
                    .valign(gtk::Align::Center)
                    .build();
                show.add_css_class("flat");
                {
                    let ui = Rc::clone(&ui);
                    let device = device.clone();
                    let _group = group.clone();
                    let reload = holder.borrow().clone().expect("recarga");
                    show.connect_clicked(move |_| {
                        let mut state = ui.state.borrow_mut();
                        state.store.set_hidden(&device.id, false);
                        drop(state);
                        reload();
                        ui.reload();
                        ui.toast(&tr!(
                            "Dispositivo desocultado: {name}",
                            "name" => device.name.clone()
                        ));
                    });
                }
                row.add_suffix(&show);
                group.add(&row);
                rows.borrow_mut().push(row);
            }
        })
    };
    *reload_holder.borrow_mut() = Some(Rc::clone(&reload));
    reload();
}

pub fn show_installed(ui: &Rc<Ui>) {
    if let Some(previous) = ui.installed_dialog.borrow_mut().take() {
        previous.destroy();
    }
    let window = dialog_window(ui, &tr!("Reglas instaladas"), 720, 680);
    let page = window
        .content()
        .and_then(|content| content.downcast::<adw::ToolbarView>().ok())
        .and_then(|toolbar| toolbar.content())
        .and_then(|content| content.downcast::<adw::PreferencesPage>().ok())
        .expect("página de preferencias");
    let group = adw::PreferencesGroup::new();
    group.set_title(&tr!("Reglas instaladas"));
    group.set_description(Some(&tr!(
        "Podés eliminar una regla y udev se recargará automáticamente."
    )));
    page.add(&group);
    window.present();
    *ui.installed_dialog.borrow_mut() = Some(window.clone());
    let rows: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::new(RefCell::new(Vec::new()));

    let populate_holder: PopulateHolder = Rc::new(RefCell::new(None));
    let populate: PopulateFn = {
        let ui = Rc::clone(ui);
        let group = group.clone();
        let holder = Rc::clone(&populate_holder);
        let rows = Rc::clone(&rows);
        Rc::new(move |rules: Vec<InstalledRule>| {
            clear_group(&group, &rows);
            if rules.is_empty() {
                group.set_description(Some(&tr!(
                    "No hay reglas administradas. Cuando instales una regla desde esta aplicación va a aparecer acá, con la opción de eliminarla."
                )));
                return;
            }
            group.set_description(Some(&tr!(
                "Podés eliminar una regla y udev se recargará automáticamente."
            )));
            for rule in rules {
                let kind = if rule.kind == "generated" {
                    tr!("generada")
                } else {
                    tr!("preconfigurada")
                };
                let mut subtitle = format!("{} · {}", rule.title, kind);
                if !rule.source.is_empty() {
                    subtitle = format!("{subtitle} · {}", rule.source);
                }
                let row = adw::ActionRow::builder()
                    .title(&rule.filename)
                    .subtitle(markup_escape(&subtitle))
                    .build();
                row.set_activatable(false);
                let delete = gtk::Button::builder()
                    .icon_name("user-trash-symbolic")
                    .tooltip_text(&tr!(
                        "Eliminar {filename}",
                        "filename" => rule.filename.clone()
                    ))
                    .valign(gtk::Align::Center)
                    .build();
                delete.add_css_class("flat");
                delete.add_css_class("destructive-action");
                {
                    let ui = Rc::clone(&ui);
                    let rule = rule.clone();
                    let populate = holder.borrow().clone().expect("poblado");
                    delete.connect_clicked(move |_| {
                        confirm_remove_rule(&ui, &rule, Rc::clone(&populate));
                    });
                }
                row.add_suffix(&delete);
                group.add(&row);
                rows.borrow_mut().push(row);
            }
        })
    };

    *populate_holder.borrow_mut() = Some(Rc::clone(&populate));
    let host = host();
    let populate_clone = Rc::clone(&populate);
    spawn_job(
        move || list_installed_rules(&host),
        move |rules: Vec<InstalledRule>| populate_clone(rules),
    );
}

fn confirm_remove_rule(ui: &Rc<Ui>, rule: &InstalledRule, populate: PopulateFn) {
    let dialog = adw::AlertDialog::builder()
        .heading(tr!("¿Eliminar la regla?"))
        .body(tr!(
            "Se eliminará /etc/udev/rules.d/{filename} y se recargará udev.  Esta acción necesita autenticación de administrador.",
            "filename" => rule.filename.clone()
        ))
        .build();
    dialog.add_response("cancel", &tr!("Cancelar"));
    dialog.add_response("remove", &tr!("Eliminar"));
    dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    {
        let ui = Rc::clone(ui);
        let rule = rule.clone();
        let populate = Rc::clone(&populate);
        dialog.connect_response(None, move |_, response| {
            if response != "remove" {
                return;
            }
            let ui = Rc::clone(&ui);
            let rule = rule.clone();
            let populate = Rc::clone(&populate);
            let host = host();
            spawn_job(
                move || remove_rule_files(&host, std::slice::from_ref(&rule.filename)),
                {
                    let ui = Rc::clone(&ui);
                    let populate = Rc::clone(&populate);
                    move |result: Result<
                        udev_rule_generator_core::privileged::InstallResult,
                        String,
                    >| match result {
                        Ok(result) => {
                            {
                                let mut state = ui.state.borrow_mut();
                                let _ = state.store.mark_inactive_by_filenames(&result.filenames);
                            }
                            for filename in &result.filenames {
                                ui.toast(&tr!(
                                    "Regla eliminada: {filename}",
                                    "filename" => filename.clone()
                                ));
                            }
                            let host_ref = crate::window::host();
                            let populate_ok = Rc::clone(&populate);
                            spawn_job(
                                move || list_installed_rules(&host_ref),
                                move |rules| populate_ok(rules),
                            );
                            ui.refresh_metadata();
                        }
                        Err(error) => alert(
                            Some(ui.window.upcast_ref()),
                            &tr!("No se pudo eliminar la regla"),
                            &error,
                        ),
                    }
                },
            );
        });
    }
    dialog.present(Some(&ui.window));
}

pub fn show_rules_test(ui: &Rc<Ui>) {
    if let Some(previous) = ui.test_dialog.borrow_mut().take() {
        previous.destroy();
    }
    let window = dialog_window(ui, &tr!("Test de reglas"), 640, 480);
    let page = window
        .content()
        .and_then(|content| content.downcast::<adw::ToolbarView>().ok())
        .and_then(|toolbar| toolbar.content())
        .and_then(|content| content.downcast::<adw::PreferencesPage>().ok())
        .expect("página de preferencias");
    let group = adw::PreferencesGroup::new();
    group.set_description(Some(&tr!(
        "Comprobación de las reglas udev de los mandos conectados."
    )));
    page.add(&group);
    window.present();
    *ui.test_dialog.borrow_mut() = Some(window.clone());
    let rows: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::new(RefCell::new(Vec::new()));

    let loading = adw::ActionRow::builder()
        .title(tr!("Probando reglas…"))
        .build();
    let spinner = gtk::Spinner::new();
    spinner.set_valign(gtk::Align::Center);
    spinner.start();
    loading.add_suffix(&spinner);
    group.add(&loading);
    rows.borrow_mut().push(loading.clone());

    let ui_clone = Rc::clone(ui);
    let host = host();
    spawn_job(
        move || -> Vec<RulesTestResult> {
            let devices = detect_joysticks(&host);
            let mut results = Vec::new();
            for device in devices {
                let target = device
                    .js_devices
                    .first()
                    .or_else(|| device.event_devices.first());
                let Some(target) = target else {
                    results.push((device, None, Some(tr!("No tiene nodo de entrada visible."))));
                    continue;
                };
                let argv = vec![
                    "udevadm".to_string(),
                    "info".to_string(),
                    "--query=property".to_string(),
                    "--name".to_string(),
                    target.clone(),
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
        {
            let ui = Rc::clone(&ui_clone);
            let group = group.clone();
            let rows = Rc::clone(&rows);
            move |results: Vec<RulesTestResult>| {
                let _ = loading;
                clear_group(&group, &rows);
                if results.is_empty() {
                    group.set_description(Some(&tr!("No hay mandos conectados para probar.")));
                    return;
                }
                group.set_description(Some(&tr!(
                    "Comprobación de las reglas udev de los mandos conectados."
                )));
                for (device, properties, error) in results {
                    let alias = ui.state.borrow().store.alias_for(&device_identity(&device));
                    let display_name = if alias.is_empty() {
                        device.display_name()
                    } else {
                        alias
                    };
                    let subtitle = if let Some(error) = error {
                        error
                    } else {
                        let properties = properties.unwrap_or_default();
                        let tags = properties
                            .get("CURRENT_TAGS")
                            .or_else(|| properties.get("TAGS"))
                            .cloned()
                            .unwrap_or_default();
                        let has_uaccess = tags.split(':').any(|tag| tag == "uaccess");
                        let id_joystick = matches!(
                            properties
                                .get("ID_INPUT_JOYSTICK")
                                .map(|value| value.to_lowercase())
                                .as_deref(),
                            Some("1") | Some("true") | Some("yes")
                        );
                        let record = ui.state.borrow().store.get(&device_identity(&device));
                        let rule_state = match record {
                            None => tr!("Sin regla guardada"),
                            Some(record) if record.active => tr!("Regla activa"),
                            Some(_) => tr!("Regla desactivada"),
                        };
                        let node = device
                            .js_devices
                            .first()
                            .or_else(|| device.event_devices.first())
                            .map(|node| node.rsplit('/').next().unwrap_or("").to_string())
                            .unwrap_or_else(|| tr!("sin nodo"));
                        [
                            device.bus_label(),
                            device.identifier(),
                            node,
                            tr!(
                                "ID_INPUT_JOYSTICK: {value}",
                                "value" => if id_joystick { tr!("sí") } else { tr!("no") }
                            ),
                            tr!(
                                "uaccess: {value}",
                                "value" => if has_uaccess { tr!("sí") } else { tr!("no") }
                            ),
                            rule_state,
                        ]
                        .join(" · ")
                    };
                    let row = adw::ActionRow::builder()
                        .title(markup_escape(&display_name))
                        .subtitle(markup_escape(&subtitle))
                        .build();
                    row.set_activatable(false);
                    let test = gtk::Button::with_label(&tr!("Probar botones"));
                    test.add_css_class("flat");
                    test.set_valign(gtk::Align::Center);
                    if device.event_devices.is_empty() {
                        test.set_sensitive(false);
                        test.set_tooltip_text(Some(&tr!(
                            "No hay un nodo event visible para este dispositivo."
                        )));
                    } else {
                        let ui = Rc::clone(&ui);
                        let device = device.clone();
                        test.connect_clicked(move |_| {
                            open_device_test(&ui, &device);
                        });
                    }
                    row.add_suffix(&test);
                    group.add(&row);
                    rows.borrow_mut().push(row);
                }
                let _ = ui_clone;
            }
        },
    );
}

pub fn show_emoji_catalog(ui: &Rc<Ui>) {
    if let Some(previous) = ui.emoji_dialog.borrow_mut().take() {
        previous.destroy();
    }
    let window = adw::Window::builder()
        .transient_for(&ui.window)
        .modal(true)
        .title(tr!("Emojis disponibles"))
        .default_width(820)
        .default_height(620)
        .build();
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(&tr!("Emojis disponibles"), "")));
    toolbar.add_top_bar(&header);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    let intro = gtk::Label::new(Some(&tr!(
        "Estos son los iconos simbólicos disponibles en Adwaita. Decime cuáles querés agregar al selector."
    )));
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    intro.add_css_class("dim-label");
    content.append(&intro);
    let count = gtk::Label::new(Some(&tr!(
        "{count} iconos disponibles",
        "count" => EMOJI_CANDIDATES.len()
    )));
    count.set_xalign(0.0);
    count.add_css_class("caption");
    content.append(&count);
    let flow = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(6)
        .max_children_per_line(6)
        .column_spacing(8)
        .row_spacing(12)
        .build();
    for icon in EMOJI_CANDIDATES {
        let tile = gtk::Box::new(gtk::Orientation::Vertical, 6);
        tile.set_size_request(96, 84);
        let image = gtk::Image::from_icon_name(icon);
        image.set_pixel_size(28);
        image.set_halign(gtk::Align::Center);
        let label = gtk::Label::new(Some(&icon.trim_end_matches("-symbolic").replace('-', " ")));
        label.set_wrap(true);
        label.set_xalign(0.5);
        label.set_max_width_chars(14);
        label.add_css_class("caption");
        tile.append(&image);
        tile.append(&label);
        tile.set_tooltip_text(Some(icon));
        flow.append(&tile);
    }
    let scroller = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&flow)
        .build();
    content.append(&scroller);
    toolbar.set_content(Some(&content));
    window.set_content(Some(&toolbar));
    window.present();
    *ui.emoji_dialog.borrow_mut() = Some(window);
}

// --- Prueba de botones (evdev) ---

fn button_name(code: u16) -> String {
    let name = match code {
        0x120 => "BTN_TRIGGER",
        0x121 => "BTN_THUMB",
        0x122 => "BTN_THUMB2",
        0x123 => "BTN_TOP",
        0x124 => "BTN_TOP2",
        0x125 => "BTN_PINKIE",
        0x126 => "BTN_BASE",
        0x127 => "BTN_BASE2",
        0x128 => "BTN_BASE3",
        0x129 => "BTN_BASE4",
        0x12a => "BTN_BASE5",
        0x12b => "BTN_BASE6",
        0x130 => "BTN_SOUTH",
        0x131 => "BTN_EAST",
        0x132 => "BTN_C",
        0x133 => "BTN_NORTH",
        0x134 => "BTN_WEST",
        0x135 => "BTN_Z",
        0x136 => "BTN_TL",
        0x137 => "BTN_TR",
        0x138 => "BTN_TL2",
        0x139 => "BTN_TR2",
        0x13a => "BTN_SELECT",
        0x13b => "BTN_START",
        0x13c => "BTN_MODE",
        0x13d => "BTN_THUMBL",
        0x13e => "BTN_THUMBR",
        0x150 => "BTN_GEAR_UP",
        0x151 => "BTN_GEAR_DOWN",
        0x220 => "BTN_DPAD_UP",
        0x221 => "BTN_DPAD_DOWN",
        0x222 => "BTN_DPAD_LEFT",
        0x223 => "BTN_DPAD_RIGHT",
        _ => return format!("BTN_0x{code:x}"),
    };
    name.to_string()
}

fn axis_name(code: u16) -> String {
    let name = match code {
        0 => "ABS_X",
        1 => "ABS_Y",
        2 => "ABS_Z",
        3 => "ABS_RX",
        4 => "ABS_RY",
        5 => "ABS_RZ",
        6 => "ABS_THROTTLE",
        7 => "ABS_RUDDER",
        8 => "ABS_WHEEL",
        9 => "ABS_GAS",
        10 => "ABS_BRAKE",
        16 => "ABS_HAT0X",
        17 => "ABS_HAT0Y",
        18 => "ABS_HAT1X",
        19 => "ABS_HAT1Y",
        32 => "ABS_MISC",
        40 => "ABS_PROFILE",
        _ => return format!("ABS_0x{code:x}"),
    };
    name.to_string()
}

struct EvdevEvent {
    event_type: u16,
    code: u16,
    value: i32,
}

fn read_event(bytes: &[u8; 24]) -> EvdevEvent {
    // struct input_event en Linux de 64 bits: timeval(16) + u16 + u16 + i32.
    EvdevEvent {
        event_type: u16::from_ne_bytes([bytes[16], bytes[17]]),
        code: u16::from_ne_bytes([bytes[18], bytes[19]]),
        value: i32::from_ne_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
    }
}

fn open_device_test(ui: &Rc<Ui>, device: &Joystick) {
    if let Some(previous) = ui.device_test.borrow_mut().take() {
        previous.destroy();
    }
    let window = adw::Window::builder()
        .transient_for(ui.window.upcast_ref::<gtk::Window>())
        .modal(true)
        .title(tr!("Probar botones"))
        .default_width(720)
        .default_height(520)
        .build();
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    let alias = ui.state.borrow().store.alias_for(&device_identity(device));
    let display_name = if alias.is_empty() {
        device.display_name()
    } else {
        alias
    };
    header.set_title_widget(Some(&adw::WindowTitle::new(
        &tr!("Probar botones"),
        &display_name,
    )));
    toolbar.add_top_bar(&header);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    let node = device
        .event_devices
        .first()
        .cloned()
        .unwrap_or_else(|| tr!("sin nodo de evento"));
    let status = gtk::Label::new(Some(&tr!(
        "Presioná un botón o mové un eje. Nodo: {node}",
        "node" => node.clone()
    )));
    status.set_xalign(0.0);
    status.set_wrap(true);
    content.append(&status);
    let axis_label = gtk::Label::new(None);
    axis_label.set_xalign(0.0);
    axis_label.set_wrap(true);
    axis_label.add_css_class("dim-label");
    content.append(&axis_label);
    let buffer = gtk::TextBuffer::new(None);
    let view = gtk::TextView::with_buffer(&buffer);
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.add_css_class("monospace");
    let scroller = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&view)
        .build();
    content.append(&scroller);
    toolbar.set_content(Some(&content));
    window.set_content(Some(&toolbar));
    window.present();
    *ui.device_test.borrow_mut() = Some(window.clone());

    if device.event_devices.is_empty() {
        status.set_text(&tr!("Este dispositivo no tiene un nodo de evento visible."));
        return;
    }

    let stop = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel::<String>();
    {
        let stop = Arc::clone(&stop);
        let path = device.event_devices[0].clone();
        std::thread::spawn(move || {
            let Ok(mut file) = std::fs::File::open(&path) else {
                let _ = sender.send(tr!(
                    "No se pudo abrir {path}: {error}",
                    "path" => path.clone(),
                    "error" => "permiso denegado o nodo inexistente"
                ));
                return;
            };
            let fd = file.as_raw_fd();
            let mut states: HashMap<u16, i32> = HashMap::new();
            let mut axes: HashMap<u16, i32> = HashMap::new();
            let mut last_axes = Instant::now();
            let mut buffer = [0u8; 24];
            while !stop.load(Ordering::SeqCst) {
                let mut poll_fd = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let ready = unsafe { libc::poll(&mut poll_fd, 1, 200) };
                if ready <= 0 {
                    continue;
                }
                let Ok(count) = file.read(&mut buffer) else {
                    break;
                };
                if count < 24 {
                    continue;
                }
                let event = read_event(&buffer);
                if event.event_type == 1 {
                    if event.value == 2 {
                        continue;
                    }
                    if states.get(&event.code) == Some(&event.value) {
                        continue;
                    }
                    states.insert(event.code, event.value);
                    let state = if event.value == 1 {
                        tr!("presionado")
                    } else {
                        tr!("liberado")
                    };
                    let _ = sender.send(format!("{}: {state}", button_name(event.code)));
                } else if event.event_type == 3 {
                    axes.insert(event.code, event.value);
                    if last_axes.elapsed() >= Duration::from_millis(100) {
                        last_axes = Instant::now();
                        let values = axes
                            .iter()
                            .map(|(code, value)| format!("{}: {value}", axis_name(*code)))
                            .collect::<Vec<_>>()
                            .join(" · ");
                        let _ = sender.send(format!("\u{1}AXES\u{1}{values}"));
                    }
                }
            }
        });
    }

    let lines = Rc::new(Cell::new(0u32));
    let stop_watch = Arc::clone(&stop);
    glib::timeout_add_local(Duration::from_millis(80), move || {
        if stop_watch.load(Ordering::SeqCst) {
            return glib::ControlFlow::Break;
        }
        loop {
            match receiver.try_recv() {
                Ok(line) => {
                    if let Some(values) = line.strip_prefix('\u{1}') {
                        if let Some(values) = values.strip_prefix("AXES\u{1}") {
                            axis_label.set_text(&tr!(
                                "Ejes: {values}",
                                "values" => values.to_string()
                            ));
                        }
                        continue;
                    }
                    let mut end = buffer.end_iter();
                    buffer.insert(&mut end, &format!("{line}\n"));
                    lines.set(lines.get() + 1);
                    if lines.get() > 250 {
                        let start = buffer.start_iter();
                        let mut stop_iter = start;
                        stop_iter.forward_line();
                        buffer.delete(&mut start.clone(), &mut stop_iter);
                        lines.set(lines.get().saturating_sub(1));
                    }
                    let end = buffer.end_iter();
                    view.scroll_to_iter(&mut end.clone(), 0.0, false, 0.0, 0.0);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return glib::ControlFlow::Break,
            }
        }
        glib::ControlFlow::Continue
    });
    {
        let stop = Arc::clone(&stop);
        window.connect_close_request(move |_| {
            stop.store(true, Ordering::SeqCst);
            glib::Propagation::Proceed
        });
    }
}
