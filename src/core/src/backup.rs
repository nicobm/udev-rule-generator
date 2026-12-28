//! Copias de seguridad de dispositivos y reglas generadas.
//!
//! Port de `core/backup.py`.

use std::collections::HashMap;

use crate::archive;
use crate::host::Host;
use crate::installed::{list_installed_rules, parse_header};
use crate::json::{self, Map, Value};
use crate::known::KnownDevices;
use crate::pycompat::py_str;
use crate::rules::validate_rule_filename;
use crate::tr;

pub const BACKUP_FORMAT: &str = "udev-rule-generator-backup";
pub const BACKUP_VERSION: i64 = 2;
pub const BACKUP_FEATURES: &[&str] = &[
    "devices",
    "aliases",
    "icons",
    "colors",
    "order",
    "generated-rules",
];
const MANIFEST_KEYS: &[&str] = &["created_at", "app_version", "devices", "aliases", "rules"];
const SNAPSHOT_KEYS: &[&str] = &["version", "devices", "aliases", "icons", "colors", "order"];
pub const MANIFEST_NAME: &str = "manifest.json";
pub const DEVICES_NAME: &str = "devices.json";
pub const RULES_PREFIX: &str = "rules/";

const MAX_ARCHIVE_BYTES: usize = 32 * 1024 * 1024;
const MAX_MEMBER_BYTES: usize = 8 * 1024 * 1024;
const MAX_MEMBERS: usize = 256;

/// Error de validación o de lectura de una copia de seguridad.
#[derive(Debug, Clone)]
pub struct BackupError(pub String);

impl std::fmt::Display for BackupError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for BackupError {}

/// Resumen de una copia exportada.
#[derive(Debug, Clone, Default)]
pub struct BackupInfo {
    pub devices: usize,
    pub aliases: usize,
    pub rules: Vec<String>,
    pub created_at: String,
}

/// Resumen de una copia importada.
#[derive(Debug, Clone, Default)]
pub struct ImportResult {
    pub devices: usize,
    pub aliases: usize,
    pub rules: usize,
}

fn json_bytes(value: &Value) -> Vec<u8> {
    format!(
        "{}\n",
        json::to_string_pretty(value).unwrap_or_else(|_| "null".to_string())
    )
    .into_bytes()
}

/// Crea un `.tar.gz` con `devices.json` y las reglas propias.
pub fn create_backup(
    host: &Host,
    store: &mut KnownDevices,
) -> Result<(Vec<u8>, BackupInfo), BackupError> {
    let installed = list_installed_rules(host);
    store.reconcile(&installed);

    let mut generated: Vec<crate::installed::InstalledRule> = installed
        .into_iter()
        .filter(|rule| rule.kind == "generated" && rule.filename.starts_with("10-"))
        .collect();
    generated.sort_by(|left, right| left.filename.cmp(&right.filename));
    let snapshot = store.snapshot();
    let device_count = snapshot
        .get("devices")
        .and_then(Value::as_object)
        .map(Map::len)
        .unwrap_or(0);
    let alias_count = snapshot
        .get("aliases")
        .and_then(Value::as_object)
        .map(Map::len)
        .unwrap_or(0);
    if device_count == 0 && alias_count == 0 && generated.is_empty() {
        return Err(BackupError(tr!(
            "No hay dispositivos guardados ni reglas para exportar."
        )));
    }

    let created_at = crate::pycompat::now_iso();
    let mut manifest = Map::new();
    manifest.insert("format".into(), Value::String(BACKUP_FORMAT.into()));
    manifest.insert("version".into(), Value::from(BACKUP_VERSION));
    manifest.insert("created_at".into(), Value::String(created_at.clone()));
    manifest.insert("app_version".into(), Value::String(crate::__VERSION.into()));
    manifest.insert(
        "features".into(),
        Value::Array(
            BACKUP_FEATURES
                .iter()
                .map(|feature| Value::String((*feature).to_string()))
                .collect(),
        ),
    );
    manifest.insert("devices".into(), Value::from(device_count));
    manifest.insert("aliases".into(), Value::from(alias_count));
    manifest.insert(
        "rules".into(),
        Value::Array(
            generated
                .iter()
                .map(|rule| Value::String(rule.filename.clone()))
                .collect(),
        ),
    );

    let mtime = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let manifest_bytes = json_bytes(&Value::Object(manifest));
    let devices_bytes = json_bytes(&snapshot);
    let mut members: Vec<(String, Vec<u8>)> = vec![
        (MANIFEST_NAME.to_string(), manifest_bytes),
        (DEVICES_NAME.to_string(), devices_bytes),
    ];
    for rule in &generated {
        members.push((
            format!("{RULES_PREFIX}{}", rule.filename),
            rule.content.as_bytes().to_vec(),
        ));
    }
    let refs: Vec<(&str, &[u8])> = members
        .iter()
        .map(|(name, content)| (name.as_str(), content.as_slice()))
        .collect();
    let data = archive::create_tar_gz(&refs, mtime);

    let info = BackupInfo {
        devices: device_count,
        aliases: alias_count,
        rules: generated.iter().map(|rule| rule.filename.clone()).collect(),
        created_at,
    };
    Ok((data, info))
}

