//! Paquetes opcionales de reglas udev incluidas como archivos ZIP.
//!
//! Port de `core/presets.py`.  El único acceso a red de la aplicación es la
//! descarga bajo demanda de estos tres ZIP desde sus URLs fijadas.

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;

use crate::rules::validate_rule_filename;
use crate::tr;
use crate::{FileMap, GAME_DEVICES_URL, JOYSTICK_BLACKLIST_URL, STEAM_DEVICES_URL};

pub const STEAM_ZIP: &str =
    "https://github.com/ValveSoftware/steam-devices/archive/refs/tags/v1.0.0.61.zip";
pub const GAME_DEVICES_ZIP: &str =
    "https://codeberg.org/fabiscafe/game-devices-udev/archive/1.1.zip";
pub const JOYSTICK_BLACKLIST_ZIP: &str =
    "https://github.com/denilsonsa/udev-joystick-blacklist/archive/1c5c9ccb69ea4ae42251aaa4c5a40a54766e6551.zip";

/// Hosts permitidos para descargar los ZIP.
pub const ALLOWED_HOSTS: &[&str] = &["github.com", "codeberg.org", "codeload.github.com"];
pub const MAX_RULE_BYTES: usize = 1_000_000;
pub const MAX_ARCHIVE_BYTES: usize = 50_000_000;

/// Separa la cabecera que agrega la aplicación del texto original.
pub const BODY_MARKER: &str = "# --- udev-rule-generator: original rules ---";

const ALLOWED_RUN_LINES: &[&str] = &[
    r#"KERNEL=="input*", ATTRS{name}=="Lic Pro Controller", RUN{program}+="/bin/sh -c 'udevadm test-builtin uaccess /sys/%p/../../hidraw/hidraw*'""#,
    r#"ACTION!="remove", KERNEL=="input*", ATTRS{name}=="Lic Pro Controller", RUN{program}+="/bin/sh -c 'udevadm test-builtin uaccess /sys/%p/../../hidraw/hidraw*'""#,
];

fn executable_rule_key() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"(?:^|,\s*)(?:RUN(?:\{[^}]*\})?|PROGRAM|IMPORT(?:\{[^}]*\})?)\s*\+?=")
            .expect("regex válida")
    })
}

fn priority_prefix() -> &'static Regex {
    static CELL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    CELL.get_or_init(|| Regex::new(r"^\d+-").expect("regex válida"))
}

/// Rechaza reglas que pueden ejecutar comandos inesperados a través de udev.
pub fn validate_rule_text(text: &str, filename: &str) -> Result<String, String> {
    if text.contains('\0') {
        return Err(tr!(
            "La regla {filename!r} contiene datos binarios no permitidos.",
            "filename" => filename
        ));
    }
    for (index, line) in text.lines().enumerate() {
        let line_number = index + 1;
        let stripped = line.trim();
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        if ALLOWED_RUN_LINES.contains(&stripped) {
            continue;
        }
        if executable_rule_key().is_match(stripped) {
            return Err(tr!(
                "La regla {filename!r} contiene una directiva ejecutable no permitida en la línea {line}.",
                "filename" => filename,
                "line" => line_number
            ));
        }
    }
    Ok(text.to_string())
}

/// Un paquete de reglas externas incluido como archivo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preset {
    pub id: String,
    pub title: String,
    pub description: String,
    pub zip_name: String,
    pub prefix: String,
    pub url: String,
    pub archive_prefix: String,
    pub archive_markers: Vec<String>,
    pub category: String,
    pub trigger: String,
    pub license: String,
    pub upstream: String,
}

