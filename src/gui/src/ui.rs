//! Immediate-mode UI drawn with tiny-skia; all flexible.

use std::collections::HashSet;

use udev_rule_generator_core::devices::Joystick;
use udev_rule_generator_core::installed::InstalledRule;
use udev_rule_generator_core::known::KnownDevice;
use udev_rule_generator_core::power::{find_usb_power, usb_sysname_from_devpaths};
use udev_rule_generator_core::presets::presets;
use udev_rule_generator_core::tr;
use udev_rule_generator_core::userconfig::device_identity;
use udev_rule_generator_core::{
    APP_NAME, APP_SUMMARY, GAME_DEVICES_URL, ISSUE_URL, JOYSTICK_BLACKLIST_URL, STEAM_DEVICES_URL,
};
use wkb::NamedKey;

use crate::app::{App, ContextPage, Dialog, Message};
use crate::gfx::{Col, FONT_BODY, FONT_CAPTION, FONT_HEADING, FONT_TITLE, Gfx, Rect, Theme};
use crate::logic::{
    has_hardware_id, icon_name, ignored_entries, js_nodes_label, normalize_color, preset_by_id,
    COLORS, ICONS, PRESET_BLACKLIST, PRESET_GDU, PRESET_STEAM,
};

pub enum UiKey {
    Char(char),
    Named(NamedKey),
}

pub struct UiState {
    pub pointer: (f32, f32),
    pub click: Option<(f32, f32)>,
    pub scroll: f32,
    pub main_scroll: f32,
    pub panel_scroll: f32,
    pub keys: Vec<UiKey>,
    pub alias_cursor: usize,
    pub alias_id: Option<String>,
    pub last_page: Option<ContextPage>,
    pub close_requested: bool,
    pub size: (f32, f32),
}

impl UiState {
    pub fn new() -> Self {
        Self {
            pointer: (-1.0, -1.0),
            click: None,
            scroll: 0.0,
            main_scroll: 0.0,
            panel_scroll: 0.0,
            keys: Vec::new(),
            alias_cursor: 0,
            alias_id: None,
            last_page: None,
            close_requested: false,
            size: (780.0, 760.0),
        }
    }

    pub fn set_pointer(&mut self, x: f64, y: f64) {
        self.pointer = (x as f32, y as f32);
    }
    pub fn pointer_press(&mut self, x: f64, y: f64) {
        self.pointer = (x as f32, y as f32);
        self.click = Some((x as f32, y as f32));
    }
    pub fn add_scroll(&mut self, delta: f32) {
        self.scroll += delta;
    }
    pub fn push_key(&mut self, key: UiKey) {
        self.keys.push(key);
    }
    pub fn take_close_requested(&mut self) -> bool {
        let value = self.close_requested;
        self.close_requested = false;
        value
    }
}

const HEADER_H: f32 = 44.0;
const FOOTER_H: f32 = 54.0;
const PAD: f32 = 16.0;
const CARD_RADIUS: f32 = 10.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonStyle {
    Primary,
    Secondary,
    Destructive,
}

struct Ui<'a> {
    gfx: &'a mut Gfx,
    theme: Theme,
    state: &'a mut UiState,
    messages: Vec<Message>,
    view: Rect,
    allow_input: bool,
}

fn color_of(id: &str) -> Col {
    let (r, g, b) = match id {
        "red" => (0xef, 0x29, 0x29),
        "green" => (0x8a, 0xe2, 0x34),
        "yellow" => (0xfc, 0xe9, 0x4f),
        "blue" => (0x72, 0x9f, 0xcf),
        "magenta" => (0xad, 0x7f, 0xa8),
        "cyan" => (0x34, 0xe2, 0xe2),
        "orange" => (0xff, 0xa3, 0x48),
        "pink" => (0xf7, 0x8f, 0xb3),
        "gray" => (0x9a, 0x99, 0x96),
        _ => (0xee, 0xee, 0xec),
    };
    Col::rgb(r, g, b)
}

impl<'a> Ui<'a> {
    fn click(&mut self, rect: Rect) -> bool {
        if !self.allow_input {
            return false;
        }
        if let Some((x, y)) = self.state.click
            && self.view.contains(x, y)
            && rect.contains(x, y)
        {
            self.state.click = None;
            return true;
        }
        false
    }
    fn hovered(&self, rect: Rect) -> bool {
        self.allow_input && self.view.contains(self.state.pointer.0, self.state.pointer.1)
            && rect.contains(self.state.pointer.0, self.state.pointer.1)
    }
    fn text(&mut self, x: f32, baseline: f32, text: &str, size: f32, color: Col, bold: bool) {
        self.gfx.draw_text(x, baseline, text, size, color, bold);
    }
    fn mono(&mut self, x: f32, baseline: f32, text: &str, size: f32, color: Col) {
        self.gfx.draw_mono(x, baseline, text, size, color);
    }
    #[allow(clippy::too_many_arguments)]
    fn wrap_text(&mut self, x: f32, y: f32, width: f32, text: &str, size: f32, color: Col, bold: bool, line_h: f32) -> f32 {
        let lines = self.gfx.wrap(text, size, bold, width);
        let mut baseline = y + size;
        for line in &lines {
            self.gfx.draw_text(x, baseline, line, size, color, bold);
            baseline += line_h;
        }
        baseline - y
    }
    fn button(&mut self, rect: Rect, label: &str, style: ButtonStyle, enabled: bool) -> bool {
        let hover = enabled && self.hovered(rect);
        let (bg, border, fg) = match style {
            ButtonStyle::Primary => (
                if enabled { self.theme.accent } else { self.theme.accent.with_alpha(80) },
                None,
                if enabled { self.theme.accent_text } else { self.theme.muted },
            ),
            ButtonStyle::Destructive => (
                if enabled { self.theme.danger } else { self.theme.danger.with_alpha(80) },
                None,
                if enabled { Col::WHITE } else { self.theme.muted },
            ),
            ButtonStyle::Secondary => (
                if hover { blended(self.theme.card, self.theme.hover) } else { self.theme.card },
                Some(self.theme.border),
                if enabled { self.theme.text } else { self.theme.muted },
            ),
        };
        if bg.3 > 0 {
            self.gfx.fill_round_rect(rect, bg, 8.0);
        }
        if let Some(border) = border {
            self.gfx.stroke_round_rect(rect, border, 8.0, 1.0);
        }
        let tw = self.gfx.text_width(label, 13.0, true);
        let tx = rect.x + (rect.w - tw) * 0.5;
        let baseline = rect.y + rect.h * 0.5 + 4.5;
        self.gfx.truncate(label, 13.0, true, (rect.w - 12.0).max(0.0));
        self.text(tx, baseline, label, 13.0, fg, true);
        let clicked = self.click(rect);
        clicked && enabled
    }
    fn icon_button(&mut self, rect: Rect, icon: &str, enabled: bool) -> bool {
        if self.hovered(rect) && enabled {
            self.gfx.fill_round_rect(rect, self.theme.hover, 8.0);
        }
        let color = if enabled { self.theme.text } else { self.theme.muted };
        let size = 16u32;
        self.gfx.draw_icon(
            icon,
            rect.x + (rect.w - size as f32) * 0.5,
            rect.y + (rect.h - size as f32) * 0.5,
            size,
            color,
        );
        self.click(rect) && enabled
    }
    fn toggler(&mut self, rect: Rect, active: bool, enabled: bool) -> bool {
        let track = Rect::new(rect.x + (rect.w - 42.0) * 0.5, rect.y + (rect.h - 24.0) * 0.5, 42.0, 24.0);
        let bg = if active {
            if enabled { self.theme.accent } else { self.theme.accent.with_alpha(90) }
        } else if enabled {
            self.theme.toggle_off
        } else {
            self.theme.toggle_off.with_alpha(120)
        };
        self.gfx.fill_round_rect(track, bg, 12.0);
        let knob_x = if active { track.right() - 12.0 } else { track.x + 12.0 };
        self.gfx.fill_circle(knob_x, track.y + 12.0, 8.5, Col::WHITE);
        self.click(rect) && enabled
    }
    fn badge(&mut self, x: f32, cy: f32, label: &str) -> f32 {
        let label = self.gfx.truncate(label, FONT_CAPTION, false, 190.0);
        let tw = self.gfx.text_width(&label, FONT_CAPTION, false);
        let w = tw + 16.0;
        let rect = Rect::new(x, cy - 10.0, w, 20.0);
        self.gfx.fill_round_rect(rect, self.theme.badge_bg, 10.0);
        self.text(x + 8.0, cy + 4.0, &label, FONT_CAPTION, self.theme.success, false);
        w
    }
}

