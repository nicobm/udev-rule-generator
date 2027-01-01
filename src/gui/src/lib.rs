//! Interfaz gráfica de udev-rule-generator en Wayland, 100 % Rust.

#![forbid(unsafe_code)]

mod app;
mod devtest;
mod gfx;
mod logic;
mod system_theme;
mod ui;
mod window;

/// Punto de entrada de la interfaz gráfica.
pub fn run() -> Result<i32, String> {
    window::run()
}
