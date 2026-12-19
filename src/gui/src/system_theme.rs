//! Detección del esquema de color preferido por el sistema.
//!
//! En sesiones COSMIC se deja que `libcosmic` lea la configuración del sistema.
//! En otros escritorios se consulta el portal XDG y, como respaldo, la
//! configuración local de LXQt, GTK y KDE.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::PathBuf;

use cosmic::dialog::ashpd::desktop::settings::{ColorScheme, Settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InitialTheme {
    /// Whether this application should keep following the system theme.
    pub watch: bool,
    /// Initial dark-mode preference when `watch` is enabled.
    pub dark: bool,
}

type IniMap = HashMap<(String, String), String>;

pub fn initial_theme() -> InitialTheme {
    if is_cosmic_session() {
        InitialTheme {
            watch: false,
            dark: false,
        }
    } else {
        InitialTheme {
            watch: true,
            dark: local_preference().unwrap_or(false),
        }
    }
}

/// Returns `Some(true)` for dark, `Some(false)` for light, or `None` when the
/// local configuration does not expose a preference.
pub fn local_preference() -> Option<bool> {
    if is_lxqt_session() {
        return Some(lxqt_preference());
    }
    gtk_preference().or_else(kde_preference)
}

const REQUIRED_ICONS: &[&str] = &[
    "open-menu-symbolic",
    "window-close-symbolic",
    "window-minimize-symbolic",
    "window-maximize-symbolic",
    "document-edit-symbolic",
    "view-conceal-symbolic",
];

/// Chooses an installed icon theme so standard symbolic icons are available
/// on desktops that do not ship the COSMIC icon theme.
pub fn icon_theme() -> Option<String> {
    if let Some(value) = env::var("UDEV_RULE_GENERATOR_ICON_THEME")
        .ok()
        .filter(|value| !value.is_empty())
    {
        if theme_installed(&value) {
            return Some(value);
        }
    }
    if is_cosmic_session() && theme_has_required_icons("Cosmic") {
        return Some("Cosmic".to_string());
    }
    if let Some(theme) = lxqt_icon_theme().filter(|theme| theme_has_required_icons(theme)) {
        return Some(theme);
    }
    if let Some(theme) = gtk_icon_theme().filter(|theme| theme_has_required_icons(theme)) {
        return Some(theme);
    }
    for candidate in ["Adwaita", "Cosmic", "breeze", "breeze-dark"] {
        if theme_has_required_icons(candidate) {
            return Some(candidate.to_string());
        }
    }
    if let Some(theme) = lxqt_icon_theme().filter(|theme| theme_installed(theme)) {
        return Some(theme);
    }
    if let Some(theme) = gtk_icon_theme().filter(|theme| theme_installed(theme)) {
        return Some(theme);
    }
    for candidate in ["Adwaita", "breeze", "breeze-dark", "hicolor"] {
        if theme_installed(candidate) {
            return Some(candidate.to_string());
        }
    }
    None
}

/// Finds an SVG icon file in fallback icon themes when the active theme lacks it.
pub fn find_icon_path(name: &str) -> Option<PathBuf> {
    for theme in ["Cosmic", "Adwaita", "breeze", "breeze-dark"] {
        if let Some(path) = find_icon_in_theme(theme, name) {
            return Some(path);
        }
    }
    None
}

/// Queries the XDG desktop portal for `org.freedesktop.appearance`
/// `color-scheme`.
pub async fn portal_preference() -> Option<bool> {
    let settings = Settings::new().await.ok()?;
    let scheme = settings.color_scheme().await.ok()?;
    match scheme {
        ColorScheme::PreferDark => Some(true),
        ColorScheme::PreferLight => Some(false),
        ColorScheme::NoPreference => None,
    }
}

fn is_cosmic_session() -> bool {
    desktop_tokens().iter().any(|token| token == "cosmic")
}

fn is_lxqt_session() -> bool {
    if desktop_tokens().iter().any(|token| token == "lxqt") {
        return true;
    }
    if env::var("QT_QPA_PLATFORMTHEME")
        .map(|value| value.eq_ignore_ascii_case("lxqt"))
        .unwrap_or(false)
    {
        return true;
    }
    let session = env::var("XDG_SESSION_DESKTOP")
        .or_else(|_| env::var("DESKTOP_SESSION"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    if session.contains("lxqt") {
        return true;
    }
    let has_lxqt_config = config_home()
        .map(|home| home.join("lxqt/lxqt.conf").is_file())
        .unwrap_or(false);
    desktop_tokens().is_empty() && has_lxqt_config
}

fn desktop_tokens() -> Vec<String> {
    env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .split(':')
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty())
        .collect()
}

fn config_home() -> Option<PathBuf> {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
}

fn config_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = env::var_os("XDG_CONFIG_DIRS")
        .map(|value| env::split_paths(&value).collect())
        .unwrap_or_default();
    if dirs.is_empty() {
        dirs.push(PathBuf::from("/etc/xdg"));
    }
    dirs
}

fn parse_ini(text: &str) -> IniMap {
    let mut map = IniMap::new();
    let mut section = "General".to_string();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            if let Some(end) = rest.find(']') {
                section = rest[..end].trim().to_string();
            }
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim().to_string();
            if !key.is_empty() {
                let value = value.trim().trim_matches('"').to_string();
                map.insert((section.clone(), key), value);
            }
        }
    }
    map
}