fn blended(base: Col, overlay: Col) -> Col {
    let a = overlay.3 as f32 / 255.0;
    Col(
        (overlay.0 as f32 * a + base.0 as f32 * (1.0 - a)) as u8,
        (overlay.1 as f32 * a + base.1 as f32 * (1.0 - a)) as u8,
        (overlay.2 as f32 * a + base.2 as f32 * (1.0 - a)) as u8,
        255,
    )
}

fn process_keys(app: &App, state: &mut UiState, messages: &mut Vec<Message>) {
    if let Some(Dialog::Alias { id, input, .. }) = &app.dialog {
        if state.alias_id.as_deref() != Some(id.as_str()) {
            state.alias_id = Some(id.clone());
            state.alias_cursor = input.chars().count();
        }
    } else {
        state.alias_id = None;
    }
    let keys = std::mem::take(&mut state.keys);
    if keys.is_empty() {
        return;
    }
    if let Some(dialog) = &app.dialog {
        match dialog {
            Dialog::Alias { input, .. } => {
                let mut chars: Vec<char> = input.chars().collect();
                let mut cursor = state.alias_cursor.min(chars.len());
                let mut changed = false;
                let mut confirm = false;
                let mut cancel = false;
                for key in keys {
                    match key {
                        UiKey::Char(ch) => {
                            if !ch.is_control() && chars.len() < 200 {
                                chars.insert(cursor, ch);
                                cursor += 1;
                                changed = true;
                            }
                        }
                        UiKey::Named(NamedKey::Backspace) => {
                            if cursor > 0 {
                                cursor -= 1;
                                chars.remove(cursor);
                                changed = true;
                            }
                        }
                        UiKey::Named(NamedKey::Delete) => {
                            if cursor < chars.len() {
                                chars.remove(cursor);
                                changed = true;
                            }
                        }
                        UiKey::Named(NamedKey::ArrowLeft) => {
                            cursor = cursor.saturating_sub(1);
                        }
                        UiKey::Named(NamedKey::ArrowRight) => {
                            cursor = (cursor + 1).min(chars.len());
                        }
                        UiKey::Named(NamedKey::Home) => cursor = 0,
                        UiKey::Named(NamedKey::End) => cursor = chars.len(),
                        UiKey::Named(NamedKey::Enter) => confirm = true,
                        UiKey::Named(NamedKey::Escape) => cancel = true,
                        _ => {}
                    }
                }
                state.alias_cursor = cursor;
                if changed {
                    let text: String = chars.into_iter().collect();
                    messages.push(Message::AliasInput(text));
                }
                if cancel {
                    messages.push(Message::DialogCancel);
                } else if confirm {
                    messages.push(Message::DialogConfirm);
                }
            }
            _ => {
                for key in keys {
                    match key {
                        UiKey::Named(NamedKey::Escape) => messages.push(Message::DialogCancel),
                        UiKey::Named(NamedKey::Enter) => messages.push(Message::DialogConfirm),
                        _ => {}
                    }
                }
            }
        }
    } else {
        for key in keys {
            if matches!(key, UiKey::Named(NamedKey::Escape)) {
                if app.page.is_some() {
                    messages.push(Message::CloseContext);
                } else {
                    state.close_requested = true;
                }
            }
        }
    }
}