/// Los tres paquetes que la aplicación conoce.
pub fn presets() -> Vec<Preset> {
    let steam = Preset {
        id: "steam-devices".into(),
        title: "steam-devices".into(),
        description: tr!(
            "Permisos de Valve para Steam Controller, DualShock/DualSense, mandos de Nintendo y otros dispositivos compatibles con Steam."
        ),
        zip_name: "steam-devices.zip".into(),
        prefix: "71-".into(),
        url: STEAM_ZIP.into(),
        archive_prefix: "steam-devices".into(),
        archive_markers: vec!["steam-input.rules".into(), "steam-vr.rules".into()],
        category: "steam".into(),
        trigger: "change".into(),
        license: "MIT".into(),
        upstream: STEAM_DEVICES_URL.into(),
    };
    let game_devices = Preset {
        id: "game-devices-udev".into(),
        title: "game-devices-udev".into(),
        description: tr!(
            "Reglas de la comunidad para mandos que el kernel o la regla generada por la aplicación no cubren."
        ),
        zip_name: "game-devices-udev.zip".into(),
        prefix: "71-".into(),
        url: GAME_DEVICES_ZIP.into(),
        archive_prefix: "game-devices-udev".into(),
        archive_markers: vec![
            "-gdu.rules".into(),
            "uinput-dev-early-creation.rules".into(),
        ],
        category: "game-devices".into(),
        trigger: "add".into(),
        license: "MIT".into(),
        upstream: GAME_DEVICES_URL.into(),
    };
    let joystick_blacklist = Preset {
        id: "joystick-blacklist".into(),
        title: "udev-joystick-blacklist".into(),
        description: tr!(
            "Evita que teclados, ratones, tabletas y controladores de LED que el kernel expone como joysticks aparezcan como mandos."
        ),
        zip_name: "udev-joystick-blacklist.zip".into(),
        prefix: "65-".into(),
        url: JOYSTICK_BLACKLIST_ZIP.into(),
        archive_prefix: "udev-joystick-blacklist".into(),
        archive_markers: vec!["these-are-not-joysticks".into()],
        category: "joystick-blacklist".into(),
        trigger: "change".into(),
        license: "Public domain".into(),
        upstream: JOYSTICK_BLACKLIST_URL.into(),
    };
    vec![steam, game_devices, joystick_blacklist]
}

pub fn steam_preset() -> Vec<Preset> {
    presets().into_iter().take(1).collect()
}

pub fn game_devices_preset() -> Vec<Preset> {
    presets().into_iter().skip(1).take(1).collect()
}

pub fn joystick_blacklist_preset() -> Vec<Preset> {
    presets().into_iter().skip(2).collect()
}

/// Reglas descubiertas dentro de un archivo, listas para instalar.
#[derive(Debug, Clone, Default)]
pub struct RuleDiscovery {
    pub files: FileMap,
    pub skipped: Vec<(String, String)>,
}

impl RuleDiscovery {
    pub fn names(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }
}

/// Busca una regla por id; devuelve `None` si no existe.
pub fn get_preset(preset_id: &str) -> Option<Preset> {
    presets().into_iter().find(|preset| preset.id == preset_id)
}

/// Resuelve paquetes y alias de reglas preconfiguradas.
pub fn select_presets(selection: &str) -> Result<Vec<Preset>, String> {
    let selection = selection.trim();
    let mut result: Vec<Preset> = Vec::new();
    for item in selection.split(',') {
        let item = item.trim().to_lowercase();
        if item.is_empty() {
            continue;
        }
        let selected: Vec<Preset> = if matches!(item.as_str(), "steam" | "valve" | "steam-devices")
        {
            steam_preset()
        } else if matches!(
            item.as_str(),
            "game-devices-udev" | "game-devices" | "fabiscafe" | "gdu"
        ) {
            game_devices_preset()
        } else if matches!(
            item.as_str(),
            "joystick-blacklist" | "udev-joystick-blacklist" | "blacklist" | "denilsonsa"
        ) {
            joystick_blacklist_preset()
        } else if item == "all" {
            presets()
        } else {
            return Err(tr!(
                "Selección no válida: {selection!r}. Usá steam, game-devices-udev, udev-joystick-blacklist o all.",
                "selection" => item
            ));
        };
        for preset in selected {
            if !result.iter().any(|existing| existing.id == preset.id) {
                result.push(preset);
            }
        }
    }
    if result.is_empty() {
        return Err(tr!("No se seleccionó ninguna regla preconfigurada."));
    }
    Ok(result)
}

