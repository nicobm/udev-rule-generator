//! Pure-Rust Wayland client: window, SHM buffer, pointer/keyboard input.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use calloop::{timer::{TimeoutAction, Timer}, EventLoop, LoopSignal};
use calloop_wayland_source::WaylandSource;
use wayland_client::{
    delegate_noop,
    globals::GlobalListContents,
    protocol::{
        wl_buffer, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
        wl_shm_pool, wl_surface,
    },
    Connection, Dispatch, QueueHandle, WEnum, Proxy,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use udev_rule_generator_core::{tr, APP_ID, APP_NAME};
use wkb::{ComposeState, NamedKey, WKB};

use crate::app::App;
use crate::gfx::Gfx;
use crate::system_theme;
use crate::ui::{self, UiKey, UiState};

const BTN_LEFT: u32 = 0x110;

pub struct Gui {
    app: App,
    ui: UiState,
    gfx: Gfx,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    surface: Option<wl_surface::WlSurface>,
    xdg_surface: Option<xdg_surface::XdgSurface>,
    toplevel: Option<xdg_toplevel::XdgToplevel>,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    cursor_surface: Option<wl_surface::WlSurface>,
    cursor_buffer: Option<wl_buffer::WlBuffer>,
    wkb: Option<WKB>,
    buffers: Vec<wl_buffer::WlBuffer>,
    configured: bool,
    width: u32,
    height: u32,
    dirty: bool,
    running: bool,
    signal: Option<LoopSignal>,
    key_repeat_rate: i32,
    key_repeat_delay: i32,
    held_key: Option<(u32, Instant, Instant)>,
    last_tick: Instant,
}

impl Gui {
    fn new(initial_theme: system_theme::InitialTheme) -> Self {
        let app = App::new(initial_theme);
        Self {
            app,
            ui: UiState::new(),
            gfx: Gfx::new(780, 760).expect("pixmap"),
            compositor: None,
            shm: None,
            wm_base: None,
            surface: None,
            xdg_surface: None,
            toplevel: None,
            seat: None,
            pointer: None,
            keyboard: None,
            cursor_surface: None,
            cursor_buffer: None,
            wkb: None,
            buffers: Vec::new(),
            configured: false,
            width: 780,
            height: 760,
            dirty: true,
            running: true,
            signal: None,
            key_repeat_rate: 25,
            key_repeat_delay: 500,
            held_key: None,
            last_tick: Instant::now(),
        }
    }

    fn init_window(&mut self, qh: &QueueHandle<Self>) -> Result<(), String> {
        let compositor = self.compositor.clone().ok_or("wl_compositor missing")?;
        let shm = self.shm.clone().ok_or("wl_shm missing")?;
        let wm_base = self.wm_base.clone().ok_or("xdg_wm_base missing")?;
        let surface = compositor.create_surface(qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, qh, ());
        let toplevel = xdg_surface.get_toplevel(qh, ());
        toplevel.set_title(APP_NAME.to_string());
        toplevel.set_app_id(APP_ID.to_string());
        toplevel.set_min_size(360, 320);
        surface.commit();
        self.surface = Some(surface);
        self.xdg_surface = Some(xdg_surface);
        self.toplevel = Some(toplevel);

        let cursor_surface = compositor.create_surface(qh, ());
        let cursor_pixels = cursor_arrow();
        let cursor_buffer = make_buffer(&shm, qh, 16, 16, &cursor_pixels)?;
        cursor_surface.attach(Some(&cursor_buffer), 0, 0);
        cursor_surface.commit();
        self.cursor_surface = Some(cursor_surface);
        self.cursor_buffer = Some(cursor_buffer);
        Ok(())
    }

    fn set_cursor(&self, serial: u32) {
        if let (Some(pointer), Some(cursor)) = (&self.pointer, &self.cursor_surface) {
            pointer.set_cursor(serial, Some(cursor), 0, 0);
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        let width = width.clamp(360, 4096);
        let height = height.clamp(320, 4096);
        if width != self.width || height != self.height {
            self.width = width;
            self.height = height;
            if self.gfx.resize(width, height) {
                self.dirty = true;
            }
        }
    }

    fn render_frame(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured || self.surface.is_none() || self.shm.is_none() {
            return;
        }
        self.dirty = false;
        let messages = ui::render(&self.app, &mut self.ui, &mut self.gfx);
        if self.ui.take_close_requested() {
            self.running = false;
            self.app.on_exit();
            if let Some(signal) = &self.signal {
                signal.stop();
            }
            return;
        }
        if !messages.is_empty() {
            for message in messages {
                self.app.update(message);
            }
            self.dirty = true;
        }
        let bytes = self.gfx.take_bgra();
        let width = self.gfx.width as i32;
        let height = self.gfx.height as i32;
        let Ok(shm) = self.shm.clone().ok_or(()) else { return };
        let Ok(buffer) = make_buffer(&shm, qh, width as u32, height as u32, &bytes) else {
            return;
        };
        self.buffers.push(buffer.clone());
        if let Some(surface) = &self.surface {
            surface.attach(Some(&buffer), 0, 0);
            surface.damage_buffer(0, 0, width, height);
            surface.commit();
        }
    }

    fn process_key(&mut self, evdev: u32) {
        let Some(wkb) = self.wkb.as_mut() else {
            return;
        };
        let named = wkb.named_key(evdev);
        let composed = wkb.compose(evdev);
        let ch = match composed {
            Some(ComposeState::Finished(c)) | Some(ComposeState::Idle(c)) => Some(c),
            Some(ComposeState::ComposeKey(_))
            | Some(ComposeState::Composing(_))
            | Some(ComposeState::Cancelled) => None,
            None => wkb.key_char(evdev),
        };
        if let Some(ch) = ch {
            if !ch.is_control() {
                self.ui.push_key(UiKey::Char(ch));
            }
        }
        if named != NamedKey::Unnamed {
            self.ui.push_key(UiKey::Named(named));
        }
        self.dirty = true;
    }

    fn tick(&mut self, qh: &QueueHandle<Self>) {
        let changed = self.app.poll_messages();
        if self.last_tick.elapsed() >= Duration::from_millis(100) {
            self.last_tick = Instant::now();
            self.app.on_tick();
            if !self.app.toasts.is_empty() || self.app.busy || self.app.device_test.is_some() {
                self.dirty = true;
            }
        }
        if let Some((evdev, pressed_at, next_repeat)) = self.held_key {
            let now = Instant::now();
            let delay = Duration::from_millis(self.key_repeat_delay.max(0) as u64);
            let rate_interval = if self.key_repeat_rate > 0 {
                Some(Duration::from_millis(1000 / self.key_repeat_rate as u64))
            } else {
                None
            };
            if now.duration_since(pressed_at) >= delay {
                if let Some(interval) = rate_interval {
                    if now >= next_repeat {
                        self.process_key(evdev);
                        let next = now + interval;
                        self.held_key = Some((evdev, pressed_at, next));
                    }
                }
            }
        }
        if changed && !self.dirty {
            self.dirty = true;
        }
        if self.dirty {
            self.render_frame(qh);
        }
        if !self.running {
            if let Some(signal) = &self.signal {
                signal.stop();
            }
        }
    }
}

fn make_buffer(
    shm: &wl_shm::WlShm,
    qh: &QueueHandle<Gui>,
    width: u32,
    height: u32,
    bgra: &[u8],
) -> Result<wl_buffer::WlBuffer, String> {
    let stride = width.checked_mul(4).ok_or("stride overflow")?;
    let len = stride.checked_mul(height).ok_or("buffer overflow")?;
    let fd = rustix::fs::memfd_create("udev-rule-generator-gui", rustix::fs::MemfdFlags::CLOEXEC)
        .map_err(|error| error.to_string())?;
    let mut file = File::from(fd);
    file.write_all(bgra).map_err(|error| error.to_string())?;
    let pool = shm.create_pool(file.as_fd(), len as i32, qh, ());
    let buffer = pool.create_buffer(
        0,
        width as i32,
        height as i32,
        stride as i32,
        wl_shm::Format::Argb8888,
        qh,
        (),
    );
    pool.destroy();
    Ok(buffer)
}

fn cursor_arrow() -> Vec<u8> {
    // 16x16 premultiplied BGRA arrow with a dark outline.
    let shape: [&str; 16] = [
        "X...............",
        "XX..............",
        "XwX.............",
        "XwwX............",
        "XwwwX...........",
        "XwwwwX..........",
        "XwwwwwX.........",
        "XwwwwwwX........",
        "XwwwwwwwX.......",
        "XwwwwwwwwX......",
        "XwwwwwXXXXX.....",
        "XwwXwwX.........",
        "XwX.XwwX........",
        "XX...XwwX.......",
        "X.....XwwX......",
        ".......XX.......",
    ];
    let mut out = Vec::with_capacity(16 * 16 * 4);
    for row in shape {
        for ch in row.chars() {
            match ch {
                'X' => out.extend_from_slice(&[0, 0, 0, 255]),
                'w' => out.extend_from_slice(&[255, 255, 255, 255]),
                _ => out.extend_from_slice(&[0, 0, 0, 0]),
            }
        }
    }
    out
}

impl Dispatch<wl_registry::WlRegistry, ()> for Gui {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" => {
                    state.compositor = Some(registry.bind::<wl_compositor::WlCompositor, _, _>(
                        name,
                        version.min(4),
                        qh,
                        (),
                    ));
                }
                "wl_shm" => {
                    state.shm = Some(registry.bind::<wl_shm::WlShm, _, _>(name, 1, qh, ()));
                }
                "wl_seat" => {
                    state.seat = Some(registry.bind::<wl_seat::WlSeat, _, _>(
                        name,
                        version.min(7),
                        qh,
                        (),
                    ));
                }
                "xdg_wm_base" => {
                    state.wm_base = Some(registry.bind::<xdg_wm_base::XdgWmBase, _, _>(
                        name,
                        version.min(2),
                        qh,
                        (),
                    ));
                }
                _ => {}
            }
        }
    }
}