pub fn render(app: &App, state: &mut UiState, gfx: &mut Gfx) -> Vec<Message> {
    let width = gfx.width as f32;
    let height = gfx.height as f32;
    state.size = (width, height);
    let mut messages = Vec::new();
    process_keys(app, state, &mut messages);

    let theme = Theme::new(app.dark_theme);
    let panel_open = app.page.is_some();
    let panel_w = if panel_open {
        (width * 0.46).clamp(300.0, 380.0)
    } else {
        0.0
    };
    let main_w = width - panel_w;
    let footer_open = app.state.has_pending() || app.busy;
    let footer_h = if footer_open { FOOTER_H } else { 0.0 };

    if app.page != state.last_page {
        state.panel_scroll = 0.0;
        state.last_page = app.page.clone();
    }
    let scroll_delta = std::mem::take(&mut state.scroll);
    if scroll_delta != 0.0 {
        if panel_open && state.pointer.0 >= main_w {
            state.panel_scroll += scroll_delta * 32.0;
        } else {
            state.main_scroll += scroll_delta * 32.0;
        }
    }

    gfx.clear(theme.bg);

    let mut ui = Ui {
        gfx,
        theme,
        state,
        messages,
        view: Rect::new(0.0, 0.0, width, height),
        allow_input: app.dialog.is_none(),
    };

    // Main content.
    let main_rect = Rect::new(0.0, HEADER_H, main_w, (height - HEADER_H - footer_h).max(0.0));
    ui.view = main_rect;
    let content_w = (main_w - PAD * 2.0).max(100.0);
    let mut y = HEADER_H + PAD - ui.state.main_scroll;
    let content_left = PAD;
    let mut entries = 0usize;

    // Device section heading + master toggler.
    let master_rect = Rect::new(main_w - PAD - 52.0, y - 2.0, 52.0, 30.0);
    ui.text(content_left, y + 15.0, &tr!("Gestionar dispositivos"), FONT_HEADING, ui.theme.text, true);
    let master_clicked = ui.toggler(master_rect, app.state.all_on(), !app.busy);
    if master_clicked {
        ui.messages.push(Message::MasterToggled(!app.state.all_on()));
    }
    let desc_h = ui.wrap_text(
        content_left,
        y + 23.0,
        (content_w - 60.0).max(120.0),
        &tr!("Activá o desactivá las reglas guardadas.  Los mandos conectados llevan una etiqueta verde."),
        FONT_CAPTION,
        ui.theme.muted,
        false,
        15.0,
    );
    y += desc_h + 16.0;

    let ignorable_ids: HashSet<String> = app
        .state
        .connected
        .iter()
        .filter(|device| device.is_ignorable())
        .map(device_identity)
        .collect();
    let mut shown = HashSet::new();
    let records: Vec<_> = app.state.store.devices();
    for record in records.iter() {
        if record.action != "allow" || record.hidden {
            continue;
        }
        if record.ignorable || ignorable_ids.contains(&record.id) {
            continue;
        }
        if !has_hardware_id(&record.vendor_id, &record.product_id) {
            continue;
        }
        let connected = app
            .state
            .connected
            .iter()
            .find(|device| device_identity(device) == record.id);
        shown.insert(record.id.clone());
        entries += 1;
        y = draw_known_row(&mut ui, app, content_left, y, content_w, record, connected);
    }
    for device in &app.state.connected {
        let identity = device_identity(device);
        if shown.contains(&identity) || device.is_ignorable() {
            continue;
        }
        if !has_hardware_id(&device.vendor_id, &device.product_id) {
            continue;
        }
        entries += 1;
        y = draw_unknown_row(&mut ui, app, content_left, y, content_w, device);
    }
    if entries == 0 {
        y += 8.0;
        let card = Rect::new(content_left, y, content_w, 64.0);
        ui.gfx.fill_round_rect(card, ui.theme.card, CARD_RADIUS);
        ui.gfx.stroke_round_rect(card, ui.theme.border, CARD_RADIUS, 1.0);
        ui.text(card.x + 14.0, card.y + 26.0, &tr!("No hay dispositivos guardados"), FONT_BODY, ui.theme.text, true);
        ui.text(
            card.x + 14.0,
            card.y + 46.0,
            &tr!("Conectá un mando para crear su primera regla."),
            FONT_CAPTION,
            ui.theme.muted,
            false,
        );
        y += 64.0 + 12.0;
    }

    // Ignored section.
    let ignored = ignored_entries(
        &app.state.store.devices(),
        &app.state.connected,
        &app.state.pending.ignored,
    );
    if !ignored.is_empty() {
        y += 8.0;
        let desc = tr!("Dispositivos que el kernel expone como joystick pero udev no reconoce como tales. Prendé su interruptor para deshabilitarlos y liberar el nodo js.");
        ui.text(content_left, y + 15.0, &tr!("Ignorados"), FONT_HEADING, ui.theme.text, true);
        let h = ui.wrap_text(content_left, y + 23.0, content_w, &desc, FONT_CAPTION, ui.theme.muted, false, 15.0);
        y += 23.0 + h + 8.0;
        for (device, record, is_ignored) in ignored {
            y = draw_ignored_row(&mut ui, app, content_left, y, content_w, &device, record.as_ref(), is_ignored);
        }
    }

    // External presets section.
    y += 8.0;
    let ext_desc = tr!("Reglas de terceros para mejorar mandos en Steam/SteamVR u ocultar falsos joysticks. Usá el interruptor para las incluidas o la carpeta para tu propio ZIP/TAR.GZ.");
    ui.text(content_left, y + 15.0, &tr!("Reglas externas"), FONT_HEADING, ui.theme.text, true);
    let h = ui.wrap_text(content_left, y + 23.0, content_w, &ext_desc, FONT_CAPTION, ui.theme.muted, false, 15.0);
    y += 23.0 + h + 8.0;
    let preset_rows = [
        (PRESET_STEAM, tr!("Añade las reglas udev de Valve para usar Steam Input y SteamVR. · {url} (MIT)", "url" => STEAM_DEVICES_URL)),
        (PRESET_GDU, tr!("Añade las reglas udev del repositorio de Fabian Bornschein fabiscafe/game-devices-udev (MIT) · {url}", "url" => GAME_DEVICES_URL)),
        (PRESET_BLACKLIST, tr!("Evita que teclados, ratones, tabletas y controladores de LED que el kernel expone como joysticks aparezcan como mandos. Dominio público · {url}", "url" => JOYSTICK_BLACKLIST_URL)),
    ];
    let _ = presets();
    for (id, description) in preset_rows {
        let preset = preset_by_id(id);
        let title = if preset.title.is_empty() { id.to_string() } else { preset.title.clone() };
        let available = id != PRESET_STEAM || app.state.uinput;
        let subtitle = if id == PRESET_STEAM && !app.state.uinput {
            tr!("uinput no está activo. Para habilitar estas reglas udev, activá el módulo uinput en tu sistema operativo.")
        } else {
            description
        };
        let (count, total) = app.state.preset_counts.get(id).copied().unwrap_or((0, 0));
        let counts = if total == 1 {
            tr!("{count} de {total} archivo instalado", "count" => count, "total" => total)
        } else {
            tr!("{count} de {total} archivos instalados", "count" => count, "total" => total)
        };
        let desc_w = (content_w - 24.0 - 44.0 - 40.0 - 12.0).max(120.0);
        let desc_lines = ui.gfx.wrap(&subtitle, FONT_CAPTION, false, desc_w);
        let card_h = 12.0 + 18.0 + 4.0 + desc_lines.len() as f32 * 15.0 + 4.0 + 15.0 + 12.0;
        let card = Rect::new(content_left, y, content_w, card_h);
        ui.gfx.fill_round_rect(card, ui.theme.card, CARD_RADIUS);
        ui.gfx.stroke_round_rect(card, ui.theme.border, CARD_RADIUS, 1.0);
        ui.text(card.x + 12.0, card.y + 22.0, &title, FONT_BODY, ui.theme.text, true);
        let mut ty = card.y + 26.0;
        for line in &desc_lines {
            ui.text(card.x + 12.0, ty + FONT_CAPTION, line, FONT_CAPTION, ui.theme.muted, false);
            ty += 15.0;
        }
        ui.text(card.x + 12.0, ty + 14.0, &counts, FONT_CAPTION, ui.theme.muted, false);
        let toggle_rect = Rect::new(card.right() - 12.0 - 48.0, card.y + (card_h - 32.0) * 0.5, 48.0, 32.0);
        let folder_rect = Rect::new(toggle_rect.x - 8.0 - 34.0, card.y + (card_h - 34.0) * 0.5, 34.0, 34.0);
        if ui.icon_button(folder_rect, "folder-open-symbolic", !app.busy) {
            ui.messages.push(Message::PresetPick(id.to_string()));
        }
        let active = app.state.preset_active(id);
        if ui.toggler(toggle_rect, active, !app.busy && available) {
            ui.messages.push(Message::PresetToggled(id.to_string(), !active));
        }
        y += card_h + 8.0;
    }
    y += PAD;
    let content_height = (y + ui.state.main_scroll - HEADER_H).max(0.0);
    let max_scroll = (content_height - main_rect.h).max(0.0);
    if ui.state.main_scroll > max_scroll {
        ui.state.main_scroll = max_scroll;
    }
    if ui.state.main_scroll < 0.0 {
        ui.state.main_scroll = 0.0;
    }

    // Context drawer / panel.
    if let Some(page) = app.page.clone() {
        let panel_rect = Rect::new(main_w, HEADER_H, panel_w, height - HEADER_H);
        ui.gfx.fill_rect(panel_rect, ui.theme.surface);
        ui.gfx.line(panel_rect.x, HEADER_H, panel_rect.x, height, 1.0, ui.theme.border);
        let content_top = HEADER_H + 48.0;
        let content_h = (height - content_top).max(0.0);
        ui.view = Rect::new(panel_rect.x, content_top, panel_w, content_h);
        ui.gfx.line(panel_rect.x, content_top, panel_rect.right(), content_top, 1.0, ui.theme.border);
        let inner_x = panel_rect.x + 16.0;
        let inner_w = (panel_w - 32.0).max(80.0);
        let mut py = content_top + 12.0 - ui.state.panel_scroll;
        let content_start = py;
        py = draw_panel_page(&mut ui, app, &page, inner_x, py, inner_w);
        let content_height = py - content_start + 12.0;
        let max_panel = (content_height - content_h + 12.0).max(0.0);
        if ui.state.panel_scroll > max_panel {
            ui.state.panel_scroll = max_panel;
        }
        if ui.state.panel_scroll < 0.0 {
            ui.state.panel_scroll = 0.0;
        }
        // Panel header on top of scrolling content.
        ui.gfx.fill_rect(Rect::new(panel_rect.x, HEADER_H, panel_w, 48.0), ui.theme.surface);
        ui.gfx.line(panel_rect.x, HEADER_H + 48.0, panel_rect.right(), HEADER_H + 48.0, 1.0, ui.theme.border);
        let title = match &page {
            ContextPage::Menu => tr!("Menú principal"),
            ContextPage::About => tr!("Acerca de"),
            ContextPage::Hidden => tr!("Dispositivos ocultos"),
            ContextPage::Installed => tr!("Reglas instaladas"),
            ContextPage::RulesTest => tr!("Test de reglas"),
            ContextPage::DeviceTest => tr!("Probar botones"),
            ContextPage::IconPicker(_) => tr!("Elegir icono"),
        };
        ui.view = Rect::new(panel_rect.x, HEADER_H, panel_w, 48.0);
        ui.text(inner_x, HEADER_H + 29.0, &title, FONT_HEADING, ui.theme.text, true);
        let close_rect = Rect::new(panel_rect.right() - 12.0 - 32.0, HEADER_H + 8.0, 32.0, 32.0);
        if ui.icon_button(close_rect, "window-close-symbolic", true) {
            ui.messages.push(Message::CloseContext);
        }
    }

    // Header bar (drawn after scroll content so it covers overflow).
    let header = Rect::new(0.0, 0.0, width, HEADER_H);
    ui.gfx.fill_rect(header, ui.theme.bg);
    ui.gfx.line(0.0, HEADER_H, width, HEADER_H, 1.0, ui.theme.border);
    ui.view = header;
    ui.text(PAD, 28.0, APP_NAME, FONT_BODY, ui.theme.text, true);
    let menu_rect = Rect::new(width - PAD - 34.0, 5.0, 34.0, 34.0);
    if ui.icon_button(menu_rect, "open-menu-symbolic", true) {
        ui.messages.push(Message::ShowPage(ContextPage::Menu));
    }
    let close_rect = Rect::new(menu_rect.x - 4.0 - 34.0, 5.0, 34.0, 34.0);
    if ui.icon_button(close_rect, "window-close-symbolic", true) {
        ui.state.close_requested = true;
    }

    // Footer bar.
    if footer_open {
        let footer = Rect::new(0.0, height - FOOTER_H, width, FOOTER_H);
        ui.gfx.fill_rect(footer, ui.theme.surface);
        ui.gfx.line(0.0, footer.y, width, footer.y, 1.0, ui.theme.border);
        ui.view = footer;
        let label = if app.busy { app.busy_message.clone() } else { tr!("Cambios pendientes") };
        let label = ui.gfx.truncate(&label, FONT_BODY, true, (width - 32.0 - 170.0).max(100.0));
        ui.text(PAD, footer.y + 33.0, &label, FONT_BODY, ui.theme.text, true);
        let apply_rect = Rect::new(width - PAD - 150.0, footer.y + (FOOTER_H - 36.0) * 0.5, 150.0, 36.0);
        if ui.button(apply_rect, &tr!("Aplicar cambios"), ButtonStyle::Primary, !app.busy) {
            ui.messages.push(Message::Apply);
        }
    }

    // Toasts (above footer, bottom-right).
    let mut toast_y = height - footer_h - 12.0;
    for toast in app.toasts.iter().rev() {
        let lines = ui.gfx.wrap(&toast.text, FONT_BODY, false, 360.0);
        let box_h = 16.0 + lines.len() as f32 * 17.0;
        let max_w = lines.iter().map(|line| ui.gfx.text_width(line, FONT_BODY, false)).fold(0.0_f32, f32::max);
        let box_w = (max_w + 28.0).min(388.0);
        let rect = Rect::new(width - 16.0 - box_w, toast_y - box_h, box_w, box_h);
        if rect.y < HEADER_H {
            break;
        }
        ui.gfx.fill_round_rect(rect, ui.theme.surface, 10.0);
        ui.gfx.stroke_round_rect(rect, ui.theme.border, 10.0, 1.0);
        let mut line_y = rect.y + 12.0;
        for line in &lines {
            ui.text(rect.x + 14.0, line_y + 13.0, line, FONT_BODY, ui.theme.text, false);
            line_y += 17.0;
        }
        toast_y = rect.y - 8.0;
    }

    // Dialog modal.
    if let Some(dialog) = &app.dialog {
        ui.allow_input = true;
        draw_dialog(&mut ui, app, dialog, width, height);
    }

    // Unconsumed click is cleared each frame.
    ui.state.click = None;
    ui.messages
}

