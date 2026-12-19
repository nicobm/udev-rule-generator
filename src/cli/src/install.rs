//! Instalación nativa en el directorio del usuario, sin privilegios de root.
//!
//! Instala los dos binarios, el lanzador `.desktop`, los iconos y el metainfo
//! en `~/.local` (respetando `XDG_DATA_HOME` si está definido).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use udev_rule_generator_core::{__VERSION, APP_ID};

const DESKTOP_FILE: &str = include_str!("../../../data/gui/io.github.nicobm.UdevRuleGenerator.desktop");
const METAINFO_FILE: &str =
    include_str!("../../../data/gui/io.github.nicobm.UdevRuleGenerator.metainfo.xml");
const APP_ICON: &[u8] = include_bytes!(
    "../../../data/gui/icons/hicolor/scalable/apps/io.github.nicobm.UdevRuleGenerator.svg"
);

macro_rules! action_icon {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!(
                "../../../data/gui/icons/hicolor/scalable/actions/",
                $name,
                ".svg"
            )) as &[u8],
        )
    };
}

const ACTION_ICONS: &[(&str, &[u8])] = &[
    action_icon!("controller-symbolic"),
    action_icon!("cpu-symbolic"),
    action_icon!("device-power-symbolic"),
    action_icon!("dice-5-symbolic"),
    action_icon!("dpad-symbolic"),
    action_icon!("face-cool-symbolic"),
    action_icon!("gamepad-symbolic"),
    action_icon!("gpu-card-symbolic"),
    action_icon!("headset-symbolic"),
    action_icon!("joystick-symbolic"),
    action_icon!("keyboard-symbolic"),
    action_icon!("motherboard-symbolic"),
    action_icon!("mouse-symbolic"),
    action_icon!("nintendo-switch-symbolic"),
    action_icon!("pc-display-symbolic"),
    action_icon!("playstation-symbolic"),
    action_icon!("steam-symbolic"),
    action_icon!("trophy-symbolic"),
    action_icon!("usb-drive-symbolic"),
    action_icon!("usb-plug-symbolic"),
    action_icon!("vr-symbolic"),
    action_icon!("webcam-symbolic"),
    action_icon!("xbox-symbolic"),
];

struct UserPaths {
    bin_dir: PathBuf,
    applications_dir: PathBuf,
    metainfo_dir: PathBuf,
    icons_app_dir: PathBuf,
    icons_action_dir: PathBuf,
    icon_theme_dir: PathBuf,
    cli_bin: PathBuf,
    gui_bin: PathBuf,
    desktop_file: PathBuf,
    metainfo_file: PathBuf,
    app_icon: PathBuf,
}

impl UserPaths {
    fn discover() -> Result<Self, String> {
        let home = env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| "HOME no está definido".to_string())?;
        let data_home = env::var_os("XDG_DATA_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"));
        let bin_dir = home.join(".local/bin");
        let applications_dir = data_home.join("applications");
        let metainfo_dir = data_home.join("metainfo");
        let icon_theme_dir = data_home.join("icons/hicolor");
        let icons_app_dir = icon_theme_dir.join("scalable/apps");
        let icons_action_dir = icon_theme_dir.join("scalable/actions");

        Ok(Self {
            cli_bin: bin_dir.join("udev-rule-generator"),
            gui_bin: bin_dir.join("udev-rule-generator-gui"),
            desktop_file: applications_dir.join(format!("{APP_ID}.desktop")),
            metainfo_file: metainfo_dir.join(format!("{APP_ID}.metainfo.xml")),
            app_icon: icons_app_dir.join(format!("{APP_ID}.svg")),
            bin_dir,
            applications_dir,
            metainfo_dir,
            icons_app_dir,
            icons_action_dir,
            icon_theme_dir,
        })
    }

    fn create_directories(&self) -> Result<(), String> {
        for directory in [
            &self.bin_dir,
            &self.applications_dir,
            &self.metainfo_dir,
            &self.icons_app_dir,
            &self.icons_action_dir,
        ] {
            fs::create_dir_all(directory)
                .map_err(|error| format!("no se pudo crear {}: {error}", directory.display()))?;
        }
        Ok(())
    }
}

