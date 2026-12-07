//! Utilidades compartidas de la GUI.

use std::path::PathBuf;
use std::sync::mpsc::{self, TryRecvError};
use std::time::Duration;

use crate::adw;
use adw::prelude::*;
use gtk::glib;

use udev_rule_generator_core::tr;

/// Escapa texto para usarlo en etiquetas Pango con markup.
pub fn markup_escape(text: &str) -> String {
    glib::markup_escape_text(text).to_string()
}

fn data_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(value) = std::env::var_os("UDEV_RULE_GENERATOR_GUI_DATA") {
        roots.push(PathBuf::from(value));
    }
    roots.push(PathBuf::from("/app/share/udev-rule-generator"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(directory) = exe.parent() {
            roots.push(directory.join("../../data/gui"));
            roots.push(directory.join("../share/udev-rule-generator"));
            roots.push(directory.join("../../share/udev-rule-generator"));
        }
    }
    roots.push(PathBuf::from("data/gui"));
    roots
}

/// Directorio de iconos propios de la aplicación.
pub fn icon_dir() -> Option<PathBuf> {
    for root in data_roots() {
        let candidate = root.join("icons");
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

/// Instala los directorios de iconos en el tema actual.
pub fn install_icon_paths(display: &crate::gdk::Display) {
    let theme = gtk::IconTheme::for_display(display);
    if let Some(directory) = icon_dir() {
        theme.add_search_path(directory);
    }
}

/// Muestra un diálogo de alerta simple con un botón Cerrar.
pub fn alert(parent: Option<&gtk::Window>, heading: &str, body: &str) {
    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .build();
    dialog.add_response("close", &tr!("Cerrar"));
    dialog.set_default_response(Some("close"));
    dialog.set_close_response("close");
    dialog.present(parent);
}

/// Ejecuta `job` en un hilo y entrega el resultado a `done` en el hilo de GTK.
pub fn spawn_job<T, F, D>(job: F, mut done: D)
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
    D: FnMut(T) + 'static,
{
    let (sender, receiver) = mpsc::channel::<T>();
    std::thread::spawn(move || {
        let _ = sender.send(job());
    });
    glib::timeout_add_local(Duration::from_millis(40), move || {
        match receiver.try_recv() {
            Ok(value) => {
                done(value);
                glib::ControlFlow::Break
            }
            Err(TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(TryRecvError::Disconnected) => glib::ControlFlow::Break,
        }
    });
}