fn draw_dialog(ui: &mut Ui, app: &App, dialog: &Dialog, width: f32, height: f32) {
    ui.gfx.fill_rect(Rect::new(0.0, 0.0, width, height), ui.theme.scrim);
    let title;
    let body;
    let primary;
    let primary_style;
    let destructive;
    let mut show_cancel = true;
    let mut alias_input: Option<(&str, &str)> = None;
    match dialog {
        Dialog::Alert { heading, body: text } => {
            title = heading.clone();
            body = text.clone();
            primary = tr!("Cerrar");
            primary_style = ButtonStyle::Primary;
            destructive = false;
            show_cancel = false;
        }
        Dialog::Alias { name, input, .. } => {
            title = tr!("Alias del dispositivo");
            body = tr!("Dejá el campo vacío para quitar el alias.");
            primary = tr!("Guardar");
            primary_style = ButtonStyle::Primary;
            destructive = false;
            alias_input = Some((name.as_str(), input.as_str()));
        }
        Dialog::Hide(record) => {
            title = tr!("¿Ocultar «{name}»?", "name" => record.name.clone());
            body = tr!("El dispositivo dejará de aparecer en la lista. Si su regla está activa, también se eliminará. Podés restaurarlo desde «Dispositivos ocultos».");
            primary = tr!("Ocultar");
            primary_style = ButtonStyle::Destructive;
            destructive = true;
        }
        Dialog::Connection { authorized, name, .. } => {
            if *authorized {
                title = tr!("¿Desconectar «{name}»?", "name" => name.clone());
                body = tr!("El dispositivo se desconectará del sistema.");
                primary = tr!("Desconectar");
            } else {
                title = tr!("¿Conectar «{name}»?", "name" => name.clone());
                body = tr!("El dispositivo se volverá a conectar al sistema.");
                primary = tr!("Conectar");
            }
            primary_style = ButtonStyle::Primary;
            destructive = false;
        }
        Dialog::RemoveRule(rule) => {
            title = tr!("¿Eliminar la regla?");
            body = tr!(
                "Se eliminará /etc/udev/rules.d/{filename} y se recargará udev.  Esta acción necesita autenticación de administrador.",
                "filename" => rule.filename.clone()
            );
            primary = tr!("Eliminar");
            primary_style = ButtonStyle::Destructive;
            destructive = true;
        }
        Dialog::ClearAll => {
            title = tr!("¿Eliminar todos los datos?");
            body = tr!("Se eliminarán los dispositivos guardados, sus alias, las reglas generadas y el estado de los dispositivos ocultos. Las reglas de steam-devices y game-devices-udev no se modifican. Esta acción no se puede deshacer.");
            primary = tr!("Eliminar todos los datos");
            primary_style = ButtonStyle::Destructive;
            destructive = true;
        }
    }
    let _ = destructive;
    let box_w = 480.0_f32.min(width - 32.0).max(280.0);
    let inner_w = box_w - 40.0;
    let body_lines = ui.gfx.wrap(&body, FONT_BODY, false, inner_w);
    let title_h = 28.0;
    let body_h = body_lines.len() as f32 * 18.0;
    let input_h = if alias_input.is_some() { 66.0 } else { 0.0 };
    let buttons_h = 38.0;
    let box_h = 20.0 + title_h + 8.0 + body_h + 12.0 + input_h + 14.0 + buttons_h + 20.0;
    let rect = Rect::new((width - box_w) * 0.5, ((height - box_h) * 0.5).max(16.0), box_w, box_h);
    ui.gfx.fill_round_rect(rect, ui.theme.surface, 14.0);
    ui.gfx.stroke_round_rect(rect, ui.theme.border, 14.0, 1.0);
    ui.view = rect;
    let inner_x = rect.x + 20.0;
    ui.text(inner_x, rect.y + 20.0 + 20.0, &title, FONT_TITLE, ui.theme.text, true);
    let mut ty = rect.y + 20.0 + title_h + 8.0;
    for line in &body_lines {
        ui.text(inner_x, ty + FONT_BODY, line, FONT_BODY, ui.theme.text, false);
        ty += 18.0;
    }
    ty += 6.0;
    if let Some((name, input)) = alias_input {
        let label = tr!("Alias de {name}", "name" => name.to_string());
        ui.text(inner_x, ty + 10.0, &label, FONT_CAPTION, ui.theme.muted, false);
        let field = Rect::new(inner_x, ty + 18.0, inner_w, 38.0);
        ui.gfx.fill_round_rect(field, ui.theme.bg, 8.0);
        ui.gfx.stroke_round_rect(field, ui.theme.accent, 8.0, 1.5);
        let shown = ui.gfx.truncate(input, FONT_BODY, false, field.w - 20.0);
        ui.text(field.x + 10.0, field.y + 24.0, &shown, FONT_BODY, ui.theme.text, false);
        let cursor_index = ui.state.alias_cursor.min(input.chars().count());
        let prefix: String = input.chars().take(cursor_index).collect();
        let cx = (field.x + 10.0 + ui.gfx.text_width(&prefix, FONT_BODY, false)).min(field.right() - 10.0);
        ui.gfx.line(cx, field.y + 9.0, cx, field.y + 29.0, 1.5, ui.theme.accent);
    }
    let _ = input_h;
    let _ = ty;
    let primary_w = (ui.gfx.text_width(&primary, 13.0, true) + 28.0).max(84.0);
    let cancel_w = (ui.gfx.text_width(&tr!("Cancelar"), 13.0, true) + 28.0).max(84.0);
    let primary_rect = Rect::new(rect.right() - 20.0 - primary_w, rect.bottom() - 20.0 - buttons_h, primary_w, buttons_h);
    if ui.button(primary_rect, &primary, primary_style, true) {
        ui.messages.push(Message::DialogConfirm);
    }
    if show_cancel {
        let cancel_rect = Rect::new(primary_rect.x - 10.0 - cancel_w, primary_rect.y, cancel_w, buttons_h);
        if ui.button(cancel_rect, &tr!("Cancelar"), ButtonStyle::Secondary, true) {
            ui.messages.push(Message::DialogCancel);
        }
    }
    let _ = app;
}