fn user_data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".local/share"))
        })
}

fn user_preset_dir() -> Option<PathBuf> {
    user_data_home().map(|directory| directory.join("udev-rule-generator/presets"))
}

/// Directorio donde la instalación nativa deja los ZIP incluidos.
pub fn preset_dir() -> PathBuf {
    if let Some(value) = std::env::var_os("UDEV_RULE_GENERATOR_PRESETS") {
        return PathBuf::from(value);
    }
    if let Some(directory) = user_preset_dir() {
        if directory.is_dir() {
            return directory;
        }
    }
    for installed in [
        "/usr/local/share/udev-rule-generator/presets",
        "/usr/share/udev-rule-generator/presets",
    ] {
        let installed = Path::new(installed);
        if installed.is_dir() {
            return installed.to_path_buf();
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(directory) = exe.parent() {
            let candidate = directory.join("../share/udev-rule-generator/presets");
            if candidate.is_dir() {
                return candidate;
            }
            let candidate = directory.join("../../data/presets");
            if candidate.is_dir() {
                return candidate;
            }
        }
    }
    if let Some(directory) = user_preset_dir() {
        return directory;
    }
    PathBuf::from("data/presets")
}

fn preset_url_allowed(preset: &Preset) -> bool {
    let url = preset.url.as_str();
    let known_url = [STEAM_ZIP, GAME_DEVICES_ZIP, JOYSTICK_BLACKLIST_ZIP].contains(&url);
    let host_allowed = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split('/').next())
        .is_some_and(|host| ALLOWED_HOSTS.contains(&host));
    known_url && host_allowed
}

fn read_preset_file(path: &Path, preset: &Preset) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| {
        let detail = error
            .raw_os_error()
            .map(|code| {
                let text = std::io::Error::from_raw_os_error(code).to_string();
                match text.rfind(" (os error ") {
                    Some(index) => text[..index].to_string(),
                    None => text,
                }
            })
            .unwrap_or_else(|| error.to_string());
        tr!(
            "No se pudo leer el archivo incluido {name}: {error}",
            "name" => preset.zip_name.clone(),
            "error" => detail
        )
    })
}

/// Devuelve el ZIP incluido en la aplicación.
pub fn read_bundled_zip(preset: &Preset) -> Result<Vec<u8>, String> {
    let path = preset_dir().join(&preset.zip_name);
    read_preset_file(&path, preset)
}