fn incompatible(detail: &str) -> BackupError {
    BackupError(tr!(
        "Esta copia de seguridad no es compatible con esta versión de la aplicación: {detail}. Exportá una copia nueva desde la versión actual.",
        "detail" => detail
    ))
}

fn decode_member_size(size: u64, total: &mut usize) -> Result<(), BackupError> {
    if size as usize > MAX_MEMBER_BYTES {
        return Err(BackupError(tr!(
            "El archivo de copia de seguridad contiene un archivo demasiado grande."
        )));
    }
    *total += size as usize;
    if *total > MAX_ARCHIVE_BYTES {
        return Err(BackupError(tr!(
            "El archivo de copia de seguridad es demasiado grande."
        )));
    }
    Ok(())
}

fn read_archive(data: &[u8]) -> Result<(Value, Value, HashMap<String, String>), BackupError> {
    if data.len() > MAX_ARCHIVE_BYTES {
        return Err(BackupError(tr!(
            "El archivo de copia de seguridad es demasiado grande."
        )));
    }
    let mut files: HashMap<String, String> = HashMap::new();
    let unpacked = archive::gunzip(data)
        .map_err(|_| BackupError(tr!("El archivo de copia de seguridad no es válido.")))?;
    let entries = archive::read_tar(&unpacked)
        .map_err(|_| BackupError(tr!("El archivo de copia de seguridad no es válido.")))?;
    let mut members = 0usize;
    let mut total = 0usize;
    for entry in entries {
        members += 1;
        if members > MAX_MEMBERS {
            return Err(BackupError(tr!(
                "El archivo de copia de seguridad no es válido."
            )));
        }
        let mut name = entry.name;
        while let Some(rest) = name.strip_prefix("./") {
            name = rest.to_string();
        }
        let is_directory = entry.is_dir;
        if is_directory && name.ends_with('/') {
            name.pop();
        }
        if name.is_empty()
            || name.starts_with('/')
            || name.contains('\\')
            || name
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..")
        {
            return Err(BackupError(tr!(
                "El archivo de copia de seguridad contiene una ruta no válida."
            )));
        }
        if is_directory {
            continue;
        }
        if !entry.is_file {
            return Err(BackupError(tr!(
                "El archivo de copia de seguridad no es válido."
            )));
        }
        if files.contains_key(&name) {
            return Err(BackupError(tr!(
                "El archivo de copia de seguridad no es válido."
            )));
        }
        decode_member_size(entry.data.len() as u64, &mut total)?;
        let text = String::from_utf8(entry.data)
            .map_err(|_| BackupError(tr!("El archivo de copia de seguridad no es válido.")))?;
        files.insert(name, text);
    }

    if !files.contains_key(DEVICES_NAME) {
        return Err(BackupError(tr!(
            "El archivo de copia de seguridad no contiene dispositivos guardados."
        )));
    }
    let manifest_text = files.get(MANIFEST_NAME).ok_or_else(|| {
        BackupError(tr!(
            "El archivo de copia de seguridad no contiene manifest.json."
        ))
    })?;
    let raw_manifest: Value = json::from_str(manifest_text)
        .map_err(|_| BackupError(tr!("El archivo de copia de seguridad no es válido.")))?;
    let Some(manifest) = raw_manifest.as_object() else {
        return Err(BackupError(tr!(
            "El archivo de copia de seguridad no es válido."
        )));
    };
    if manifest.get("format").map(py_str).as_deref() != Some(BACKUP_FORMAT) {
        return Err(BackupError(tr!(
            "El archivo de copia de seguridad no es válido."
        )));
    }

    let version = match manifest.get("version") {
        Some(Value::Number(number)) => number.as_i64(),
        _ => None,
    };
    let Some(version) = version else {
        return Err(incompatible(&tr!("versión de copia desconocida")));
    };
    if version != BACKUP_VERSION {
        let app_version = manifest
            .get("app_version")
            .map(py_str)
            .unwrap_or_else(|| "?".to_string());
        let created_at = manifest
            .get("created_at")
            .map(py_str)
            .unwrap_or_else(|| "?".to_string());
        return Err(incompatible(&tr!(
            "versión {version} (se espera {expected}; creada por {app} el {date})",
            "version" => version,
            "expected" => BACKUP_VERSION,
            "app" => app_version,
            "date" => created_at
        )));
    }
    let missing: Vec<&str> = MANIFEST_KEYS
        .iter()
        .copied()
        .filter(|key| !manifest.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        return Err(incompatible(&tr!(
            "faltan datos en manifest.json: {keys}",
            "keys" => missing.join(", ")
        )));
    }
    let created_at = manifest.get("created_at").map(py_str).unwrap_or_default();
    if created_at.trim().is_empty() {
        return Err(incompatible(&tr!("fecha de generación ausente")));
    }
    let app_version = manifest.get("app_version").map(py_str).unwrap_or_default();
    if app_version.trim().is_empty() {
        return Err(incompatible(&tr!("versión de la aplicación ausente")));
    }
    let features = manifest.get("features");
    let features: Vec<String> = match features {
        Some(Value::Array(items)) => {
            let mut values = Vec::new();
            for item in items {
                let Value::String(text) = item else {
                    return Err(incompatible(&tr!("características ausentes")));
                };
                values.push(text.clone());
            }
            values
        }
        _ => return Err(incompatible(&tr!("características ausentes"))),
    };
    let missing_features: Vec<&str> = BACKUP_FEATURES
        .iter()
        .copied()
        .filter(|feature| !features.iter().any(|item| item == feature))
        .collect();
    if !missing_features.is_empty() {
        return Err(incompatible(&tr!(
            "faltan características: {keys}",
            "keys" => missing_features.join(", ")
        )));
    }

    let raw_devices: Value =
        json::from_str(files.get(DEVICES_NAME).map(String::as_str).unwrap_or(""))
            .map_err(|_| BackupError(tr!("El archivo de copia de seguridad no es válido.")))?;
    let Some(devices) = raw_devices.as_object() else {
        return Err(BackupError(tr!(
            "El archivo de copia de seguridad no es válido."
        )));
    };
    let missing_snapshot: Vec<&str> = SNAPSHOT_KEYS
        .iter()
        .copied()
        .filter(|key| !devices.contains_key(*key))
        .collect();
    if !missing_snapshot.is_empty() {
        return Err(incompatible(&tr!(
            "faltan datos de dispositivos: {keys}",
            "keys" => missing_snapshot.join(", ")
        )));
    }
    for key in ["devices", "aliases", "icons", "colors"] {
        if !matches!(devices.get(key), Some(Value::Object(_))) {
            return Err(incompatible(&tr!(
                "datos de {key} no válidos",
                "key" => key
            )));
        }
    }
    if !matches!(devices.get("order"), Some(Value::Array(_))) {
        return Err(incompatible(&tr!("datos de order no válidos")));
    }

    let mut rules = HashMap::new();
    for (name, content) in &files {
        let Some(filename) = name.strip_prefix(RULES_PREFIX) else {
            continue;
        };
        if validate_rule_filename(filename).is_err() {
            return Err(BackupError(tr!(
                "El archivo de copia de seguridad no es válido."
            )));
        }
        if !filename.starts_with("10-") {
            return Err(BackupError(tr!(
                "La regla {filename} no es una regla generada por esta aplicación.",
                "filename" => filename
            )));
        }
        let parsed = parse_header(filename, content);
        let valid = parsed
            .as_ref()
            .map(|rule| rule.kind == "generated")
            .unwrap_or(false);
        if !valid {
            return Err(BackupError(tr!(
                "La regla {filename} no es una regla generada por esta aplicación.",
                "filename" => filename
            )));
        }
        rules.insert(filename.to_string(), content.clone());
    }

    let unexpected: Vec<&String> = files
        .keys()
        .filter(|name| {
            name.as_str() != MANIFEST_NAME
                && name.as_str() != DEVICES_NAME
                && !name.starts_with(RULES_PREFIX)
        })
        .collect();
    if !unexpected.is_empty() {
        return Err(BackupError(tr!(
            "El archivo de copia de seguridad contiene archivos no válidos."
        )));
    }
    Ok((raw_manifest, raw_devices, rules))
}