fn draw_icon_picker_btn(ui: &mut Ui, x: f32, cy: f32, icon_id: &str, color_id: &str) -> bool {
    let rect = Rect::new(x, cy - 17.0, 34.0, 34.0);
    let bg = color_of(color_id);
    ui.gfx.fill_round_rect(rect, bg, 9.0);
    if ui.hovered(rect) {
        ui.gfx.stroke_round_rect(rect, ui.theme.accent, 9.0, 2.0);
    }
    let icon = icon_name(icon_id);
    ui.gfx.draw_icon(&icon, rect.x + 8.0, rect.y + 8.0, 18, Col::rgb(0x1c, 0x1c, 0x1c));
    ui.click(rect)
}

fn draw_known_row(ui: &mut Ui, app: &App, x: f32, y: f32, width: f32, record: &KnownDevice, connected: Option<&Joystick>) -> f32 {
    let card_h = 60.0;
    let card = Rect::new(x, y, width, card_h);
    ui.gfx.fill_round_rect(card, ui.theme.card, CARD_RADIUS);
    ui.gfx.stroke_round_rect(card, ui.theme.border, CARD_RADIUS, 1.0);
    let icon_id = app.state.store.icon_for(&record.id);
    let color_id = normalize_color(&app.state.store.color_for(&record.id));
    if draw_icon_picker_btn(ui, card.x + 10.0, card.y + card_h * 0.5, &icon_id, &color_id) {
        ui.messages.push(Message::ShowPage(ContextPage::IconPicker(record.id.clone())));
    }
    let title = if app.state.store.alias_for(&record.id).is_empty() { record.name.clone() } else { app.state.store.alias_for(&record.id) };
    let status = if connected.is_some() { tr!("Conectado") } else { tr!("Guardado · desconectado") };
    let rule_state = if record.active { tr!("Habilitada") } else { tr!("Deshabilitada") };
    let subtitle = format!("{} · {} · {} · {}", record.bus_label(), record.identifier(), status, rule_state);
    let toggle_rect = Rect::new(card.right() - 10.0 - 44.0, card.y + (card_h - 32.0) * 0.5, 44.0, 32.0);
    let mut right = toggle_rect.x - 4.0;
    let badge_label = connected.map(|device| {
        if device.js_devices.is_empty() {
            tr!("Conectado")
        } else {
            format!("{} · {}", tr!("Conectado"), js_nodes_label(device))
        }
    });
    if let Some(label) = &badge_label {
        let label = ui.gfx.truncate(label, FONT_CAPTION, false, 180.0);
        let bw = ui.gfx.text_width(&label, FONT_CAPTION, false) + 16.0;
        let bx = right - bw;
        ui.badge(bx, card.y + card_h * 0.5, &label);
        right = bx - 6.0;
    }
    let hide_rect = Rect::new(right - 30.0, card.y + (card_h - 30.0) * 0.5, 30.0, 30.0);
    if ui.icon_button(hide_rect, "view-conceal-symbolic", !app.busy) {
        ui.messages.push(Message::ShowDialog(Dialog::Hide(Box::new(record.clone()))));
    }
    right = hide_rect.x - 2.0;
    if let Some(button) = connection_action(app, &record.vendor_id, &record.product_id, &record.serial, connected.map(|device| usb_sysname_from_devpaths(&device.devpaths)).unwrap_or_else(|| record.usb_path.clone()), &record.name) {
        let rect = Rect::new(right - 30.0, card.y + (card_h - 30.0) * 0.5, 30.0, 30.0);
        if ui.icon_button(rect, &button.0, !app.busy) {
            ui.messages.push(Message::ShowDialog(button.1));
        }
        right = rect.x - 2.0;
    }
    let alias_rect = Rect::new(right - 30.0, card.y + (card_h - 30.0) * 0.5, 30.0, 30.0);
    if ui.icon_button(alias_rect, "document-edit-symbolic", !app.busy) {
        ui.messages.push(Message::ShowDialog(Dialog::Alias {
            id: record.id.clone(),
            name: record.name.clone(),
            input: app.state.store.alias_for(&record.id),
        }));
    }
    right = alias_rect.x - 8.0;
    let text_x = card.x + 54.0;
    let text_w = (right - text_x).max(60.0);
    let title = ui.gfx.truncate(&title, FONT_BODY, true, text_w);
    let subtitle = ui.gfx.truncate(&subtitle, FONT_CAPTION, false, text_w);
    ui.text(text_x, card.y + 25.0, &title, FONT_BODY, ui.theme.text, true);
    ui.text(text_x, card.y + 43.0, &subtitle, FONT_CAPTION, ui.theme.muted, false);
    let active = app.state.pending.known.get(&record.id).copied().unwrap_or(record.active);
    if ui.toggler(toggle_rect, active, !app.busy) {
        ui.messages.push(Message::KnownToggled(record.id.clone(), !active));
    }
    y + card_h + 8.0
}

