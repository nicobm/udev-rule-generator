//! Interfaz gráfica de udev-rule-generator para COSMIC.
//!
//! 100 % Rust seguro: se construye con `libcosmic` (iced) y no usa GTK, GLib
//! ni ninguna biblioteca de C propia.

#![forbid(unsafe_code)]

mod app;
mod devtest;
mod logic;
mod system_theme;
mod views;

use cosmic::app::Settings;
use cosmic::iced::Size;

use udev_rule_generator_core::tr;

/// Punto de entrada de la interfaz gráfica.
pub fn run() -> Result<i32, String> {
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY")
        .filter(|value| !value.is_empty())
        .is_some()
        || std::env::var_os("WAYLAND_SOCKET")
            .filter(|value| !value.is_empty())
            .is_some();
    if !has_wayland {
        return Err(tr!(
            "udev-rule-generator requiere una sesión Wayland (WAYLAND_DISPLAY o WAYLAND_SOCKET)."
        ));
    }
    // Fuerza el renderer wgpu y limita los backends a Vulkan con fallback a OpenGL/GLES.
    std::env::set_var("ICED_BACKEND", "wgpu");
    std::env::set_var("WGPU_BACKEND", "vulkan,gl");
    eprintln!(
        "{}",
        tr!(
            "Iniciando udev-rule-generator {version}…",
            "version" => udev_rule_generator_core::__VERSION
        )
    );
    let initial_theme = system_theme::initial_theme();
    let mut settings = Settings::default()
        .size(Size::new(780.0, 760.0))
        .size_limits(cosmic::iced::Limits::NONE.min_width(360.0).min_height(320.0));
    if let Some(icon_theme) = system_theme::icon_theme() {
        settings = settings.default_icon_theme(icon_theme);
    }
    if initial_theme.watch {
        settings = settings.theme(if initial_theme.dark {
            cosmic::Theme::dark()
        } else {
            cosmic::Theme::light()
        });
    }
    cosmic::app::run::<app::App>(settings, initial_theme).map_err(|error| error.to_string())?;
    eprintln!("{}", tr!("Cerrando…"));
    Ok(0)
}