fn get<'a>(ini: &'a IniMap, section: &str, key: &str) -> Option<&'a str> {
    ini.get(&(section.to_string(), key.to_string()))
        .map(String::as_str)
}

fn lxqt_preference() -> bool {
    lxqt_preference_from_ini(&lxqt_config()).unwrap_or(false)
}

fn lxqt_config() -> IniMap {
    let mut files: Vec<PathBuf> = config_dirs()
        .into_iter()
        .rev()
        .map(|dir| dir.join("lxqt/lxqt.conf"))
        .collect();
    if let Some(home) = config_home() {
        files.push(home.join("lxqt/lxqt.conf"));
    }
    let mut merged = IniMap::new();
    for path in files {
        if let Ok(text) = fs::read_to_string(path) {
            merged.extend(parse_ini(&text));
        }
    }
    merged
}

fn lxqt_preference_from_ini(ini: &IniMap) -> Option<bool> {
    let color = get(ini, "Palette", "window_color")
        .or_else(|| get(ini, "Palette", "base_color"))?;
    Some(color_is_dark(color))
}

fn lxqt_icon_theme() -> Option<String> {
    get(&lxqt_config(), "General", "icon_theme")
        .filter(|theme| !theme.is_empty())
        .map(str::to_string)
}

fn gtk_preference() -> Option<bool> {
    let home = config_home()?;
    for directory in ["gtk-4.0", "gtk-3.0"] {
        let Ok(text) = fs::read_to_string(home.join(directory).join("settings.ini")) else {
            continue;
        };
        let ini = parse_ini(&text);
        let prefer_dark = get(&ini, "Settings", "gtk-application-prefer-dark-theme")
            .or_else(|| get(&ini, "General", "gtk-application-prefer-dark-theme"))
            .and_then(parse_bool);
        if prefer_dark == Some(true) {
            return Some(true);
        }
        let theme = get(&ini, "Settings", "gtk-theme-name")
            .or_else(|| get(&ini, "General", "gtk-theme-name"));
        if let Some(theme) = theme {
            if theme.to_ascii_lowercase().contains("dark") {
                return Some(true);
            }
            return Some(false);
        }
        if let Some(prefer_dark) = prefer_dark {
            return Some(prefer_dark);
        }
    }
    None
}

fn gtk_icon_theme() -> Option<String> {
    let home = config_home()?;
    for directory in ["gtk-4.0", "gtk-3.0"] {
        let Ok(text) = fs::read_to_string(home.join(directory).join("settings.ini")) else {
            continue;
        };
        let ini = parse_ini(&text);
        if let Some(theme) = get(&ini, "Settings", "gtk-icon-theme-name")
            .or_else(|| get(&ini, "General", "gtk-icon-theme-name"))
            .filter(|theme| !theme.is_empty())
        {
            return Some(theme.to_string());
        }
    }
    None
}

fn icon_dirs() -> Vec<PathBuf> {
    let mut icon_dirs = Vec::new();
    if let Some(data_home) = env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
        icon_dirs.push(PathBuf::from(data_home).join("icons"));
    } else if let Some(home) = env::var_os("HOME").filter(|value| !value.is_empty()) {
        icon_dirs.push(PathBuf::from(home).join(".local/share/icons"));
    }
    if let Some(data_dirs) = env::var_os("XDG_DATA_DIRS").filter(|value| !value.is_empty()) {
        icon_dirs.extend(env::split_paths(&data_dirs).map(|dir| dir.join("icons")));
    } else {
        icon_dirs.push(PathBuf::from("/usr/local/share/icons"));
        icon_dirs.push(PathBuf::from("/usr/share/icons"));
    }
    icon_dirs
}