fn draw_unknown_row(ui: &mut Ui, app: &App, x: f32, y: f32, width: f32, device: &Joystick) -> f32 {
    let card_h = 60.0;
    let card = Rect::new(x, y, width, card_h);
    ui.gfx.fill_round_rect(card, ui.theme.card, CARD_RADIUS);
    ui.gfx.stroke_round_rect(card, ui.theme.border, CARD_RADIUS, 1.0);
    let identity = device_identity(device);
    let icon_id = app.state.store.icon_for(&identity);
    let color_id = normalize_color(&app.state.store.color_for(&identity));
    if draw_icon_picker_btn(ui, card.x + 10.0, card.y + card_h * 0.5, &icon_id, &color_id) {
        ui.messages.push(Message::ShowPage(ContextPage::IconPicker(identity.clone())));
    }
    let title = {
        let alias = app.state.store.alias_for(&identity);
        if alias.is_empty() { device.display_name() } else { alias }
    };
    let subtitle = format!("{} · {} · {}", device.bus_label(), device.identifier(), tr!("Conectado · sin regla guardada"));
    let toggle_rect = Rect::new(card.right() - 10.0 - 44.0, card.y + (card_h - 32.0) * 0.5, 44.0, 32.0);
    let mut right = toggle_rect.x - 4.0;
    let bw = ui.gfx.text_width(&tr!("Conectado"), FONT_CAPTION, false) + 16.0;
    ui.badge(right - bw, card.y + card_h * 0.5, &tr!("Conectado"));
    right -= bw + 6.0;
    let hide_rect = Rect::new(right - 30.0, card.y + (card_h - 30.0) * 0.5, 30.0, 30.0);
    if ui.icon_button(hide_rect, "view-conceal-symbolic", !app.busy) {
        ui.messages.push(Message::ShowDialog(Dialog::Hide(Box::new(KnownDevice::from_connected(device)))));
    }
    right = hide_rect.x - 2.0;
    if let Some(button) = connection_action(app, &device.vendor_id, &device.product_id, &device.serial, usb_sysname_from_devpaths(&device.devpaths), &device.display_name()) {
        let rect = Rect::new(right - 30.0, card.y + (card_h - 30.0) * 0.5, 30.0, 30.0);
        if ui.icon_button(rect, &button.0, !app.busy) {
            ui.messages.push(Message::ShowDialog(button.1));
        }
        right = rect.x - 2.0;
    }
    let alias_rect = Rect::new(right - 30.0, card.y + (card_h - 30.0) * 0.5, 30.0, 30.0);
    if ui.icon_button(alias_rect, "document-edit-symbolic", !app.busy) {
        ui.messages.push(Message::ShowDialog(Dialog::Alias {
            id: identity.clone(),
            name: device.display_name(),
            input: app.state.store.alias_for(&identity),
        }));
    }
    right = alias_rect.x - 8.0;
    let text_x = card.x + 54.0;
    let text_w = (right - text_x).max(60.0);
    let title = ui.gfx.truncate(&title, FONT_BODY, true, text_w);
    let subtitle = ui.gfx.truncate(&subtitle, FONT_CAPTION, false, text_w);
    ui.text(text_x, card.y + 25.0, &title, FONT_BODY, ui.theme.text, true);
    ui.text(text_x, card.y + 43.0, &subtitle, FONT_CAPTION, ui.theme.muted, false);
    let active = app.state.pending.unknown.contains_key(&identity);
    if ui.toggler(toggle_rect, active, !app.busy) {
        ui.messages.push(Message::UnknownToggled(identity, !active));
    }
    y + card_h + 8.0
}

fn connection_action(app: &App, vendor_id: &str, product_id: &str, serial: &str, usb_path: String, name: &str) -> Option<(String, Dialog)> {
    let usb = find_usb_power(&app.state.usb, vendor_id, product_id, serial, &usb_path, true)?;
    let (icon, tooltip) = if usb.authorized {
        ("system-shutdown-symbolic", "Desconectar este dispositivo")
    } else {
        ("system-reboot-symbolic", "Conectar este dispositivo")
    };
    let _ = tooltip;
    Some((
        icon.to_string(),
        Dialog::Connection {
            sysname: usb.sysname.clone(),
            authorized: usb.authorized,
            name: name.to_string(),
        },
    ))
}

#[allow(clippy::too_many_arguments)]
fn draw_ignored_row(ui: &mut Ui, app: &App, x: f32, y: f32, width: f32, device: &Joystick, record: Option<&KnownDevice>, ignored: bool) -> f32 {
    let card_h = 60.0;
    let card = Rect::new(x, y, width, card_h);
    ui.gfx.fill_round_rect(card, ui.theme.card, CARD_RADIUS);
    ui.gfx.stroke_round_rect(card, ui.theme.border, CARD_RADIUS, 1.0);
    let identity = device_identity(device);
    let subtitle = format!(
        "{} · {} · {}",
        device.bus_label(),
        device.identifier(),
        if ignored { tr!("Deshabilitado") } else { tr!("Habilitado") }
    );
    let toggle_rect = Rect::new(card.right() - 10.0 - 44.0, card.y + (card_h - 32.0) * 0.5, 44.0, 32.0);
    let mut right = toggle_rect.x - 4.0;
    if ignored {
        let label = tr!("Ignorado");
        let lw = ui.gfx.text_width(&label, FONT_CAPTION, false);
        ui.text(right - lw, card.y + card_h * 0.5 + 4.0, &label, FONT_CAPTION, ui.theme.muted, false);
        right -= lw + 8.0;
    }
    let hide_rect = Rect::new(right - 30.0, card.y + (card_h - 30.0) * 0.5, 30.0, 30.0);
    if ui.icon_button(hide_rect, "view-conceal-symbolic", !app.busy) {
        let hidden_record = record.cloned().unwrap_or_else(|| KnownDevice::from_connected(device));
        ui.messages.push(Message::ShowDialog(Dialog::Hide(Box::new(hidden_record))));
    }
    right = hide_rect.x - 2.0;
    let alias_rect = Rect::new(right - 30.0, card.y + (card_h - 30.0) * 0.5, 30.0, 30.0);
    if ui.icon_button(alias_rect, "document-edit-symbolic", !app.busy) {
        ui.messages.push(Message::ShowDialog(Dialog::Alias {
            id: identity.clone(),
            name: device.display_name(),
            input: app.state.store.alias_for(&identity),
        }));
    }
    right = alias_rect.x - 8.0;
    let text_x = card.x + 12.0;
    let text_w = (right - text_x).max(60.0);
    let title = ui.gfx.truncate(&device.display_name(), FONT_BODY, true, text_w);
    let subtitle = ui.gfx.truncate(&subtitle, FONT_CAPTION, false, text_w);
    ui.text(text_x, card.y + 25.0, &title, FONT_BODY, ui.theme.text, true);
    ui.text(text_x, card.y + 43.0, &subtitle, FONT_CAPTION, ui.theme.muted, false);
    if ui.toggler(toggle_rect, ignored, !app.busy) {
        ui.messages.push(Message::IgnoredToggled(identity, !ignored));
    }
    y + card_h + 8.0
}

