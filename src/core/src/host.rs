//! Ejecución de comandos en el sistema.
//!
//! Port de `core/host.py`.  La aplicación es 100 % nativa: los comandos se
//! ejecutan directamente con `std::process`.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::i18n::python_repr;
use crate::tr;

/// Error al ejecutar un comando en el host.
#[derive(Debug, Clone)]
pub struct HostError {
    pub message: String,
    unavailable: bool,
}

impl HostError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            unavailable: false,
        }
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            unavailable: true,
        }
    }

    /// `true` cuando el comando necesario no está instalado.
    pub fn is_unavailable(&self) -> bool {
        self.unavailable
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for HostError {}

/// Resultado de un comando.
#[derive(Debug, Clone, Default)]
pub struct CommandResult {
    pub argv: Vec<String>,
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CommandResult {
    pub fn ok(&self) -> bool {
        self.returncode == 0
    }

    pub fn output(&self) -> &str {
        let out = self.stdout.trim();
        if !out.is_empty() {
            return out;
        }
        self.stderr.trim()
    }
}

/// Formato del `OSError` de Python para los mensajes de la app.
pub fn python_os_error(error: &io::Error, path: Option<&Path>) -> String {
    let kind = match error.raw_os_error() {
        Some(code) => code.to_string(),
        None => error.to_string(),
    };
    let text = error
        .raw_os_error()
        .map(strerror)
        .unwrap_or_else(|| error.to_string());
    match path {
        Some(path) => format!(
            "[Errno {kind}] {text}: {}",
            python_repr(&path.to_string_lossy())
        ),
        None => format!("[Errno {kind}] {text}"),
    }
}

fn strerror(code: i32) -> String {
    let text = io::Error::from_raw_os_error(code).to_string();
    match text.rfind(" (os error ") {
        Some(index) => text[..index].to_string(),
        None => text,
    }
}

/// UID efectivo del proceso actual (sin `unsafe`).
pub fn effective_uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    fs::metadata("/proc/self").map(|meta| meta.uid()).unwrap_or(u32::MAX)
}

/// Comprueba que un nombre de archivo temporal no contenga rutas.
pub fn safe_filename(name: &str) -> Result<&str, String> {
    let path = Path::new(name);
    if name.is_empty()
        || name == "."
        || name == ".."
        || path.file_name().map(|value| value != name).unwrap_or(true)
    {
        return Err(tr!(
            "Nombre de archivo no válido: {name!r}",
            "name" => name
        ));
    }
    Ok(name)
}

/// Pequeña capa sobre `std::process` sobre procesos del sistema.
pub trait HostApi: Send + Sync {
    fn run(
        &self,
        argv: &[String],
        input: Option<&[u8]>,
        timeout: f64,
        check: bool,
        env: Option<&HashMap<String, String>>,
    ) -> Result<CommandResult, HostError>;
    fn popen(&self, argv: &[String]) -> Result<Child, HostError>;
    fn read_text(&self, path: &Path, timeout: f64) -> Result<String, HostError>;
    fn list_dir(&self, path: &Path) -> Vec<String>;
    fn which(&self, program: &str) -> Option<String>;
    fn make_executable(&self, path: &Path) -> Result<(), HostError>;
    fn stage_files(
        &self,
        files: &crate::FileMap,
        helper_name: &str,
        helper: &[u8],
    ) -> Result<PathBuf, HostError>;
    fn cleanup_stage(&self, directory: &Path);
}

/// Implementación real que ejecuta procesos del sistema.
#[derive(Debug, Clone, Default)]
pub struct SystemHost;

impl SystemHost {
    pub fn new() -> Self {
        Self
    }

    fn wrap(&self, argv: &[String]) -> Result<Vec<String>, HostError> {
        if argv.is_empty() {
            return Err(HostError::new("comando vacío"));
        }
        Ok(argv.to_vec())
    }
}

impl HostApi for SystemHost {
    fn run(
        &self,
        argv: &[String],
        input: Option<&[u8]>,
        timeout: f64,
        check: bool,
        env: Option<&HashMap<String, String>>,
    ) -> Result<CommandResult, HostError> {
        let command = self.wrap(argv)?;
        let mut process = Command::new(&command[0]);
        process.args(&command[1..]);
        process.stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        process.stdout(Stdio::piped());
        process.stderr(Stdio::piped());
        if let Some(env) = env {
            process.envs(env);
        }
        let mut child = match process.spawn() {
            Ok(child) => child,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(HostError::unavailable(tr!(
                    "No se encontró el comando {command!r}.",
                    "command" => argv.first().map(String::as_str).unwrap_or("")
                )));
            }
            Err(error) => {
                return Err(HostError::new(tr!(
                    "No se pudo ejecutar {command!r}: {error}",
                    "command" => argv.first().map(String::as_str).unwrap_or(""),
                    "error" => error.to_string()
                )));
            }
        };

        if let Some(data) = input {
            if let Some(mut stdin) = child.stdin.take() {
                let data = data.to_vec();
                std::thread::spawn(move || {
                    let _ = stdin.write_all(&data);
                });
            }
        }

        // Leer stdout y stderr en paralelo: un pipe lleno bloquea al hijo y
        // el proceso nunca terminaría.
        let stdout_reader = child.stdout.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = pipe.read_to_end(&mut bytes);
                bytes
            })
        });
        let mut stdout_handle = stdout_reader;
        let mut stderr_handle = None;
        if let Some(mut pipe) = child.stderr.take() {
            stderr_handle = Some(std::thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = pipe.read_to_end(&mut bytes);
                bytes
            }));
        }

        let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(HostError::new(tr!(
                            "El comando {command!r} tardó más de {timeout:g} segundos.",
                            "command" => argv.join(" "),
                            "timeout" => timeout
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => {
                    return Err(HostError::new(tr!(
                        "No se pudo ejecutar {command!r}: {error}",
                        "command" => argv.first().map(String::as_str).unwrap_or(""),
                        "error" => error.to_string()
                    )));
                }
            }
        };

        let stdout = stdout_handle
            .take()
            .and_then(|handle| handle.join().ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default();
        let stderr = stderr_handle
            .and_then(|handle| handle.join().ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default();

        let result = CommandResult {
            argv: argv.to_vec(),
            returncode: status.code().unwrap_or(-1),
            stdout,
            stderr,
        };
        if check && !result.ok() {
            return Err(HostError::new(self.format_error(&result)));
        }
        Ok(result)
    }

    fn popen(&self, argv: &[String]) -> Result<Child, HostError> {
        let command = self.wrap(argv)?;
        let mut process = Command::new(&command[0]);
        process.args(&command[1..]);
        process.stdin(Stdio::null());
        process.stdout(Stdio::piped());
        process.stderr(Stdio::piped());
        match process.spawn() {
            Ok(child) => Ok(child),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(HostError::unavailable(tr!(
                    "No se encontró el comando {command!r}.",
                    "command" => argv.first().map(String::as_str).unwrap_or("")
                )))
            }
            Err(error) => Err(HostError::new(tr!(
                "No se pudo ejecutar {command!r}: {error}",
                "command" => argv.first().map(String::as_str).unwrap_or(""),
                "error" => error.to_string()
            ))),
        }
    }

    fn read_text(&self, path: &Path, _timeout: f64) -> Result<String, HostError> {
        fs::read_to_string(path).map_err(|error| {
            HostError::new(tr!(
                "No se pudo leer {path!s}: {error}",
                "path" => path.to_string_lossy().into_owned(),
                "error" => python_os_error(&error, Some(path))
            ))
        })
    }

    fn list_dir(&self, path: &Path) -> Vec<String> {
        if !path.is_dir() {
            return Vec::new();
        }
        let mut entries: Vec<String> = match fs::read_dir(path) {
            Ok(read_dir) => read_dir
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect(),
            Err(_) => return Vec::new(),
        };
        entries.sort();
        entries
    }

    fn which(&self, program: &str) -> Option<String> {
        which_in_path(program)
    }

    fn make_executable(&self, path: &Path) -> Result<(), HostError> {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
            .map_err(|error| HostError::new(python_os_error(&error, Some(path))))
    }

    fn stage_files(
        &self,
        files: &crate::FileMap,
        helper_name: &str,
        helper: &[u8],
    ) -> Result<PathBuf, HostError> {
        if files.is_empty() && helper.is_empty() {
            return Err(HostError::new(tr!("No hay archivos para preparar.")));
        }
        for name in files.keys() {
            if let Err(message) = safe_filename(name) {
                return Err(HostError::new(message));
            }
        }
        if let Err(message) = safe_filename(helper_name) {
            return Err(HostError::new(message));
        }
        let directory = unique_temp_dir("udev-rule-generator.")?;
        for (name, content) in files {
            let path = directory.join(name);
            fs::write(&path, content)
                .map_err(|error| HostError::new(python_os_error(&error, Some(&path))))?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644))
                .map_err(|error| HostError::new(python_os_error(&error, Some(&path))))?;
        }
        let helper_path = directory.join(helper_name);
        fs::write(&helper_path, helper)
            .map_err(|error| HostError::new(python_os_error(&error, Some(&helper_path))))?;
        fs::set_permissions(&helper_path, fs::Permissions::from_mode(0o755))
            .map_err(|error| HostError::new(python_os_error(&error, Some(&helper_path))))?;
        Ok(directory)
    }

    fn cleanup_stage(&self, directory: &Path) {
        let _ = fs::remove_dir_all(directory);
    }
}

