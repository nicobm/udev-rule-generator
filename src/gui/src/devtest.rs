//! Prueba de botones: lectura de eventos `evdev` en un hilo (Rust seguro).
//!
//! Port de `gui/device_test_dialog.py`.

use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use udev_rule_generator_core::tr;

fn button_name(code: u16) -> String {
    let name = match code {
        0x120 => "BTN_TRIGGER",
        0x121 => "BTN_THUMB",
        0x122 => "BTN_THUMB2",
        0x123 => "BTN_TOP",
        0x124 => "BTN_TOP2",
        0x125 => "BTN_PINKIE",
        0x126 => "BTN_BASE",
        0x127 => "BTN_BASE2",
        0x128 => "BTN_BASE3",
        0x129 => "BTN_BASE4",
        0x12a => "BTN_BASE5",
        0x12b => "BTN_BASE6",
        0x130 => "BTN_SOUTH",
        0x131 => "BTN_EAST",
        0x132 => "BTN_C",
        0x133 => "BTN_NORTH",
        0x134 => "BTN_WEST",
        0x135 => "BTN_Z",
        0x136 => "BTN_TL",
        0x137 => "BTN_TR",
        0x138 => "BTN_TL2",
        0x139 => "BTN_TR2",
        0x13a => "BTN_SELECT",
        0x13b => "BTN_START",
        0x13c => "BTN_MODE",
        0x13d => "BTN_THUMBL",
        0x13e => "BTN_THUMBR",
        0x150 => "BTN_GEAR_UP",
        0x151 => "BTN_GEAR_DOWN",
        0x220 => "BTN_DPAD_UP",
        0x221 => "BTN_DPAD_DOWN",
        0x222 => "BTN_DPAD_LEFT",
        0x223 => "BTN_DPAD_RIGHT",
        _ => return format!("BTN_0x{code:x}"),
    };
    name.to_string()
}

fn axis_name(code: u16) -> String {
    let name = match code {
        0 => "ABS_X",
        1 => "ABS_Y",
        2 => "ABS_Z",
        3 => "ABS_RX",
        4 => "ABS_RY",
        5 => "ABS_RZ",
        6 => "ABS_THROTTLE",
        7 => "ABS_RUDDER",
        8 => "ABS_WHEEL",
        9 => "ABS_GAS",
        10 => "ABS_BRAKE",
        16 => "ABS_HAT0X",
        17 => "ABS_HAT0Y",
        18 => "ABS_HAT1X",
        19 => "ABS_HAT1Y",
        32 => "ABS_MISC",
        40 => "ABS_PROFILE",
        _ => return format!("ABS_0x{code:x}"),
    };
    name.to_string()
}

struct EvdevEvent {
    event_type: u16,
    code: u16,
    value: i32,
}

fn read_event(bytes: &[u8; 24]) -> EvdevEvent {
    // struct input_event en Linux de 64 bits: timeval(16) + u16 + u16 + i32.
    EvdevEvent {
        event_type: u16::from_ne_bytes([bytes[16], bytes[17]]),
        code: u16::from_ne_bytes([bytes[18], bytes[19]]),
        value: i32::from_ne_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
    }
}

/// Prefijo de los mensajes de ejes (no son líneas del registro).
pub const AXES_PREFIX: &str = "\u{1}AXES\u{1}";

/// Abre el nodo `path` y envía líneas de texto por el canal devuelto.
///
/// El hilo termina al activarse `stop`, al cerrarse el receptor o al fallar
/// la lectura (la lectura bloquea hasta el próximo evento).
pub fn spawn_reader(path: String) -> (Receiver<String>, Arc<AtomicBool>) {
    let stop = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel::<String>();
    let stop_flag = Arc::clone(&stop);
    std::thread::spawn(move || {
        let Ok(mut file) = std::fs::File::open(&path) else {
            let _ = sender.send(tr!(
                "No se pudo abrir {path}: {error}",
                "path" => path.clone(),
                "error" => "permiso denegado o nodo inexistente"
            ));
            return;
        };
        let mut states: HashMap<u16, i32> = HashMap::new();
        let mut axes: HashMap<u16, i32> = HashMap::new();
        let mut last_axes = Instant::now();
        let mut buffer = [0u8; 24];
        while !stop_flag.load(Ordering::SeqCst) {
            let Ok(count) = file.read(&mut buffer) else {
                break;
            };
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            if count < 24 {
                continue;
            }
            let event = read_event(&buffer);
            if event.event_type == 1 {
                if event.value == 2 || states.get(&event.code) == Some(&event.value) {
                    continue;
                }
                states.insert(event.code, event.value);
                let state = if event.value == 1 {
                    tr!("presionado")
                } else {
                    tr!("liberado")
                };
                if sender
                    .send(format!("{}: {state}", button_name(event.code)))
                    .is_err()
                {
                    break;
                }
            } else if event.event_type == 3 {
                axes.insert(event.code, event.value);
                if last_axes.elapsed() >= Duration::from_millis(100) {
                    last_axes = Instant::now();
                    let mut items: Vec<(&u16, &i32)> = axes.iter().collect();
                    items.sort();
                    let values = items
                        .iter()
                        .map(|(code, value)| format!("{}: {value}", axis_name(**code)))
                        .collect::<Vec<_>>()
                        .join(" · ");
                    if sender.send(format!("{AXES_PREFIX}{values}")).is_err() {
                        break;
                    }
                }
            }
        }
    });
    (receiver, stop)
}
