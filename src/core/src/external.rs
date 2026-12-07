//! Archivos externos elegidos por el usuario y sus reglas instaladas.
//!
//! Port de `core/external.py`.  La aplicación no descarga nada: cuando el
//! usuario elige un ZIP o TAR.GZ, una copia queda retenida en la
//! configuración para reinstalar o desinstalar sus reglas más adelante.

use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::presets::Preset;
use crate::userconfig::default_config_dir;

pub const STATE_FILE: &str = "external_rules.json";
pub const CACHE_DIR: &str = "rulesets";
pub const STATE_VERSION: i64 = 1;

/// Registro persistente de los archivos externos y sus reglas.
#[derive(Debug, Clone)]
pub struct ExternalRules {
    pub config_dir: PathBuf,
    pub state_file: PathBuf,
    pub cache_dir: PathBuf,
    packages: IndexMap<String, Map<String, Value>>,
}

impl ExternalRules {
    pub fn new(config_dir: Option<PathBuf>) -> ExternalRules {
        let config_dir = config_dir.unwrap_or_else(default_config_dir);
        let state_file = config_dir.join(STATE_FILE);
        let cache_dir = config_dir.join(CACHE_DIR);
        let mut rules = ExternalRules {
            config_dir,
            state_file,
            cache_dir,
            packages: IndexMap::new(),
        };
        rules.packages = rules.load();
        rules
    }

    fn load(&self) -> IndexMap<String, Map<String, Value>> {
        let Ok(text) = std::fs::read_to_string(&self.state_file) else {
            return IndexMap::new();
        };
        let Ok(raw) = serde_json::from_str::<Value>(&text) else {
            return IndexMap::new();
        };
        let Some(packages) = raw.get("packages").and_then(Value::as_object) else {
            return IndexMap::new();
        };
        packages
            .iter()
            .filter_map(|(key, value)| value.as_object().map(|value| (key.clone(), value.clone())))
            .collect()
    }

    fn save(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.config_dir).map_err(|error| error.to_string())?;
        let mut packages = Map::new();
        for (key, value) in &self.packages {
            packages.insert(key.clone(), Value::Object(value.clone()));
        }
        let mut payload = Map::new();
        payload.insert("version".into(), Value::from(STATE_VERSION));
        payload.insert("packages".into(), Value::Object(packages));
        let text = format!(
            "{}\n",
            serde_json::to_string_pretty(&Value::Object(payload))
                .map_err(|error| error.to_string())?
        );
        let temporary = self.state_file.with_extension("json.tmp");
        std::fs::write(&temporary, text).map_err(|error| error.to_string())?;
        std::fs::rename(&temporary, &self.state_file).map_err(|error| error.to_string())
    }

    /// Devuelve el archivo retenido para el paquete, si existe.
    pub fn archive_bytes(&self, preset: &Preset) -> Option<Vec<u8>> {
        let entry = self.packages.get(&preset.id)?;
        let relative = entry.get("archive")?.as_str()?;
        let root = absolute(&self.config_dir);
        let path = absolute(&self.config_dir.join(relative));
        if !path.starts_with(&root) || path == root {
            return None;
        }
        std::fs::read(path).ok()
    }

    /// Nombres instalados del último archivo usado, si se conocen.
    pub fn filenames(&self, preset: &Preset) -> Option<Vec<String>> {
        let entry = self.packages.get(&preset.id)?;
        let names = entry.get("rules")?.as_array()?;
        Some(
            names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_string))
                .collect(),
        )
    }

    /// Retiene el archivo elegido y registra los nombres instalados.
    pub fn store(
        &mut self,
        preset: &Preset,
        data: &[u8],
        filenames: &[String],
        suffix: &str,
    ) -> Result<(), String> {
        std::fs::create_dir_all(&self.cache_dir).map_err(|error| error.to_string())?;
        let target = self.cache_dir.join(format!("{}{suffix}", preset.id));
        let temporary = target.with_file_name(format!(
            "{}.tmp",
            target
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
        std::fs::write(&temporary, data).map_err(|error| error.to_string())?;
        std::fs::rename(&temporary, &target).map_err(|error| error.to_string())?;
        let relative = target
            .strip_prefix(&self.config_dir)
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|_| target.to_string_lossy().into_owned());
        let mut entry = Map::new();
        entry.insert("archive".into(), Value::String(relative));
        entry.insert(
            "rules".into(),
            Value::Array(filenames.iter().cloned().map(Value::String).collect()),
        );
        self.packages.insert(preset.id.clone(), entry);
        self.save()
    }
}

fn absolute(path: &Path) -> PathBuf {
    if let Ok(path) = std::fs::canonicalize(path) {
        return path;
    }
    if path.is_absolute() {
        return normalize(path);
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    normalize(&cwd.join(path))
}

fn normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                result.pop();
            }
            std::path::Component::CurDir => {}
            other => result.push(other.as_os_str()),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::steam_preset;

    #[test]
    fn stores_and_reads_archive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut rules = ExternalRules::new(Some(dir.path().to_path_buf()));
        let preset = steam_preset().remove(0);
        rules
            .store(
                &preset,
                b"PK\x03\x04data",
                &["71-a.rules".to_string()],
                ".zip",
            )
            .expect("store");
        assert_eq!(
            rules.archive_bytes(&preset).as_deref(),
            Some(b"PK\x03\x04data".as_slice())
        );
        assert_eq!(
            rules.filenames(&preset),
            Some(vec!["71-a.rules".to_string()])
        );
        let reloaded = ExternalRules::new(Some(dir.path().to_path_buf()));
        assert!(reloaded.archive_bytes(&preset).is_some());
    }
}
