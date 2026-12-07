//! Interfaz gráfica GTK4/libadwaita de udev-rule-generator.
//!
//! Port de `gui/application.py` y del arranque de `gui/main.py`.

mod dialogs;
mod renderer;
mod style;
mod util;
pub mod window;

use std::cell::RefCell;
use std::rc::Rc;

use gtk::gdk::prelude::*;
use gtk::gio;
use gtk::prelude::*;

use adw::prelude::*;
pub use gtk::gdk;
pub use libadwaita as adw;

use udev_rule_generator_core::tr;
use udev_rule_generator_core::{APP_ID, APP_NAME, APP_SUMMARY, ISSUE_URL};

use window::Ui;

/// El modo de prueba muestra opciones extra (catálogo de iconos).
pub fn test_mode_enabled() -> bool {
    matches!(
        std::env::var("TEST")
            .unwrap_or_default()
            .trim()
            .to_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn install_css(display: &gdk::Display) {
    let provider = gtk::CssProvider::new();
    provider.load_from_data(style::STYLESHEET);
    gtk::style_context_add_provider_for_display(
        display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    util::install_icon_paths(display);
}

fn add_actions(app: &adw::Application, holder: Rc<RefCell<Option<Rc<Ui>>>>) {
    type UiCallback = Box<dyn Fn(&Rc<Ui>) + 'static>;
    let with_ui = |name: &str, callback: UiCallback| {
        let action = gio::SimpleAction::new(name, None);
        {
            let holder = Rc::clone(&holder);
            action.connect_activate(move |_, _| {
                let ui = holder.borrow().clone();
                if let Some(ui) = ui {
                    callback(&ui);
                }
            });
        }
        app.add_action(&action);
    };

    with_ui("refresh", Box::new(|ui| Ui::refresh(ui, true, true)));
    with_ui("export", Box::new(export_dialog));
    with_ui("import", Box::new(import_dialog));
    with_ui("hidden", Box::new(window::show_hidden));
    with_ui("test", Box::new(window::show_rules_test));
    with_ui("emoji", Box::new(window::show_emoji));
    with_ui("clear", Box::new(window::clear_all));
    with_ui(
        "about",
        Box::new(|ui| {
            let dialog = adw::AboutDialog::builder()
                .application_name(tr!(APP_NAME))
                .application_icon(APP_ID)
                .developer_name("Nicolás (nicobm)")
                .version(udev_rule_generator_core::__VERSION)
                .developers(vec!["Nicolás (nicobm)".to_string()])
                .copyright("© 2026 Nicolás")
                .issue_url(ISSUE_URL)
                .comments(tr!(APP_SUMMARY))
                .build();
            dialog.present(Some(&ui.window));
        }),
    );
    with_ui(
        "show",
        Box::new(|ui| {
            ui.window.present();
        }),
    );

    let quit = gio::SimpleAction::new("quit", None);
    {
        let app = app.clone();
        quit.connect_activate(move |_, _| app.quit());
    }
    app.add_action(&quit);

    app.set_accels_for_action("app.refresh", &["<Primary>r"]);
    app.set_accels_for_action("app.quit", &["<Primary>q"]);
}

fn export_dialog(ui: &Rc<Ui>) {
    if ui.busy.get() || ui.file_dialog_open.get() {
        return;
    }
    ui.file_dialog_open.set(true);
    let dialog = gtk::FileDialog::builder()
        .title(tr!("Exportar copia de seguridad"))
        .modal(true)
        .build();
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    let backup_filter = gtk::FileFilter::new();
    backup_filter.set_name(Some(&tr!("Copias de seguridad (.tar.gz)")));
    backup_filter.add_pattern("*.tar.gz");
    backup_filter.add_pattern("*.tgz");
    filters.append(&backup_filter);
    let all_filter = gtk::FileFilter::new();
    all_filter.set_name(Some(&tr!("Todos los archivos")));
    all_filter.add_pattern("*");
    filters.append(&all_filter);
    dialog.set_filters(Some(&filters));
    dialog.set_default_filter(Some(&backup_filter));
    dialog.set_accept_label(Some(&tr!("Exportar")));
    let date = udev_rule_generator_core::pycompat::now_iso();
    let date = date.get(..10).unwrap_or("backup");
    dialog.set_initial_name(Some(&format!("udev-rule-generator-backup-{date}.tar.gz")));
    let ui_clone = Rc::clone(ui);
    dialog.save(Some(&ui.window), gio::Cancellable::NONE, move |result| {
        ui_clone.file_dialog_open.set(false);
        let Ok(file) = result else {
            return;
        };
        if let Some(path) = file.path() {
            window::export_backup_to(&ui_clone, path);
        }
    });
}

fn import_dialog(ui: &Rc<Ui>) {
    if ui.busy.get() || ui.file_dialog_open.get() {
        return;
    }
    ui.file_dialog_open.set(true);
    let dialog = gtk::FileDialog::builder()
        .title(tr!("Importar copia de seguridad"))
        .modal(true)
        .build();
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    let backup_filter = gtk::FileFilter::new();
    backup_filter.set_name(Some(&tr!("Copias de seguridad (.tar.gz)")));
    backup_filter.add_pattern("*.tar.gz");
    backup_filter.add_pattern("*.tgz");
    filters.append(&backup_filter);
    let all_filter = gtk::FileFilter::new();
    all_filter.set_name(Some(&tr!("Todos los archivos")));
    all_filter.add_pattern("*");
    filters.append(&all_filter);
    dialog.set_filters(Some(&filters));
    dialog.set_default_filter(Some(&backup_filter));
    dialog.set_accept_label(Some(&tr!("Importar")));
    let ui_clone = Rc::clone(ui);
    dialog.open(Some(&ui.window), gio::Cancellable::NONE, move |result| {
        ui_clone.file_dialog_open.set(false);
        let Ok(file) = result else {
            return;
        };
        if let Some(path) = file.path() {
            window::import_backup_from(&ui_clone, path);
        }
    });
}

/// Punto de entrada de la interfaz gráfica.
pub fn run() -> Result<i32, String> {
    window::prepare_renderer();
    eprintln!(
        "{}",
        tr!(
            "Iniciando udev-rule-generator {version}…",
            "version" => udev_rule_generator_core::__VERSION
        )
    );
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::empty())
        .build();
    let holder: Rc<RefCell<Option<Rc<Ui>>>> = Rc::new(RefCell::new(None));

    app.connect_startup({
        let holder = Rc::clone(&holder);
        move |app| {
            if let Some(display) = gdk::Display::default() {
                install_css(&display);
            }
            add_actions(app, Rc::clone(&holder));
        }
    });

    app.connect_activate({
        let holder = Rc::clone(&holder);
        move |app| {
            let existing = holder.borrow().clone();
            if let Some(ui) = existing {
                ui.window.set_visible(true);
                ui.window.unminimize();
                ui.window.present();
                return;
            }
            let ui = Ui::new(app.clone());
            ui.window.set_visible(true);
            ui.window.present();
            *holder.borrow_mut() = Some(Rc::clone(&ui));
            ui.refresh(false, true);
            ui.refresh_metadata();
            if std::env::var_os("UDEV_RULE_GENERATOR_GUI_NO_MONITOR").is_none() {
                ui.start_monitor();
            }
            if let Ok(what) = std::env::var("UDEV_RULE_GENERATOR_GUI_OPEN") {
                match what.as_str() {
                    "hidden" => window::show_hidden(&ui),
                    "installed" => window::show_installed(&ui),
                    "test" => window::show_rules_test(&ui),
                    "emoji" => window::show_emoji(&ui),
                    _ => {}
                }
            }
            if let Some(path) = std::env::var_os("UDEV_RULE_GENERATOR_GUI_SCREENSHOT") {
                schedule_screenshot(&ui, std::path::PathBuf::from(path));
            }
        }
    });

    {
        let holder = Rc::clone(&holder);
        app.connect_shutdown(move |_| {
            if let Some(ui) = holder.borrow().clone() {
                ui.shutdown();
            }
        });
    }

    let program = std::env::args()
        .next()
        .unwrap_or_else(|| "udev-rule-generator-gui".to_string());
    let code = app.run_with_args(&[program.as_str()]);
    if code.value() == 0 {
        eprintln!("{}", tr!("Cerrando…"));
    }
    Ok(code.value())
}

/// Toma una captura de la ventana y sale (solo para pruebas nativas).
fn schedule_screenshot(ui: &Rc<Ui>, path: std::path::PathBuf) {
    let ui = Rc::clone(ui);
    gtk::glib::timeout_add_local(std::time::Duration::from_millis(1500), move || {
        let width = ui.window.width().max(1);
        let height = ui.window.height().max(1);
        let paintable = gtk::WidgetPaintable::new(Some(&ui.window));
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(&snapshot, width as f64, height as f64);
        if let Some(node) = snapshot.to_node() {
            if let Some(renderer) = ui.window.renderer() {
                let texture = renderer.render_texture(&node, None);
                let _ = texture.save_to_png(&path);
            }
        }
        ui.app.quit();
        gtk::glib::ControlFlow::Break
    });
}

/// Presenta la ventana si ya existe (para `app.show`).
pub fn present(ui: &Rc<Ui>) {
    ui.window.present();
}

/// Deja el proceso de glib limpio en pruebas.
pub fn quit_application(ui: &Rc<Ui>) {
    ui.app.quit();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mode_follows_environment() {
        std::env::set_var("TEST", "yes");
        assert!(test_mode_enabled());
        std::env::remove_var("TEST");
        assert!(!test_mode_enabled());
    }
}