fn theme_installed(name: &str) -> bool {
    icon_dirs()
        .into_iter()
        .any(|directory| directory.join(name).join("index.theme").is_file())
}

fn theme_has_required_icons(theme: &str) -> bool {
    theme_installed(theme)
        && REQUIRED_ICONS
            .iter()
            .all(|name| find_icon_in_theme(theme, name).is_some())
}

fn find_icon_in_theme(theme: &str, name: &str) -> Option<PathBuf> {
    let file_name = format!("{name}.svg");
    for base in icon_dirs() {
        let theme_dir = base.join(theme);
        let Ok(index) = fs::read_to_string(theme_dir.join("index.theme")) else {
            continue;
        };
        let ini = parse_ini(&index);
        let Some(directories) = get(&ini, "Icon Theme", "Directories") else {
            continue;
        };
        for subdir in directories.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let candidate = theme_dir.join(subdir).join(&file_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn kde_preference() -> Option<bool> {
    let home = config_home()?;
    let text = fs::read_to_string(home.join("kdeglobals")).ok()?;
    let ini = parse_ini(&text);
    if let Some(scheme) = get(&ini, "General", "ColorScheme") {
        if scheme.to_ascii_lowercase().contains("dark") {
            return Some(true);
        }
    }
    let color = get(&ini, "Colors:Window", "BackgroundNormal")
        .or_else(|| get(&ini, "Colors:View", "BackgroundNormal"))?;
    let (red, green, blue) = parse_decimal_rgb(color)?;
    Some(is_dark_rgb(red, green, blue))
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn color_is_dark(value: &str) -> bool {
    parse_hex_color(value)
        .map(|(red, green, blue)| is_dark_rgb(red, green, blue))
        .unwrap_or(false)
}

fn parse_hex_color(value: &str) -> Option<(u8, u8, u8)> {
    let hex = value.trim().trim_matches('"').strip_prefix('#')?;
    let hex = if hex.len() == 3 {
        hex.chars()
            .flat_map(|digit| [digit, digit])
            .collect::<String>()
    } else if hex.len() >= 6 {
        hex[..6].to_string()
    } else {
        return None;
    };
    let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some((red, green, blue))
}

fn parse_decimal_rgb(value: &str) -> Option<(u8, u8, u8)> {
    let mut parts = value
        .split(',')
        .map(|part| part.trim().parse::<u8>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

fn is_dark_rgb(red: u8, green: u8, blue: u8) -> bool {
    let luminance = 0.2126 * linear_channel(red)
        + 0.7152 * linear_channel(green)
        + 0.0722 * linear_channel(blue);
    luminance < 0.5
}

fn linear_channel(value: u8) -> f32 {
    let channel = f32::from(value) / 255.0;
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_colors() {
        assert_eq!(parse_hex_color("#efefef"), Some((0xef, 0xef, 0xef)));
        assert_eq!(parse_hex_color("#abc"), Some((0xaa, 0xbb, 0xcc)));
        assert_eq!(parse_hex_color("nope"), None);
    }

    #[test]
    fn classifies_lxqt_palettes() {
        let light = parse_ini("[Palette]\nwindow_color=#efefef\n");
        let dark = parse_ini("[Palette]\nwindow_color=#232323\n");
        assert_eq!(lxqt_preference_from_ini(&light), Some(false));
        assert_eq!(lxqt_preference_from_ini(&dark), Some(true));
    }

    #[test]
    fn missing_lxqt_palette_falls_back_to_light() {
        let empty = parse_ini("[General]\n__theme_updated__=1\n");
        assert_eq!(lxqt_preference_from_ini(&empty), None);
    }

    #[test]
    fn classifies_decimal_rgb() {
        assert_eq!(parse_decimal_rgb("239,239,239"), Some((239, 239, 239)));
        assert!(is_dark_rgb(35, 35, 35));
        assert!(!is_dark_rgb(239, 239, 239));
    }

    #[test]
    fn resolves_standard_icons_for_selected_theme() {
        let Some(theme) = icon_theme() else {
            return;
        };
        cosmic::icon_theme::set_default(theme);
        for name in REQUIRED_ICONS {
            let resolved = cosmic::widget::icon::from_name(*name).path().is_some()
                || find_icon_path(name).is_some();
            assert!(resolved, "missing standard icon {name}");
        }
    }
}