fn download_bundled_zip(preset: &Preset, destination: &Path) -> Result<(), String> {
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-redirs",
            "5",
            "--connect-timeout",
            "15",
            "--max-time",
            "120",
            "--max-filesize",
            &MAX_ARCHIVE_BYTES.to_string(),
            "--user-agent",
            &format!("udev-rule-generator/{}", crate::__VERSION),
            "--output",
            destination
                .to_str()
                .ok_or_else(|| tr!("Ruta de descarga no válida."))?,
            &preset.url,
        ])
        .output()
        .map_err(|error| {
            tr!(
                "No se pudo descargar {name}: {error}",
                "name" => preset.zip_name.clone(),
                "error" => error.to_string()
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let detail = if stderr.is_empty() {
            tr!(
                "curl terminó con código {code}",
                "code" => output.status.code().unwrap_or(-1)
            )
        } else {
            stderr
        };
        return Err(tr!(
            "No se pudo descargar {name}: {error}",
            "name" => preset.zip_name.clone(),
            "error" => detail
        ));
    }
    Ok(())
}

/// Devuelve el ZIP del paquete, descargándolo solo si falta en disco.
///
/// La descarga se limita a las tres URLs fijadas de los presets oficiales.
pub fn ensure_bundled_zip(preset: &Preset) -> Result<Vec<u8>, String> {
    let local_path = preset_dir().join(&preset.zip_name);
    if local_path.is_file() {
        return read_preset_file(&local_path, preset);
    }
    if !preset_url_allowed(preset) {
        return Err(tr!(
            "La URL del paquete {name} no está permitida.",
            "name" => preset.title.clone()
        ));
    }
    let safe_name = crate::host::safe_filename(&preset.zip_name)?;
    let directory = std::env::var_os("UDEV_RULE_GENERATOR_PRESETS")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(user_preset_dir)
        .unwrap_or_else(preset_dir);
    std::fs::create_dir_all(&directory).map_err(|error| {
        tr!(
            "No se pudo descargar {name}: {error}",
            "name" => preset.zip_name.clone(),
            "error" => error.to_string()
        )
    })?;
    let destination = directory.join(safe_name);
    let partial = directory.join(format!(".{safe_name}.{}.part", std::process::id()));
    let result = (|| -> Result<Vec<u8>, String> {
        download_bundled_zip(preset, &partial)?;
        let data = read_preset_file(&partial, preset)?;
        if data.len() > MAX_ARCHIVE_BYTES {
            return Err(tr!(
                "El archivo de {name} es demasiado grande.",
                "name" => preset.title.clone()
            ));
        }
        if !archive_matches_preset(&data, preset) {
            return Err(tr!(
                "El contenido del archivo no corresponde a {name}.",
                "name" => preset.title.clone()
            ));
        }
        discover_archive(&data, preset)?;
        std::fs::rename(&partial, &destination).map_err(|error| {
            tr!(
                "No se pudo descargar {name}: {error}",
                "name" => preset.zip_name.clone(),
                "error" => error.to_string()
            )
        })?;
        Ok(data)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

const ARCHIVE_SUFFIXES: &[&str] = &[".zip", ".tar.gz", ".tgz"];

/// Rechaza archivos de otro paquete o con una extensión no soportada.
pub fn matches_zip_name(preset: &Preset, filename: &str) -> bool {
    let name = Path::new(filename)
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !ARCHIVE_SUFFIXES.iter().any(|suffix| name.ends_with(suffix)) {
        return false;
    }
    for other in presets() {
        if other.archive_prefix.is_empty() {
            continue;
        }
        if name.starts_with(&other.archive_prefix.to_lowercase()) {
            return other.id == preset.id;
        }
    }
    true
}

fn is_zip(data: &[u8]) -> bool {
    data.starts_with(b"PK\x03\x04")
        || data.starts_with(b"PK\x05\x06")
        || data.starts_with(b"PK\x07\x08")
}

fn archive_entry_names(data: &[u8]) -> Vec<String> {
    if is_zip(data) {
        let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(data)) else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for index in 0..archive.len() {
            match archive.by_index(index) {
                Ok(entry) => {
                    if !entry.is_dir() {
                        names.push(entry.name().to_string());
                    }
                }
                Err(_) => return Vec::new(),
            }
        }
        return names;
    }
    let mut names = Vec::new();
    let cursor = Cursor::new(data);
    let reader: Box<dyn Read> = if data.starts_with(&[0x1f, 0x8b]) {
        Box::new(flate2::read::GzDecoder::new(cursor))
    } else {
        Box::new(cursor)
    };
    let mut tar_archive = tar::Archive::new(reader);
    let Ok(mut archive) = tar_archive.entries() else {
        return Vec::new();
    };
    for entry in archive.by_ref() {
        let Ok(entry) = entry else {
            return Vec::new();
        };
        if entry.header().entry_type().is_file() {
            if let Ok(path) = entry.path() {
                names.push(path.to_string_lossy().into_owned());
            }
        }
    }
    names
}

/// Indica si el contenido del archivo corresponde al paquete.
pub fn archive_matches_preset(data: &[u8], preset: &Preset) -> bool {
    if data.len() > MAX_ARCHIVE_BYTES || preset.archive_prefix.is_empty() {
        return false;
    }
    let names = archive_entry_names(data);
    if names.is_empty() {
        return false;
    }
    let prefix = preset.archive_prefix.to_lowercase();
    let roots: std::collections::HashSet<String> = names
        .iter()
        .filter(|name| name.contains('/'))
        .map(|name| name.split('/').next().unwrap_or("").to_lowercase())
        .collect();
    if roots.iter().any(|root| root.starts_with(&prefix)) {
        return true;
    }
    let rules: Vec<String> = names
        .iter()
        .filter(|name| name.to_lowercase().ends_with(".rules"))
        .map(|name| {
            Path::new(name)
                .file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        })
        .collect();
    preset.archive_markers.iter().any(|marker| {
        let marker = marker.to_lowercase();
        rules.iter().any(|rule| rule.contains(&marker))
    })
}

/// Nombre final de una regla descubierta dentro del archivo.
pub fn target_rule_name(preset: &Preset, source: &str) -> Result<String, String> {
    let mut basename = Path::new(source)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    basename = priority_prefix().replace(&basename, "").into_owned();
    if !basename.ends_with(".rules") {
        basename.push_str(".rules");
    }
    let name = format!("{}{}", preset.prefix, basename);
    validate_rule_filename(&name)?;
    Ok(name)
}

/// Añade la cabecera de procedencia al texto de una regla.
pub fn build_preset_content(preset: &Preset, text: &str, source_name: Option<&str>) -> String {
    let header = [
        tr!(
            "# Instalado por udev-rule-generator {version}",
            "version" => crate::__VERSION
        ),
        tr!(
            "# Preconfigurada: {title}",
            "title" => preset.title.clone()
        ),
        tr!(
            "# Origen: {source} ({license})",
            "source" => preset.upstream.clone(),
            "license" => preset.license.clone()
        ),
        tr!(
            "# Archivo original: {source}",
            "source" => source_name.unwrap_or(&preset.title).to_string()
        ),
        BODY_MARKER.to_string(),
        String::new(),
    ];
    let mut content = header.join("\n");
    content.push_str(text.trim_start_matches('\n'));
    content
}

fn is_rule_name(filename: &str) -> bool {
    let parts: Vec<&str> = filename.split('/').collect();
    filename.ends_with(".rules") && !parts.contains(&"__MACOSX")
}

fn archive_error(preset: &Preset) -> String {
    tr!(
        "El archivo {name} no es un ZIP ni un TAR.GZ válido.",
        "name" => preset.title.clone()
    )
}

struct Candidates {
    files: indexmap::IndexMap<String, Vec<(usize, String, String)>>,
    skipped: Vec<(String, String)>,
}

fn discover_candidates(data: &[u8], preset: &Preset) -> Result<Candidates, String> {
    let mut candidates: indexmap::IndexMap<String, Vec<(usize, String, String)>> =
        indexmap::IndexMap::new();
    let mut skipped: Vec<(String, String)> = Vec::new();
    let mut entries = 0usize;

    let consider = |filename: &str,
                    size: usize,
                    raw: Option<&[u8]>,
                    candidates: &mut indexmap::IndexMap<String, Vec<(usize, String, String)>>,
                    skipped: &mut Vec<(String, String)>,
                    entries: &mut usize| {
        *entries += 1;
        if size > MAX_RULE_BYTES {
            skipped.push((
                filename.to_string(),
                tr!("supera el tamaño máximo permitido"),
            ));
            return;
        }
        let Some(raw) = raw else {
            skipped.push((
                filename.to_string(),
                tr!("supera el tamaño máximo permitido"),
            ));
            return;
        };
        let Ok(text) = std::str::from_utf8(raw) else {
            skipped.push((
                filename.to_string(),
                "'utf-8' codec can't decode bytes".to_string(),
            ));
            return;
        };
        let text = match validate_rule_text(text, filename) {
            Ok(text) => text,
            Err(message) => {
                skipped.push((filename.to_string(), message));
                return;
            }
        };
        let install_name = match target_rule_name(preset, filename) {
            Ok(name) => name,
            Err(message) => {
                skipped.push((filename.to_string(), message));
                return;
            }
        };
        let depth = filename.split('/').filter(|part| !part.is_empty()).count();
        candidates
            .entry(install_name)
            .or_default()
            .push((depth, filename.to_string(), text));
    };

    if is_zip(data) {
        let mut archive =
            zip::ZipArchive::new(Cursor::new(data)).map_err(|_| archive_error(preset))?;
        let mut names = Vec::new();
        for index in 0..archive.len() {
            let Ok(entry) = archive.by_index(index) else {
                continue;
            };
            if entry.is_dir() || !is_rule_name(entry.name()) {
                continue;
            }
            names.push((index, entry.name().to_string(), entry.size() as usize));
        }
        for (index, name, size) in names {
            if size > MAX_RULE_BYTES {
                consider(
                    &name,
                    size,
                    None,
                    &mut candidates,
                    &mut skipped,
                    &mut entries,
                );
                continue;
            }
            let mut raw = Vec::new();
            let Ok(mut entry) = archive.by_index(index) else {
                skipped.push((name, "no se pudo leer el archivo".to_string()));
                continue;
            };
            if entry.read_to_end(&mut raw).is_err() {
                skipped.push((name, "no se pudo leer el archivo".to_string()));
                continue;
            }
            consider(
                &name,
                raw.len(),
                Some(&raw),
                &mut candidates,
                &mut skipped,
                &mut entries,
            );
        }
    } else {
        let cursor = Cursor::new(data);
        let reader: Box<dyn Read> = if data.starts_with(&[0x1f, 0x8b]) {
            Box::new(flate2::read::GzDecoder::new(cursor))
        } else {
            Box::new(cursor)
        };
        let mut tar_archive = tar::Archive::new(reader);
        let mut archive = tar_archive.entries().map_err(|_| archive_error(preset))?;
        let mut items: Vec<(String, usize, Vec<u8>)> = Vec::new();
        for entry in archive.by_ref() {
            let Ok(mut entry) = entry else {
                continue;
            };
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let Ok(path) = entry.path() else {
                continue;
            };
            let name = path.to_string_lossy().into_owned();
            if !is_rule_name(&name) {
                continue;
            }
            let size = entry.header().size().unwrap_or(0) as usize;
            let mut raw = Vec::new();
            if size <= MAX_RULE_BYTES && entry.read_to_end(&mut raw).is_err() {
                skipped.push((name, "no se pudo leer el archivo".to_string()));
                continue;
            }
            items.push((name, size, raw));
        }
        for (name, size, raw) in items {
            let slice = if size > MAX_RULE_BYTES {
                None
            } else {
                Some(raw.as_slice())
            };
            consider(
                &name,
                size,
                slice,
                &mut candidates,
                &mut skipped,
                &mut entries,
            );
        }
    }

    if entries == 0 {
        return Err(tr!(
            "El archivo no contiene ningún archivo .rules utilizable."
        ));
    }
    Ok(Candidates {
        files: candidates,
        skipped,
    })
}

/// Descubre cada `.rules` del ZIP o TAR.GZ y prepara su instalación.
pub fn discover_archive(data: &[u8], preset: &Preset) -> Result<RuleDiscovery, String> {
    if data.len() > MAX_ARCHIVE_BYTES {
        return Err(tr!(
            "El archivo de {name} es demasiado grande.",
            "name" => preset.title.clone()
        ));
    }
    let mut discovery = discover_candidates(data, preset)?;
    let mut files = FileMap::new();
    for (install_name, items) in discovery.files.iter() {
        let mut items = items.clone();
        items.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
        let (_, source, text) = items[0].clone();
        files.insert(
            install_name.clone(),
            build_preset_content(preset, &text, Some(&source)),
        );
        for (_, other_source, _) in &items[1..] {
            discovery.skipped.push((
                other_source.clone(),
                tr!(
                    "otra copia de {name} dentro del archivo",
                    "name" => install_name.clone()
                ),
            ));
        }
    }
    if files.is_empty() {
        return Err(tr!("El archivo no contiene reglas utilizables."));
    }
    Ok(RuleDiscovery {
        files,
        skipped: discovery.skipped,
    })
}

/// Devuelve los nombres finales descubiertos en cada archivo.
pub fn preset_filenames(
    presets: &[Preset],
    archives: Option<&std::collections::HashMap<String, Vec<u8>>>,
) -> Result<std::collections::BTreeSet<String>, String> {
    let mut names = std::collections::BTreeSet::new();
    for preset in presets {
        let data = match archives.and_then(|archives| archives.get(&preset.id)) {
            Some(data) => data.clone(),
            None => read_bundled_zip(preset)?,
        };
        names.extend(discover_archive(&data, preset)?.names());
    }
    Ok(names)
}

/// Prepara un paquete completo a partir de cada archivo.
pub fn preset_files(
    presets: &[Preset],
    archives: Option<&std::collections::HashMap<String, Vec<u8>>>,
) -> Result<FileMap, String> {
    let mut files = FileMap::new();
    for preset in presets {
        let data = match archives.and_then(|archives| archives.get(&preset.id)) {
            Some(data) => data.clone(),
            None => ensure_bundled_zip(preset)?,
        };
        files.extend(discover_archive(&data, preset)?.files);
    }
    Ok(files)
}

/// `add` si alguna regla necesita reautorizar USB; `change` si no.
pub fn presets_trigger(presets: &[Preset]) -> String {
    if presets.iter().any(|preset| preset.trigger == "add") {
        "add".to_string()
    } else {
        "change".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_aliases() {
        assert_eq!(select_presets("steam").unwrap()[0].id, "steam-devices");
        assert_eq!(select_presets("gdu").unwrap()[0].id, "game-devices-udev");
        assert_eq!(select_presets("all").unwrap().len(), 3);
        assert!(select_presets("nope").is_err());
        assert!(select_presets("").is_err());
    }

    #[test]
    fn only_pinned_preset_urls_are_downloadable() {
        for preset in presets() {
            assert!(preset_url_allowed(&preset));
        }
        let mut custom = steam_preset().remove(0);
        custom.url = "https://example.com/rules.zip".into();
        assert!(!preset_url_allowed(&custom));
    }

    #[test]
    fn rejects_executable_rules() {
        let rule = "ACTION!=\"remove\", RUN+=\"/bin/sh -c evil\"";
        assert!(validate_rule_text(rule, "x.rules").is_err());
        assert!(validate_rule_text("# RUN+=x\n", "x.rules").is_ok());
        assert!(validate_rule_text("ACTION!=\"remove\", TAG+=\"uaccess\"", "x.rules").is_ok());
    }

    #[test]
    fn target_names_strip_priority() {
        let preset = &steam_preset()[0];
        assert_eq!(
            target_rule_name(preset, "repo/src/71-steam-input.rules").unwrap(),
            "71-steam-input.rules"
        );
        assert_eq!(
            target_rule_name(preset, "repo/src/steam-input").unwrap(),
            "71-steam-input.rules"
        );
    }

    #[test]
    fn matches_archive_names() {
        let preset = &steam_preset()[0];
        assert!(matches_zip_name(preset, "steam-devices-1.2.zip"));
        assert!(matches_zip_name(preset, "v1.2.tar.gz"));
        assert!(!matches_zip_name(preset, "game-devices-udev-1.2.zip"));
        assert!(matches_zip_name(preset, "rules.zip"));
        assert!(!matches_zip_name(preset, "rules.txt"));
    }

    #[test]
    fn discovers_rules_in_zip() {
        let mut buffer = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(Cursor::new(&mut buffer));
            let options = zip::write::SimpleFileOptions::default();
            writer
                .start_file("repo/71-steam-input.rules", options)
                .unwrap();
            std::io::Write::write_all(&mut writer, b"ACTION!=\"remove\", TAG+=\"uaccess\"\n")
                .unwrap();
            writer.finish().unwrap();
        }
        let preset = &steam_preset()[0];
        assert!(archive_matches_preset(&buffer, preset));
        let discovery = discover_archive(&buffer, preset).unwrap();
        let content = discovery.files.get("71-steam-input.rules").expect("regla");
        assert!(content.starts_with("# Instalado por udev-rule-generator 1.19.0\n"));
        assert!(content.contains(BODY_MARKER));
        assert!(content.ends_with("TAG+=\"uaccess\"\n"));
    }
}