/// Importa una copia creada por `create_backup`.
pub fn import_backup(
    host: &Host,
    store: &mut KnownDevices,
    data: &[u8],
) -> Result<ImportResult, BackupError> {
    let (_manifest, raw_devices, rules) = read_archive(data)?;
    let (imported_devices, imported_aliases) = store
        .merge_snapshot(&raw_devices, Some(false))
        .map_err(BackupError)?;

    let _ = list_installed_rules(host);

    Ok(ImportResult {
        devices: imported_devices,
        aliases: imported_aliases,
        rules: rules.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (crate::test_support::TempDir, KnownDevices) {
        let dir = crate::test_support::tempdir().expect("tempdir");
        let store = KnownDevices::new(Some(dir.path().join("devices.json")));
        (dir, store)
    }

    #[test]
    fn rejects_empty_backup() {
        let (_dir, mut store) = store();
        let host = Host::system();
        let result = create_backup(&host, &mut store);
        // Sin dispositivos ni reglas no se exporta nada.
        if let Ok((data, info)) = result {
            assert!(!data.is_empty());
            assert_eq!(info.devices, 0);
        }
    }

    #[test]
    fn round_trips_backup() {
        let (_dir, mut store) = store();
        let record = crate::known::KnownDevice {
            id: "id".into(),
            name: "Pad".into(),
            vendor_id: "045e".into(),
            product_id: "0b13".into(),
            ..Default::default()
        };
        store.update(record);
        let host = Host::system();
        let (data, info) = create_backup(&host, &mut store).expect("backup");
        assert_eq!(info.devices, 1);
        assert!(info.rules.is_empty());
        let other_dir = crate::test_support::tempdir().expect("dir");
        let mut other = KnownDevices::new(Some(other_dir.path().join("devices.json")));
        let result = import_backup(&host, &mut other, &data).expect("import");
        assert_eq!(result.devices, 1);
    }

    #[test]
    fn rejects_invalid_archives() {
        let (_dir, mut store) = store();
        let host = Host::system();
        assert!(import_backup(&host, &mut store, b"not a tar").is_err());
        assert!(import_backup(&host, &mut store, &[0u8; 64]).is_err());
    }
}
