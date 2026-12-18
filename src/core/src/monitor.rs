//! Monitor de eventos udev para detectar mandos al conectarlos.
//!
//! Port de `core/monitor.py`.

use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::host::Host;
use crate::StringMap;

/// Convierte la salida de `udevadm monitor --property` en eventos.
pub fn parse_monitor_stream(lines: impl IntoIterator<Item = String>) -> Vec<StringMap> {
    let mut events = Vec::new();
    let mut event = StringMap::new();
    for raw_line in lines {
        let line = raw_line.trim_end_matches('\n');
        if line.is_empty() {
            if !event.is_empty() {
                events.push(std::mem::take(&mut event));
            }
            continue;
        }
        if line.starts_with("UDEV  [") || line.starts_with("KERNEL[") || line.starts_with("UDEV [")
        {
            if !event.is_empty() {
                events.push(std::mem::take(&mut event));
            }
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            event.insert(key.to_string(), value.to_string());
        }
    }
    if !event.is_empty() {
        events.push(event);
    }
    events
}

type EventCallback = Box<dyn Fn(&StringMap) + Send + Sync + 'static>;
type FailureCallback = Box<dyn Fn() + Send + Sync + 'static>;

/// Proceso `udevadm monitor` con callbacks en un hilo aparte.
pub struct UdevMonitor {
    host: Host,
    on_event: Arc<EventCallback>,
    on_failure: Option<Arc<FailureCallback>>,
    process: Arc<Mutex<Option<Child>>>,
    thread: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
}

impl UdevMonitor {
    pub fn new<F, G>(host: Host, on_event: F, on_failure: Option<G>) -> Self
    where
        F: Fn(&StringMap) + Send + Sync + 'static,
        G: Fn() + Send + Sync + 'static,
    {
        Self {
            host,
            on_event: Arc::new(Box::new(on_event)),
            on_failure: on_failure.map(|callback| Arc::new(Box::new(callback) as FailureCallback)),
            process: Arc::new(Mutex::new(None)),
            thread: None,
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn running(&self) -> bool {
        self.thread
            .as_ref()
            .map(|thread| !thread.is_finished())
            .unwrap_or(false)
    }

    /// Arranca el monitor.  Devuelve `false` si no se puede.
    pub fn start(&mut self) -> bool {
        if self.running() {
            return true;
        }
        if self.host.which("udevadm").is_none() {
            return false;
        }

        let mut args = vec![
            "udevadm".to_string(),
            "monitor".to_string(),
            "--udev".to_string(),
            "--property".to_string(),
            "--subsystem-match=input".to_string(),
        ];
        if let Some(stdbuf) = self.host.which("stdbuf") {
            let mut prefixed = vec![stdbuf, "-oL".to_string(), "-eL".to_string()];
            prefixed.append(&mut args);
            args = prefixed;
        }

        let Ok(child) = self.host.popen(&args) else {
            return false;
        };
        let mut process = match self.process.lock() {
            Ok(process) => process,
            Err(_) => return false,
        };
        let stdout = {
            let mut child = child;
            let stdout = child.stdout.take();
            *process = Some(child);
            stdout
        };
        drop(process);

        let Some(stdout) = stdout else {
            return false;
        };
        self.stop.store(false, Ordering::SeqCst);
        let stop = Arc::clone(&self.stop);
        let on_event = Arc::clone(&self.on_event);
        let on_failure = self.on_failure.clone();
        self.thread = Some(std::thread::spawn(move || {
            use std::io::Read;
            use std::sync::mpsc::{channel, RecvTimeoutError};
            use std::time::Duration;

            // Hilo lector bloqueante; este hilo espera con tiempo límite para
            // poder atender `stop` aunque el proceso quede vivo.
            let (chunks, receiver) = channel::<Vec<u8>>();
            std::thread::spawn(move || {
                let mut reader = stdout;
                let mut chunk = [0u8; 4096];
                loop {
                    match reader.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => {
                            if chunks.send(chunk[..count].to_vec()).is_err() {
                                break;
                            }
                        }
                    }
                }
            });
            let mut pending = String::new();
            let mut event = StringMap::new();
            let deliver = |event: &mut StringMap| {
                if event.is_empty() {
                    return;
                }
                let action = event.get("ACTION").cloned().unwrap_or_default();
                let finished = std::mem::take(event);
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                if action == "add" || action == "remove" {
                    on_event(&finished);
                }
            };
            let handle_line = |line: &str, event: &mut StringMap| {
                if line.is_empty()
                    || line.starts_with("UDEV  [")
                    || line.starts_with("KERNEL[")
                    || line.starts_with("UDEV [")
                {
                    deliver(event);
                    return;
                }
                if let Some((key, value)) = line.split_once('=') {
                    event.insert(key.to_string(), value.to_string());
                }
            };

            loop {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let bytes = match receiver.recv_timeout(Duration::from_millis(200)) {
                    Ok(bytes) => bytes,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                pending.push_str(&String::from_utf8_lossy(&bytes));
                while let Some(index) = pending.find('\n') {
                    let line: String = pending.drain(..=index).collect();
                    let line = line.trim_end_matches('\n');
                    handle_line(line, &mut event);
                }
            }
            if !pending.is_empty() && !stop.load(Ordering::SeqCst) {
                let line = pending.clone();
                handle_line(line.trim_end_matches('\n'), &mut event);
            }
            deliver(&mut event);
            if !stop.load(Ordering::SeqCst) {
                if let Some(callback) = on_failure {
                    callback();
                }
            }
        }));
        true
    }

    /// Termina el proceso y el hilo del monitor.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let process = self
            .process
            .lock()
            .ok()
            .and_then(|mut process| process.take());
        if let Some(mut process) = process {
            let _ = process.kill();
            let _ = process.wait();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for UdevMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Ayuda para lanzar `udevadm monitor` sin el wrapper (API interna).
pub fn monitor_command(argv: &[String]) -> Option<Command> {
    let (program, rest) = argv.split_first()?;
    let mut command = Command::new(program);
    command.args(rest);
    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_events() {
        let lines = vec![
            "UDEV  [123.456] add      /devices/x (input)".to_string(),
            "ACTION=add".to_string(),
            "SUBSYSTEM=input".to_string(),
            "DEVPATH=/devices/x".to_string(),
            String::new(),
            "KERNEL[124.0] remove /devices/y (input)".to_string(),
            "ACTION=remove".to_string(),
            "DEVPATH=/devices/y".to_string(),
        ];
        let events = parse_monitor_stream(lines);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].get("ACTION").map(String::as_str), Some("add"));
        assert_eq!(events[1].get("ACTION").map(String::as_str), Some("remove"));
    }
}