impl SystemHost {
    fn format_error(&self, result: &CommandResult) -> String {
        let detail = if !result.stderr.trim().is_empty() {
            result.stderr.trim()
        } else {
            result.stdout.trim()
        };
        let mut message = tr!(
            "El comando {command!r} falló (código {code}).",
            "command" => result.argv.first().map(String::as_str).unwrap_or(""),
            "code" => result.returncode
        );
        if !detail.is_empty() {
            message.push('\n');
            message.push_str(detail);
        }
        message
    }

}

fn which_in_path(program: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(program);
        if candidate.is_file() {
            let executable = fs::metadata(&candidate)
                .map(|meta| meta.permissions().mode() & 0o111 != 0)
                .unwrap_or(false);
            if executable {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn unique_temp_dir(prefix: &str) -> Result<PathBuf, HostError> {
    let base = std::env::temp_dir();
    for attempt in 0..1000 {
        let name = format!("{prefix}{}{attempt}", std::process::id());
        let path = base.join(name);
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(HostError::new(python_os_error(&error, Some(&path)))),
        }
    }
    Err(HostError::new("no se pudo crear un directorio temporal"))
}

/// Fachada que la app usa en todas partes (real o falsa en los tests).
#[derive(Clone)]
pub struct Host {
    backend: Arc<dyn HostApi>,
}

impl fmt::Debug for Host {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Host")
            .finish()
    }
}

impl Default for Host {
    fn default() -> Self {
        Self::system()
    }
}

impl Host {
    pub fn system() -> Self {
        Self::with_backend(Arc::new(SystemHost::new()))
    }

    pub fn with_backend(backend: Arc<dyn HostApi>) -> Self {
        Self { backend }
    }

    pub fn run(
        &self,
        argv: &[String],
        input: Option<&[u8]>,
        timeout: f64,
        check: bool,
    ) -> Result<CommandResult, HostError> {
        self.backend.run(argv, input, timeout, check, None)
    }

    pub fn run_env(
        &self,
        argv: &[String],
        input: Option<&[u8]>,
        timeout: f64,
        check: bool,
        env: &HashMap<String, String>,
    ) -> Result<CommandResult, HostError> {
        self.backend.run(argv, input, timeout, check, Some(env))
    }

    pub fn run_simple(&self, argv: &[&str]) -> Result<CommandResult, HostError> {
        let owned: Vec<String> = argv.iter().map(|item| item.to_string()).collect();
        self.run(&owned, None, 60.0, false)
    }

    pub fn popen(&self, argv: &[String]) -> Result<Child, HostError> {
        self.backend.popen(argv)
    }

    pub fn read_text(&self, path: &Path) -> Result<String, HostError> {
        self.backend.read_text(path, 30.0)
    }

    pub fn read_text_timeout(&self, path: &Path, timeout: f64) -> Result<String, HostError> {
        self.backend.read_text(path, timeout)
    }

    pub fn list_dir(&self, path: &Path) -> Vec<String> {
        self.backend.list_dir(path)
    }

    pub fn which(&self, program: &str) -> Option<String> {
        self.backend.which(program)
    }

    pub fn make_executable(&self, path: &Path) -> Result<(), HostError> {
        self.backend.make_executable(path)
    }

    pub fn stage_files(
        &self,
        files: &crate::FileMap,
        helper_name: &str,
        helper: &[u8],
    ) -> Result<PathBuf, HostError> {
        self.backend.stage_files(files, helper_name, helper)
    }

    pub fn cleanup_stage(&self, directory: &Path) {
        self.backend.cleanup_stage(directory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_filenames() {
        assert!(safe_filename("10-uno.rules").is_ok());
        for name in ["", ".", "..", "../x", "a/b"] {
            assert!(safe_filename(name).is_err(), "{name}");
        }
    }

    #[test]
    fn python_os_error_shape() {
        let error = io::Error::from_raw_os_error(2);
        let text = python_os_error(&error, Some(Path::new("/no/existe")));
        assert_eq!(text, "[Errno 2] No such file or directory: '/no/existe'");
    }
}
