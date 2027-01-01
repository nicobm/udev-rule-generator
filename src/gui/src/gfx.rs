//! Software rendering primitives for the Wayland GUI (tiny-skia + ab_glyph).

use std::collections::HashMap;
use std::fs;

use ab_glyph::{Font, FontArc, Glyph, PxScale, ScaleFont, point};
use tiny_skia::{
    Color, FillRule, Paint, PathBuilder, Pixmap, Rect as SkRect, Stroke, Transform,
};

pub const FONT_BODY: f32 = 13.0;
pub const FONT_CAPTION: f32 = 11.0;
pub const FONT_HEADING: f32 = 15.0;
pub const FONT_TITLE: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Col(pub u8, pub u8, pub u8, pub u8);

impl Col {
    pub const WHITE: Col = Col(255, 255, 255, 255);
    pub const BLACK: Col = Col(0, 0, 0, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Col(r, g, b, 255)
    }
    pub const fn rgba(self, a: f32) -> Self {
        Col(self.0, self.1, self.2, (a.clamp(0.0, 1.0) * 255.0) as u8)
    }
    pub fn with_alpha(self, a: u8) -> Self {
        Col(self.0, self.1, self.2, a)
    }
    fn sk(self) -> Color {
        Color::from_rgba8(self.0, self.1, self.2, self.3)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub bg: Col,
    pub surface: Col,
    pub card: Col,
    pub border: Col,
    pub text: Col,
    pub muted: Col,
    pub accent: Col,
    pub accent_text: Col,
    pub danger: Col,
    pub success: Col,
    pub toggle_off: Col,
    pub hover: Col,
    pub scrim: Col,
    pub badge_bg: Col,
}

impl Theme {
    pub fn new(dark: bool) -> Self {
        if dark {
            Theme {
                bg: Col::rgb(0x1b, 0x1b, 0x1d),
                surface: Col::rgb(0x24, 0x24, 0x27),
                card: Col::rgb(0x2e, 0x2e, 0x32),
                border: Col::rgb(0x46, 0x46, 0x4b),
                text: Col::rgb(0xf2, 0xf2, 0xf4),
                muted: Col::rgb(0xae, 0xae, 0xb4),
                accent: Col::rgb(0x6b, 0xa8, 0xff),
                accent_text: Col::rgb(0x0d, 0x1b, 0x2e),
                danger: Col::rgb(0xe5, 0x48, 0x4d),
                success: Col::rgb(0x4c, 0xaf, 0x7d),
                toggle_off: Col::rgb(0x5a, 0x5a, 0x60),
                hover: Col::WHITE.rgba(0.10),
                scrim: Col::BLACK.rgba(0.55),
                badge_bg: Col::rgb(0x4c, 0xaf, 0x7d).rgba(0.22),
            }
        } else {
            Theme {
                bg: Col::rgb(0xf3, 0xf2, 0xf0),
                surface: Col::WHITE,
                card: Col::WHITE,
                border: Col::rgb(0xd4, 0xd2, 0xcd),
                text: Col::rgb(0x1c, 0x1c, 0x1e),
                muted: Col::rgb(0x62, 0x62, 0x68),
                accent: Col::rgb(0x35, 0x84, 0xe4),
                accent_text: Col::WHITE,
                danger: Col::rgb(0xc9, 0x2a, 0x2e),
                success: Col::rgb(0x2e, 0xa0, 0x5b),
                toggle_off: Col::rgb(0xb8, 0xb8, 0xbc),
                hover: Col::BLACK.rgba(0.07),
                scrim: Col::BLACK.rgba(0.35),
                badge_bg: Col::rgb(0x2e, 0xa0, 0x5b).rgba(0.16),
            }
        }
    }
}

struct Fonts {
    regular: FontArc,
    bold: FontArc,
    mono: FontArc,
}

fn font_from_face(db: &fontdb::Database, id: fontdb::ID) -> Option<FontArc> {
    let face = db.face(id)?;
    let bytes: Vec<u8> = match &face.source {
        fontdb::Source::File(path) => fs::read(path).ok()?,
        fontdb::Source::Binary(data) => data.as_ref().as_ref().to_vec(),
    };
    FontArc::try_from_vec(bytes).ok()
}

fn load_font(db: &fontdb::Database, family: fontdb::Family<'_>, weight: fontdb::Weight) -> Option<FontArc> {
    let query = fontdb::Query {
        families: &[family],
        weight,
        stretch: fontdb::Stretch::Normal,
        style: fontdb::Style::Normal,
    };
    if let Some(id) = db.query(&query)
        && let Some(font) = font_from_face(db, id)
    {
        return Some(font);
    }
    for face in db.faces() {
        if let Some(font) = font_from_face(db, face.id) {
            return Some(font);
        }
    }
    None
}

impl Fonts {
    fn load() -> Option<Self> {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let regular = load_font(&db, fontdb::Family::SansSerif, fontdb::Weight::NORMAL)
            .or_else(|| load_font(&db, fontdb::Family::Name("DejaVu Sans"), fontdb::Weight::NORMAL))?;
        let bold = load_font(&db, fontdb::Family::SansSerif, fontdb::Weight::BOLD)
            .unwrap_or_else(|| regular.clone());
        let mono = load_font(&db, fontdb::Family::Monospace, fontdb::Weight::NORMAL)
            .unwrap_or_else(|| regular.clone());
        Some(Fonts { regular, bold, mono })
    }
}

fn icon_bytes(name: &str) -> Option<&'static [u8]> {
    macro_rules! icon {
        ($file:literal) => {
            Some(include_bytes!(concat!(
                "../../../data/gui/icons/hicolor/scalable/actions/",
                $file,
                ".svg"
            )))
        };
    }
    match name {
        "controller-symbolic" => icon!("controller-symbolic"),
        "gamepad-symbolic" => icon!("gamepad-symbolic"),
        "face-cool-symbolic" => icon!("face-cool-symbolic"),
        "joystick-symbolic" => icon!("joystick-symbolic"),
        "nintendo-switch-symbolic" => icon!("nintendo-switch-symbolic"),
        "playstation-symbolic" => icon!("playstation-symbolic"),
        "xbox-symbolic" => icon!("xbox-symbolic"),
        "steam-symbolic" => icon!("steam-symbolic"),
        "dpad-symbolic" => icon!("dpad-symbolic"),
        "document-edit-symbolic" => icon!("document-edit-symbolic"),
        "system-shutdown-symbolic" => icon!("system-shutdown-symbolic"),
        "system-reboot-symbolic" => icon!("system-reboot-symbolic"),
        "view-conceal-symbolic" => icon!("view-conceal-symbolic"),
        "view-reveal-symbolic" => icon!("view-reveal-symbolic"),
        "folder-open-symbolic" => icon!("folder-open-symbolic"),
        "user-trash-symbolic" => icon!("user-trash-symbolic"),
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum FontStyle {
    Regular,
    Bold,
    Mono,
}

pub struct Gfx {
    pub pixmap: Pixmap,
    pub width: u32,
    pub height: u32,
    fonts: Option<Fonts>,
    /// Alpha masks of rendered SVG icons at a given pixel size.
    icons: HashMap<(String, u32), Option<Vec<u8>>>,
}

impl Gfx {
    pub fn new(width: u32, height: u32) -> Option<Self> {
        let pixmap = Pixmap::new(width, height)?;
        Some(Self {
            pixmap,
            width,
            height,
            fonts: Fonts::load(),
            icons: HashMap::new(),
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) -> bool {
        if width == self.width && height == self.height {
            return true;
        }
        let Some(pixmap) = Pixmap::new(width, height) else {
            return false;
        };
        self.pixmap = pixmap;
        self.width = width;
        self.height = height;
        true
    }

    pub fn clear(&mut self, color: Col) {
        self.pixmap.fill(color.sk());
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Col) {
        if color.3 == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let Some(sk) = SkRect::from_xywh(rect.x, rect.y, rect.w, rect.h) else {
            return;
        };
        self.pixmap.fill_rect(sk, &paint(color), Transform::identity(), None);
    }

    fn round_path(rect: Rect, radius: f32) -> Option<tiny_skia::Path> {
        let r = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        if r <= 0.01 {
            return SkRect::from_xywh(rect.x, rect.y, rect.w, rect.h).map(PathBuilder::from_rect);
        }
        let mut pb = PathBuilder::new();
        let x = rect.x;
        let y = rect.y;
        let w = rect.w;
        let h = rect.h;
        pb.move_to(x + r, y);
        pb.line_to(x + w - r, y);
        pb.quad_to(x + w, y, x + w, y + r);
        pb.line_to(x + w, y + h - r);
        pb.quad_to(x + w, y + h, x + w - r, y + h);
        pb.line_to(x + r, y + h);
        pb.quad_to(x, y + h, x, y + h - r);
        pb.line_to(x, y + r);
        pb.quad_to(x, y, x + r, y);
        pb.close();
        pb.finish()
    }

    pub fn fill_round_rect(&mut self, rect: Rect, color: Col, radius: f32) {
        if color.3 == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Some(path) = Self::round_path(rect, radius) {
            self.pixmap.fill_path(&path, &paint(color), FillRule::Winding, Transform::identity(), None);
        }
    }

    pub fn stroke_round_rect(&mut self, rect: Rect, color: Col, radius: f32, width: f32) {
        if color.3 == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Some(path) = Self::round_path(rect, radius) {
            let stroke = Stroke { width, ..Default::default() };
            self.pixmap.stroke_path(&path, &paint(color), &stroke, Transform::identity(), None);
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: Col) {
        if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
            self.pixmap.fill_path(&path, &paint(color), FillRule::Winding, Transform::identity(), None);
        }
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: Col) {
        let mut pb = PathBuilder::new();
        pb.move_to(x1, y1);
        pb.line_to(x2, y2);
        if let Some(path) = pb.finish() {
            let stroke = Stroke { width, ..Default::default() };
            self.pixmap.stroke_path(&path, &paint(color), &stroke, Transform::identity(), None);
        }
    }

    pub fn font(&self, bold: bool, mono: bool) -> Option<&FontArc> {
        let fonts = self.fonts.as_ref()?;
        Some(if mono {
            &fonts.mono
        } else if bold {
            &fonts.bold
        } else {
            &fonts.regular
        })
    }

    pub fn text_width(&self, text: &str, size: f32, bold: bool) -> f32 {
        self.text_width_with(text, size, bold, false)
    }

    fn text_width_with(&self, text: &str, size: f32, bold: bool, mono: bool) -> f32 {
        let Some(font) = self.font(bold, mono) else {
            return text.chars().count() as f32 * size * 0.55;
        };
        let scaled = font.as_scaled(PxScale::from(size));
        text.chars()
            .map(|ch| if ch == '\t' { scaled.h_advance(scaled.glyph_id(' ')) * 4.0 } else { scaled.h_advance(scaled.glyph_id(ch)) })
            .sum()
    }

    pub fn truncate(&self, text: &str, size: f32, bold: bool, max_width: f32) -> String {
        if self.text_width(text, size, bold) <= max_width {
            return text.to_string();
        }
        let ellipsis = "…";
        let ew = self.text_width(ellipsis, size, bold);
        let mut out = String::new();
        let mut width = 0.0;
        for ch in text.chars() {
            let cw = self.text_width(&ch.to_string(), size, bold);
            if width + cw + ew > max_width {
                break;
            }
            out.push(ch);
            width += cw;
        }
        out.push_str(ellipsis);
        out
    }

    pub fn wrap(&self, text: &str, size: f32, bold: bool, max_width: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            let words: Vec<&str> = paragraph.split_whitespace().collect();
            if words.is_empty() {
                lines.push(String::new());
                continue;
            }
            let mut line = String::new();
            for word in words {
                let candidate = if line.is_empty() {
                    word.to_string()
                } else {
                    format!("{line} {word}")
                };
                if self.text_width(&candidate, size, bold) <= max_width || line.is_empty() && self.text_width(word, size, bold) <= max_width {
                    line = candidate;
                } else if line.is_empty() {
                    // Hard-split a word longer than the line.
                    let mut chunk = String::new();
                    for ch in word.chars() {
                        let test = format!("{chunk}{ch}");
                        if self.text_width(&test, size, bold) > max_width && !chunk.is_empty() {
                            lines.push(std::mem::take(&mut chunk));
                        }
                        chunk.push(ch);
                    }
                    line = chunk;
                } else {
                    lines.push(std::mem::take(&mut line));
                    line = word.to_string();
                }
            }
            if !line.is_empty() {
                lines.push(line);
            }
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }

    pub fn draw_text(&mut self, x: f32, baseline: f32, text: &str, size: f32, color: Col, bold: bool) {
        let style = if bold { FontStyle::Bold } else { FontStyle::Regular };
        self.draw_text_with(x, baseline, text, size, color, style);
    }

    pub fn draw_mono(&mut self, x: f32, baseline: f32, text: &str, size: f32, color: Col) {
        self.draw_text_with(x, baseline, text, size, color, FontStyle::Mono);
    }

    fn draw_text_with(&mut self, x: f32, baseline: f32, text: &str, size: f32, color: Col, style: FontStyle) {
        if color.3 == 0 || text.is_empty() {
            return;
        }
        let Some(font) = self.font(
            matches!(style, FontStyle::Bold),
            matches!(style, FontStyle::Mono),
        )
        .cloned()
        else {
            return;
        };
        let scaled = font.as_scaled(PxScale::from(size));
        let mut caret = x;
        let width = self.pixmap.width() as i32;
        let height = self.pixmap.height() as i32;
        let sr = color.0 as f32 / 255.0;
        let sg = color.1 as f32 / 255.0;
        let sb = color.2 as f32 / 255.0;
        let sa = color.3 as f32 / 255.0;
        for ch in text.chars() {
            let glyph_id = scaled.glyph_id(ch);
            let glyph = Glyph {
                id: glyph_id,
                scale: scaled.scale(),
                position: point(caret, baseline),
            };
            if let Some(outline) = font.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                outline.draw(|gx, gy, coverage| {
                    if coverage <= 0.0 {
                        return;
                    }
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    if px < 0 || py < 0 || px >= width || py >= height {
                        return;
                    }
                    let alpha = (coverage.clamp(0.0, 1.0) * sa).clamp(0.0, 1.0);
                    blend_pixel(&mut self.pixmap, px, py, sr, sg, sb, alpha);
                });
            }
            caret += scaled.h_advance(glyph_id);
        }
    }

    pub fn icon_alpha(&mut self, name: &str, size: u32) -> Option<&[u8]> {
        let key = (name.to_string(), size);
        if !self.icons.contains_key(&key) {
            let mask = render_icon_mask(name, size);
            self.icons.insert(key.clone(), mask);
        }
        self.icons.get(&key).and_then(|value| value.as_deref())
    }

    pub fn draw_icon(&mut self, name: &str, x: f32, y: f32, size: u32, color: Col) {
        if name == "open-menu-symbolic" {
            let s = size as f32;
            let cx = x + s * 0.18;
            let right = x + s * 0.82;
            for i in 0..3 {
                let yy = y + s * (0.28 + i as f32 * 0.22);
                self.line(cx, yy, right, yy, (s * 0.09).max(1.5), color);
            }
            return;
        }
        if name == "window-close-symbolic" {
            let s = size as f32;
            let a = s * 0.24;
            let b = s * 0.76;
            let w = (s * 0.09).max(1.5);
            self.line(x + a, y + a, x + b, y + b, w, color);
            self.line(x + b, y + a, x + a, y + b, w, color);
            return;
        }
        let Some(alpha) = self.icon_alpha(name, size).map(|a| a.to_vec()) else {
            return;
        };
        let w = size as i32;
        let px0 = x.round() as i32;
        let py0 = y.round() as i32;
        let canvas_w = self.pixmap.width() as i32;
        let canvas_h = self.pixmap.height() as i32;
        let sr = color.0 as f32 / 255.0;
        let sg = color.1 as f32 / 255.0;
        let sb = color.2 as f32 / 255.0;
        let sa = color.3 as f32 / 255.0;
        for iy in 0..w {
            let dy = py0 + iy;
            if dy < 0 || dy >= canvas_h {
                continue;
            }
            for ix in 0..w {
                let dx = px0 + ix;
                if dx < 0 || dx >= canvas_w {
                    continue;
                }
                let a = alpha[(iy * w + ix) as usize];
                if a == 0 {
                    continue;
                }
                let alpha = (a as f32 / 255.0) * sa;
                blend_pixel(&mut self.pixmap, dx, dy, sr, sg, sb, alpha);
            }
        }
    }

    pub fn take_bgra(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixmap.data().len());
        for px in self.pixmap.data().as_chunks::<4>().0 {
            out.push(px[2]);
            out.push(px[1]);
            out.push(px[0]);
            out.push(px[3]);
        }
        out
    }
}

fn paint(color: Col) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(color.sk());
    p
}

fn blend_pixel(pixmap: &mut Pixmap, x: i32, y: i32, r: f32, g: f32, b: f32, a: f32) {
    if a <= 0.0 {
        return;
    }
    let w = pixmap.width() as i32;
    let h = pixmap.height() as i32;
    if x < 0 || y < 0 || x >= w || y >= h {
        return;
    }
    let idx = ((y as u32 * pixmap.width() + x as u32) * 4) as usize;
    let data = pixmap.data_mut();
    let inv = 1.0 - a;
    let dst_r = data[idx] as f32 / 255.0;
    let dst_g = data[idx + 1] as f32 / 255.0;
    let dst_b = data[idx + 2] as f32 / 255.0;
    let dst_a = data[idx + 3] as f32 / 255.0;
    let out_a = a + dst_a * inv;
    let out_r = r * a + dst_r * inv;
    let out_g = g * a + dst_g * inv;
    let out_b = b * a + dst_b * inv;
    if out_a <= 0.0 {
        data[idx] = 0;
        data[idx + 1] = 0;
        data[idx + 2] = 0;
        data[idx + 3] = 0;
        return;
    }
    // Store premultiplied components (tiny-skia Pixmap is premultiplied RGBA).
    data[idx] = (out_r.min(out_a) * 255.0).round() as u8;
    data[idx + 1] = (out_g.min(out_a) * 255.0).round() as u8;
    data[idx + 2] = (out_b.min(out_a) * 255.0).round() as u8;
    data[idx + 3] = (out_a * 255.0).round() as u8;
}

fn render_icon_mask(name: &str, size: u32) -> Option<Vec<u8>> {
    let bytes = icon_bytes(name)?;
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default()).ok()?;
    let src_size = tree.size();
    let mut pixmap = Pixmap::new(size, size)?;
    let scale_x = size as f32 / src_size.width().max(1.0);
    let scale_y = size as f32 / src_size.height().max(1.0);
    resvg::render(&tree, Transform::from_scale(scale_x, scale_y), &mut pixmap.as_mut());
    let mut out = Vec::with_capacity((size * size) as usize);
    for px in pixmap.data().as_chunks::<4>().0 {
        // The source icons are a single dark fill; keep their alpha only.
        out.push(px[3]);
    }
    Some(out)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_embedded_svg_icon_without_display() {
        let mask = render_icon_mask("gamepad-symbolic", 32).expect("icon mask");
        assert_eq!(mask.len(), 32 * 32);
        assert!(mask.iter().any(|alpha| *alpha > 0));
    }

    #[test]
    fn software_pixmap_produces_bgra_frame() {
        let mut gfx = Gfx::new(8, 8).expect("pixmap");
        gfx.clear(Col::rgb(0x12, 0x34, 0x56));
        gfx.fill_round_rect(Rect::new(1.0, 1.0, 6.0, 6.0), Col::WHITE, 2.0);
        let frame = gfx.take_bgra();
        assert_eq!(frame.len(), 8 * 8 * 4);
        assert_eq!(&frame[..4], &[0x56, 0x34, 0x12, 0xff]);
        let center = (4 * 8 + 4) * 4;
        assert_eq!(&frame[center..center + 4], &[0xff, 0xff, 0xff, 0xff]);
    }
}