fn draw_panel_page(
    ui: &mut Ui,
    app: &App,
    page: &ContextPage,
    x: f32,
    mut y: f32,
    width: f32,
) -> f32 {
    match page {
        ContextPage::Menu => {
            let entries: Vec<(String, Message, ButtonStyle)> = vec![
                (tr!("Exportar"), Message::ExportPick, ButtonStyle::Secondary),
                (tr!("Importar"), Message::ImportPick, ButtonStyle::Secondary),
                (tr!("Dispositivos ocultos"), Message::ShowPage(ContextPage::Hidden), ButtonStyle::Secondary),
                (tr!("Reglas instaladas"), Message::ShowPage(ContextPage::Installed), ButtonStyle::Secondary),
                (tr!("Test de reglas"), Message::ShowPage(ContextPage::RulesTest), ButtonStyle::Secondary),
                (tr!("Acerca de"), Message::ShowPage(ContextPage::About), ButtonStyle::Secondary),
                (tr!("Eliminar todos los datos"), Message::ShowDialog(Dialog::ClearAll), ButtonStyle::Destructive),
            ];
            for (label, message, style) in entries {
                let rect = Rect::new(x, y, width, 38.0);
                if ui.button(rect, &label, style, !app.busy || matches!(style, ButtonStyle::Destructive)) {
                    ui.messages.push(message);
                }
                y += 46.0;
            }
            y + 8.0
        }
        ContextPage::About => {
            ui.text(x, y + 20.0, APP_NAME, FONT_TITLE, ui.theme.text, true);
            y += 28.0;
            ui.text(x, y + 15.0, udev_rule_generator_core::__VERSION, FONT_BODY, ui.theme.text, false);
            y += 22.0;
            y += ui.wrap_text(x, y, width, APP_SUMMARY, FONT_BODY, ui.theme.text, false, 18.0);
            y += 8.0;
            ui.text(x, y + 13.0, "© 2026 Nicolás (nicobm)", FONT_CAPTION, ui.theme.muted, false);
            y += 20.0;
            let url = ui.gfx.truncate(ISSUE_URL, FONT_CAPTION, false, width);
            ui.text(x, y + 13.0, &url, FONT_CAPTION, ui.theme.muted, false);
            y += 22.0;
            y + 8.0
        }
        ContextPage::Hidden => {
            let hidden: Vec<KnownDevice> = app
                .state
                .store
                .devices()
                .into_iter()
                .filter(|device| device.hidden)
                .collect();
            if hidden.is_empty() {
                ui.text(x, y + 15.0, &tr!("No hay dispositivos ocultos"), FONT_BODY, ui.theme.text, false);
                return y + 32.0;
            }
            let caption = tr!("Dispositivos que no se muestran en la ventana principal.");
            y += ui.wrap_text(x, y, width, &caption, FONT_CAPTION, ui.theme.muted, false, 15.0) + 8.0;
            for device in hidden {
                let card = Rect::new(x, y, width, 62.0);
                draw_card(ui, card);
                let state = if device.active { tr!("Activa") } else { tr!("Desactivada") };
                let alias = app.state.store.alias_for(&device.id);
                let title = if alias.is_empty() { device.name.clone() } else { alias };
                let subtitle = format!("{} · {} · {}", device.bus_label(), device.identifier(), state);
                let reveal = Rect::new(card.right() - 10.0 - 32.0, card.y + 15.0, 32.0, 32.0);
                let text_w = (reveal.x - 8.0 - (card.x + 12.0)).max(60.0);
                ui.text(card.x + 12.0, card.y + 25.0, &ui.gfx.truncate(&title, FONT_BODY, true, text_w), FONT_BODY, ui.theme.text, true);
                ui.text(card.x + 12.0, card.y + 44.0, &ui.gfx.truncate(&subtitle, FONT_CAPTION, false, text_w), FONT_CAPTION, ui.theme.muted, false);
                if ui.icon_button(reveal, "view-reveal-symbolic", !app.busy) {
                    ui.messages.push(Message::Unhide(device.id.clone()));
                }
                y += 70.0;
            }
            y + 8.0
        }
        ContextPage::Installed => {
            let rules: &Vec<InstalledRule> = &app.state.installed;
            if rules.is_empty() {
                let text = tr!("No hay reglas administradas. Cuando instales una regla desde esta aplicación va a aparecer acá, con la opción de eliminarla.");
                return y + ui.wrap_text(x, y, width, &text, FONT_BODY, ui.theme.text, false, 18.0) + 12.0;
            }
            let caption = tr!("Podés eliminar una regla y udev se recargará automáticamente.");
            y += ui.wrap_text(x, y, width, &caption, FONT_CAPTION, ui.theme.muted, false, 15.0) + 8.0;
            for rule in rules {
                let kind = if rule.kind == "generated" { tr!("generada") } else { tr!("preconfigurada") };
                let mut subtitle = format!("{} · {}", rule.title, kind);
                if !rule.source.is_empty() {
                    subtitle = format!("{subtitle} · {}", rule.source);
                }
                let lines = ui.gfx.wrap(&subtitle, FONT_CAPTION, false, (width - 24.0 - 40.0).max(80.0));
                let card_h = 12.0 + 20.0 + 4.0 + lines.len() as f32 * 15.0 + 12.0;
                let card = Rect::new(x, y, width, card_h);
                draw_card(ui, card);
                let trash = Rect::new(card.right() - 10.0 - 32.0, card.y + (card_h - 32.0) * 0.5, 32.0, 32.0);
                let text_w = (trash.x - 8.0 - (card.x + 12.0)).max(60.0);
                ui.text(card.x + 12.0, card.y + 25.0, &ui.gfx.truncate(&rule.filename, FONT_BODY, true, text_w), FONT_BODY, ui.theme.text, true);
                let mut ty = card.y + 30.0;
                for line in &lines {
                    ui.text(card.x + 12.0, ty + FONT_CAPTION, line, FONT_CAPTION, ui.theme.muted, false);
                    ty += 15.0;
                }
                if ui.icon_button(trash, "user-trash-symbolic", !app.busy) {
                    ui.messages.push(Message::ShowDialog(Dialog::RemoveRule(rule.clone())));
                }
                y += card_h + 8.0;
            }
            y + 8.0
        }
        ContextPage::RulesTest => {
            let caption = tr!("Comprobación de las reglas udev de los mandos conectados.");
            y += ui.wrap_text(x, y, width, &caption, FONT_CAPTION, ui.theme.muted, false, 15.0) + 8.0;
            let Some(results) = app.rules_test.as_ref() else {
                ui.text(x, y + 15.0, &tr!("Probando reglas…"), FONT_BODY, ui.theme.text, false);
                return y + 34.0;
            };
            if results.is_empty() {
                ui.text(x, y + 15.0, &tr!("No hay mandos conectados para probar."), FONT_BODY, ui.theme.text, false);
                return y + 34.0;
            }
            for (device, properties, error) in results.iter() {
                let identity = device_identity(device);
                let alias = app.state.store.alias_for(&identity);
                let display_name = if alias.is_empty() { device.display_name() } else { alias };
                let subtitle = if let Some(error) = error {
                    error.clone()
                } else {
                    let properties = properties.clone().unwrap_or_default();
                    let tags = properties
                        .get("CURRENT_TAGS")
                        .or_else(|| properties.get("TAGS"))
                        .cloned()
                        .unwrap_or_default();
                    let has_uaccess = tags.split(':').any(|tag| tag == "uaccess");
                    let id_joystick = matches!(
                        properties
                            .get("ID_INPUT_JOYSTICK")
                            .map(|value| value.to_lowercase())
                            .as_deref(),
                        Some("1") | Some("true") | Some("yes")
                    );
                    let rule_state = match app.state.store.get(&identity) {
                        None => tr!("Sin regla guardada"),
                        Some(record) if record.active => tr!("Regla activa"),
                        Some(_) => tr!("Regla desactivada"),
                    };
                    let node = device
                        .js_devices
                        .first()
                        .or_else(|| device.event_devices.first())
                        .map(|node| node.rsplit('/').next().unwrap_or("").to_string())
                        .unwrap_or_else(|| tr!("sin nodo"));
                    let yes_no = |value: bool| if value { tr!("sí") } else { tr!("no") };
                    [
                        device.bus_label(),
                        device.identifier(),
                        node,
                        tr!("ID_INPUT_JOYSTICK: {value}", "value" => yes_no(id_joystick)),
                        tr!("uaccess: {value}", "value" => yes_no(has_uaccess)),
                        rule_state,
                    ]
                    .join(" · ")
                };
                let lines = ui.gfx.wrap(&subtitle, FONT_CAPTION, false, (width - 24.0 - 146.0).max(80.0));
                let card_h = 12.0 + 20.0 + 4.0 + lines.len() as f32 * 15.0 + 12.0;
                let card = Rect::new(x, y, width, card_h);
                draw_card(ui, card);
                let btn_w = 132.0;
                let btn_rect = Rect::new(card.right() - 10.0 - btn_w, card.y + (card_h - 34.0) * 0.5, btn_w, 34.0);
                let text_w = (btn_rect.x - 8.0 - (card.x + 12.0)).max(60.0);
                ui.text(card.x + 12.0, card.y + 25.0, &ui.gfx.truncate(&display_name, FONT_BODY, true, text_w), FONT_BODY, ui.theme.text, true);
                let mut ty = card.y + 30.0;
                for line in &lines {
                    ui.text(card.x + 12.0, ty + FONT_CAPTION, line, FONT_CAPTION, ui.theme.muted, false);
                    ty += 15.0;
                }
                let enabled = !device.event_devices.is_empty();
                if ui.button(btn_rect, &tr!("Probar botones"), ButtonStyle::Secondary, enabled) {
                    ui.messages.push(Message::OpenDeviceTest(Box::new(device.clone())));
                }
                y += card_h + 8.0;
            }
            y + 8.0
        }
        ContextPage::DeviceTest => {
            let Some(test) = app.device_test.as_ref() else {
                return y + 4.0;
            };
            ui.text(x, y + 18.0, &ui.gfx.truncate(&test.name, FONT_HEADING, true, width), FONT_HEADING, ui.theme.text, true);
            y += 26.0;
            y += ui.wrap_text(x, y, width, &test.status, FONT_BODY, ui.theme.text, false, 18.0) + 4.0;
            if !test.axes.is_empty() {
                y += ui.wrap_text(x, y, width, &test.axes, FONT_CAPTION, ui.theme.muted, false, 15.0) + 6.0;
            }
            for line in test.lines.iter().rev() {
                let lines = ui.gfx.wrap(line, 11.0, false, width);
                for wrapped in lines {
                    ui.mono(x, y + 12.0, &wrapped, 11.0, ui.theme.text);
                    y += 15.0;
                }
            }
            y + 8.0
        }
        ContextPage::IconPicker(id) => {
            let current_icon = app.state.store.icon_for(id);
            let current_color = normalize_color(&app.state.store.color_for(id));
            let gap = 8.0;
            let cell = ((width - gap * 4.0) / 5.0).min(48.0);
            let mut col = 0;
            let mut row_y = y;
            for (choice_id, choice_icon) in ICONS {
                let cx = x + col as f32 * (cell + gap);
                let rect = Rect::new(cx, row_y, cell, cell);
                let selected = *choice_id == current_icon;
                let bg = if selected { ui.theme.accent.rgba(0.18) } else if ui.hovered(rect) { ui.theme.hover.with_alpha(40) } else { ui.theme.card };
                ui.gfx.fill_round_rect(rect, bg, 9.0);
                ui.gfx.stroke_round_rect(rect, if selected { ui.theme.accent } else { ui.theme.border }, 9.0, if selected { 2.0 } else { 1.0 });
                ui.gfx.draw_icon(choice_icon, rect.x + (cell - 22.0) * 0.5, rect.y + (cell - 22.0) * 0.5, 22, ui.theme.text);
                if ui.click(rect) {
                    ui.messages.push(Message::SetIcon(id.clone(), (*choice_id).to_string()));
                }
                col += 1;
                if col == 5 {
                    col = 0;
                    row_y += cell + gap;
                }
            }
            if col != 0 {
                row_y += cell + gap;
            }
            y = row_y + 8.0;
            let swatch = 28.0;
            let sgap = 10.0;
            let mut col = 0;
            let mut sy = y;
            for choice in COLORS {
                let sx = x + col as f32 * (swatch + sgap);
                let rect = Rect::new(sx, sy, swatch, swatch);
                let selected = *choice == current_color;
                ui.gfx.fill_round_rect(rect, color_of(choice), 7.0);
                ui.gfx.stroke_round_rect(rect, if selected { ui.theme.accent } else { ui.theme.border }, 7.0, if selected { 2.0 } else { 1.0 });
                if ui.click(rect) {
                    ui.messages.push(Message::SetColor(id.clone(), (*choice).to_string()));
                }
                col += 1;
                if col == 5 {
                    col = 0;
                    sy += swatch + sgap;
                }
            }
            if col != 0 {
                sy += swatch + sgap;
            }
            sy + 8.0
        }
    }
}

fn draw_card(ui: &mut Ui, rect: Rect) {
    ui.gfx.fill_round_rect(rect, ui.theme.card, CARD_RADIUS);
    ui.gfx.stroke_round_rect(rect, ui.theme.border, CARD_RADIUS, 1.0);
}