delegate_noop!(Gui: ignore wl_compositor::WlCompositor);
delegate_noop!(Gui: ignore wl_shm::WlShm);
delegate_noop!(Gui: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Gui: ignore wl_surface::WlSurface);

impl Dispatch<wl_buffer::WlBuffer, ()> for Gui {
    fn event(
        state: &mut Self,
        buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            let id = buffer.id();
            let tracked = state.buffers.iter().any(|existing| existing.id() == id);
            if tracked {
                state.buffers.retain(|existing| existing.id() != id);
                buffer.destroy();
            }
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Gui {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Gui {
    fn event(
        state: &mut Self,
        xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial, .. } = event {
            xdg_surface.ack_configure(serial);
            state.configured = true;
            state.dirty = true;
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Gui {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                if width > 0 && height > 0 {
                    state.resize(width as u32, height as u32);
                }
            }
            xdg_toplevel::Event::Close => {
                state.running = false;
                state.app.on_exit();
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Gui {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event {
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Gui {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { serial, surface_x, surface_y, .. } => {
                state.ui.set_pointer(surface_x, surface_y);
                state.set_cursor(serial);
                state.dirty = true;
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                state.ui.set_pointer(surface_x, surface_y);
                state.dirty = true;
            }
            wl_pointer::Event::Leave { .. } => {
                state.ui.set_pointer(-1.0, -1.0);
                state.dirty = true;
            }
            wl_pointer::Event::Button { serial, button, state: button_state, .. } => {
                if button == BTN_LEFT {
                    if let WEnum::Value(wl_pointer::ButtonState::Pressed) = button_state {
                        let (x, y) = state.ui.pointer;
                        let width = state.width as f32;
                        let controls_left = width - 16.0 - 34.0 - 4.0 - 34.0;
                        if y >= 0.0 && y < 44.0 && x < controls_left {
                            if let (Some(toplevel), Some(seat)) = (&state.toplevel, &state.seat) {
                                toplevel._move(seat, serial);
                            }
                        }
                        state.ui.pointer_press(x as f64, y as f64);
                        state.dirty = true;
                    }
                }
            }
            wl_pointer::Event::Axis { axis, value, .. } => {
                if axis == WEnum::Value(wl_pointer::Axis::VerticalScroll) {
                    state.ui.add_scroll(value as f32);
                    state.dirty = true;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Gui {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                if matches!(format, WEnum::Value(wl_keyboard::KeymapFormat::XkbV1)) {
                    let mut file = File::from(fd);
                    let mut data = Vec::new();
                    if file.read_to_end(&mut data).is_ok() {
                        let len = (size as usize).min(data.len());
                        let mut text = String::from_utf8_lossy(&data[..len]).into_owned();
                        while text.ends_with('\0') {
                            text.pop();
                        }
                        if !text.trim().is_empty() {
                            match WKB::new_from_string(&text) {
                                Ok(wkb) => state.wkb = Some(wkb),
                                Err(error) => eprintln!("keymap: no se pudo compilar: {error}"),
                            }
                        }
                    }
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                if let Some(wkb) = state.wkb.as_mut() {
                    wkb.leave();
                }
                state.held_key = None;
            }
            wl_keyboard::Event::Key { key, state: key_state, .. } => {
                if let WEnum::Value(wl_keyboard::KeyState::Pressed) = key_state {
                    if key >= 8 {
                        let evdev = key - 8;
                        let now = Instant::now();
                        let next = now + Duration::from_millis(state.key_repeat_delay.max(0) as u64);
                        state.held_key = Some((evdev, now, next));
                        state.process_key(evdev);
                    }
                } else if let WEnum::Value(wl_keyboard::KeyState::Released) = key_state {
                    if let Some((held, _, _)) = state.held_key {
                        if held == key.saturating_sub(8) {
                            state.held_key = None;
                        }
                    }
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(wkb) = state.wkb.as_mut() {
                    wkb.update_modifiers(mods_depressed, mods_latched, mods_locked, group);
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state.key_repeat_rate = rate;
                state.key_repeat_delay = delay;
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Gui {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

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
    eprintln!(
        "{}",
        tr!(
            "Iniciando udev-rule-generator {version}…",
            "version" => udev_rule_generator_core::__VERSION
        )
    );
    let initial_theme = system_theme::initial_theme();
    let conn = Connection::connect_to_env().map_err(|error| error.to_string())?;
    let mut event_queue = conn.new_event_queue::<Gui>();
    let qh = event_queue.handle();
    let _registry = conn.display().get_registry(&qh, ());
    let mut gui = Gui::new(initial_theme);
    event_queue.roundtrip(&mut gui).map_err(|error| error.to_string())?;
    gui.init_window(&qh)?;
    event_queue.roundtrip(&mut gui).map_err(|error| error.to_string())?;

    let mut event_loop: EventLoop<Gui> = EventLoop::try_new().map_err(|error| error.to_string())?;
    let loop_handle = event_loop.handle();
    let signal = event_loop.get_signal();
    gui.signal = Some(signal);
    WaylandSource::new(conn, event_queue)
        .insert(loop_handle.clone())
        .map_err(|error| error.to_string())?;
    let timer_qh = qh.clone();
    loop_handle
        .insert_source(Timer::from_duration(Duration::from_millis(16)), move |_, _, gui: &mut Gui| {
            gui.tick(&timer_qh);
            TimeoutAction::ToDuration(Duration::from_millis(16))
        })
        .map_err(|error| error.to_string())?;
    event_loop
        .run(None, &mut gui, |_| {})
        .map_err(|error| error.to_string())?;
    gui.app.on_exit();
    eprintln!("{}", tr!("Cerrando…"));
    Ok(0)
}

impl Drop for Gui {
    fn drop(&mut self) {
        if let Some(instance) = &self.cursor_buffer {
            let _ = instance;
        }
    }
}