pub fn install_user() -> Result<(), String> {
    let paths = UserPaths::discover()?;
    let current_exe = env::current_exe()
        .map_err(|error| format!("no se pudo localizar el ejecutable actual: {error}"))?;
    let gui_sibling = current_exe
        .parent()
        .map(|directory| directory.join("udev-rule-generator-gui"));

    let gui_source = match gui_sibling {
        Some(source) if source.is_file() => Some(source),
        _ if paths.gui_bin.is_file() => None,
        _ => {
            return Err(
                "no se encontró udev-rule-generator-gui junto al binario actual. \
                 Compilá el workspace con `cargo build --release --workspace` o instalá la GUI con \
                 `cargo install --locked --path src/gui --root ~/.local`."
                    .to_string(),
            );
        }
    };

    paths.create_directories()?;
    install_binary(&current_exe, &paths.cli_bin)?;
    if let Some(source) = gui_source {
        install_binary(&source, &paths.gui_bin)?;
    }

    write_desktop_file(&paths)?;
    write_file(&paths.metainfo_file, METAINFO_FILE.as_bytes())?;
    write_file(&paths.app_icon, APP_ICON)?;
    for (name, bytes) in ACTION_ICONS {
        write_file(&paths.icons_action_dir.join(format!("{name}.svg")), bytes)?;
    }

    refresh_caches(&paths);
    println!("udev-rule-generator {__VERSION} instalado en:");
    println!("  CLI:            {}", paths.cli_bin.display());
    println!("  GUI:            {}", paths.gui_bin.display());
    println!("  Lanzador:       {}", paths.desktop_file.display());
    println!("  Metainfo:       {}", paths.metainfo_file.display());
    println!("  Iconos:         {}", paths.icon_theme_dir.display());
    if !path_contains(&paths.bin_dir) {
        eprintln!(
            "Aviso: {} no está en PATH. Agregalo para usar `udev-rule-generator` y el lanzador.",
            paths.bin_dir.display()
        );
    }
    Ok(())
}

fn install_binary(source: &Path, destination: &Path) -> Result<(), String> {
    if is_same_file(source, destination) {
        return Ok(());
    }
    fs::copy(source, destination).map_err(|error| {
        format!(
            "no se pudo copiar {} a {}: {error}",
            source.display(),
            destination.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(destination, fs::Permissions::from_mode(0o755)).map_err(|error| {
            format!(
                "no se pudieron fijar los permisos de {}: {error}",
                destination.display()
            )
        })?;
    }
    Ok(())
}

fn is_same_file(source: &Path, destination: &Path) -> bool {
    match (fs::canonicalize(source), fs::canonicalize(destination)) {
        (Ok(source), Ok(destination)) => source == destination,
        _ => false,
    }
}

fn write_desktop_file(paths: &UserPaths) -> Result<(), String> {
    let exec = paths.gui_bin.display().to_string();
    let exec = if exec.chars().any(char::is_whitespace) {
        format!("\"{}\"", exec.replace('"', "\\\""))
    } else {
        exec
    };
    let desktop = DESKTOP_FILE.replace(
        "Exec=udev-rule-generator-gui",
        &format!("Exec={exec}"),
    );
    write_file(&paths.desktop_file, desktop.as_bytes())
}

fn write_file(path: &Path, contents: &[u8]) -> Result<(), String> {
    fs::write(path, contents)
        .map_err(|error| format!("no se pudo escribir {}: {error}", path.display()))
}

fn refresh_caches(paths: &UserPaths) {
    let _ = Command::new("update-desktop-database")
        .arg(&paths.applications_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("gtk-update-icon-cache")
        .args(["-f", "-t"])
        .arg(&paths.icon_theme_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn path_contains(directory: &Path) -> bool {
    let Some(path) = env::var_os("PATH") else {
        return false;
    };
    let canonical = fs::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
    env::split_paths(&path).any(|entry| {
        entry == directory
            || fs::canonicalize(&entry)
                .map(|entry| entry == canonical)
                .unwrap_or(false)
    })
}
