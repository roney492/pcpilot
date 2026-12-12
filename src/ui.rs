//! Look and feel: palettes, fonts, hand-drawn icons, gradients and the few custom widgets.
use crate::actions::{Confirm, Prefs};
use eframe::egui::epaint::{Mesh, Shadow};
use eframe::egui::*;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    pub bg: Color32,
    pub sidebar: Color32,
    pub panel: Color32,
    pub header: Color32,
    pub border: Color32,
    pub card: Color32,
    pub card_border: Color32,
    pub active: Color32,
    pub input: Color32,
    pub accent: Color32,
    pub accent2: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub muted: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub warn_bg: Color32,
    pub danger: Color32,
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

impl Pal {
    pub fn new(dark: bool) -> Pal {
        if dark {
            Pal {
                dark,
                bg: hex(0x0b1020),
                sidebar: hex(0x0c1229),
                panel: hex(0x0f1634),
                header: hex(0x131c40),
                border: hex(0x26305a),
                card: hex(0x151f45),
                card_border: hex(0x3b4a8a),
                active: hex(0x1b2557),
                input: hex(0x0c1229),
                accent: hex(0x7c5cff),
                accent2: hex(0x22d3ee),
                text: hex(0xe6e9f5),
                text2: hex(0xa9b1d6),
                muted: hex(0x6b74a0),
                ok: hex(0x34d399),
                warn: hex(0xfbbf24),
                warn_bg: hex(0x1a1830),
                danger: hex(0xf87171),
            }
        } else {
            Pal {
                dark,
                bg: hex(0xeef1fa),
                sidebar: hex(0xe9edf8),
                panel: hex(0xf6f8fd),
                header: hex(0xffffff),
                border: hex(0xd9dff0),
                card: hex(0xffffff),
                card_border: hex(0xc3cbe8),
                active: hex(0xe3defe),
                input: hex(0xffffff),
                accent: hex(0x7c5cff),
                accent2: hex(0x0fb5d4),
                text: hex(0x141a33),
                text2: hex(0x4b5479),
                muted: hex(0x7d86ad),
                ok: hex(0x059669),
                warn: hex(0xa16207),
                warn_bg: hex(0xfff6dc),
                danger: hex(0xdc2626),
            }
        }
    }
    fn shadow(&self, blur: u8, dy: i8) -> Shadow {
        Shadow { offset: [0, dy], blur, spread: 0, color: Color32::from_black_alpha(if self.dark { 110 } else { 30 }) }
    }
}

/// Windows "app mode": true when the user prefers light apps.
pub fn system_is_light() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;
    let (mut data, mut size) = (0u32, 4u32);
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    r.is_ok() && data == 1
}

/// Dark or light title bar (and its colour) to match the theme. Best effort: needs Windows 11 for the colours.
pub fn style_title_bar(p: &Pal) -> bool {
    use windows::Win32::Foundation::{COLORREF, HWND};
    use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::{PCWSTR, w};
    let bgr = |c: Color32| COLORREF(c.r() as u32 | (c.g() as u32) << 8 | (c.b() as u32) << 16);
    unsafe {
        let Ok(hwnd) = FindWindowW(PCWSTR::null(), w!("pcpilot")) else { return false };
        let hwnd: HWND = hwnd;
        let dark = p.dark as i32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, 4);
        let (cap, txt) = (bgr(p.header), bgr(p.text));
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &cap as *const _ as *const _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &txt as *const _ as *const _, 4);
    }
    true
}

// ---------- fonts and theme ----------

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let mut load = |key: &str, file: &str| -> bool {
        match std::fs::read(format!("C:\\Windows\\Fonts\\{file}")) {
            Ok(b) => {
                fonts.font_data.insert(key.into(), Arc::new(FontData::from_owned(b)));
                true
            }
            Err(_) => false, // keep egui's built-in font
        }
    };
    let (regular, semi) = (load("segoe", "segoeui.ttf"), load("segoe_sb", "seguisb.ttf"));
    let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut prop = base.clone();
    if regular {
        prop.insert(0, "segoe".into());
    }
    let mut sb = base;
    if semi {
        sb.insert(0, "segoe_sb".into());
    } else if regular {
        sb.insert(0, "segoe".into());
    }
    fonts.families.insert(FontFamily::Proportional, prop);
    fonts.families.insert(FontFamily::Name("semibold".into()), sb);
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &Context, p: &Pal) {
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.panel;
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.extreme_bg_color = p.input;
    v.faint_bg_color = p.card;
    v.window_corner_radius = CornerRadius::same(16);
    v.menu_corner_radius = CornerRadius::same(12);
    v.window_shadow = p.shadow(40, 14);
    v.popup_shadow = p.shadow(28, 10);
    v.selection.bg_fill = p.accent.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, p.accent2);
    v.text_cursor.stroke = Stroke::new(2.0, p.accent2);
    v.hyperlink_color = p.accent2;
    let r = CornerRadius::same(10);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text2);
    w.noninteractive.corner_radius = r;
    for (wv, fill, stroke) in [
        (&mut w.inactive, p.card, p.border),
        (&mut w.hovered, p.active, p.accent.gamma_multiply(0.7)),
        (&mut w.active, p.active, p.accent),
        (&mut w.open, p.active, p.accent.gamma_multiply(0.7)),
    ] {
        wv.bg_fill = fill;
        wv.weak_bg_fill = fill;
        wv.bg_stroke = Stroke::new(1.0, stroke);
        wv.fg_stroke = Stroke::new(1.0, p.text);
        wv.corner_radius = r;
        wv.expansion = 0.0;
    }
    ctx.set_theme(if p.dark { ThemePreference::Dark } else { ThemePreference::Light });
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 8.0);
        let mut sc = style::ScrollStyle::floating();
        sc.floating_width = 4.0; // a thin bar that is visible even at rest, so people can tell there is more
        sc.dormant_background_opacity = 0.35;
        sc.dormant_handle_opacity = 0.8;
        s.spacing.scroll = sc;
        s.text_styles = [
            (TextStyle::Heading, semibold(26.0)),
            (TextStyle::Body, FontId::proportional(15.0)),
            (TextStyle::Button, semibold(15.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(14.0)),
        ]
        .into();
    });
}

// ---------- text ----------

pub fn title(t: &str, p: &Pal) -> RichText {
    RichText::new(t).font(semibold(26.0)).color(p.text)
}
pub fn section(t: &str, p: &Pal) -> RichText {
    RichText::new(t).font(semibold(18.0)).color(p.text)
}
pub fn body(t: &str, p: &Pal) -> RichText {
    RichText::new(t).size(15.0).color(p.text)
}
pub fn second(t: &str, p: &Pal) -> RichText {
    RichText::new(t).size(15.0).color(p.text2)
}
pub fn caption(t: &str, p: &Pal) -> RichText {
    RichText::new(t).size(12.0).color(p.muted)
}
/// Small letter-spaced label. The one place text is all caps.
pub fn label_caps(ui: &mut Ui, t: &str, p: &Pal) {
    let spaced: String = t.to_uppercase().chars().flat_map(|c| [c, '\u{200a}']).collect();
    ui.label(RichText::new(spaced).size(11.0).color(p.muted));
}

// ---------- gradients ----------

fn outline(rect: Rect, r: f32) -> Vec<(Pos2, Vec2)> {
    let r = r.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.5);
    let arcs = [(rect.right() - r, rect.top() + r, -90.0), (rect.right() - r, rect.bottom() - r, 0.0), (rect.left() + r, rect.bottom() - r, 90.0), (rect.left() + r, rect.top() + r, 180.0)];
    let mut v = vec![];
    for (cx, cy, a0) in arcs {
        for i in 0..=8 {
            let a = (a0 + 90.0 * i as f32 / 8.0f32).to_radians();
            v.push((pos2(cx + r * a.cos(), cy + r * a.sin()), vec2(a.cos(), a.sin())));
        }
    }
    v
}

/// A rounded rectangle filled with a gradient (horizontal, or vertical when `vertical`), with a soft 1 px edge.
pub fn gradient(rect: Rect, r: f32, c1: Color32, c2: Color32, vertical: bool, opacity: f32) -> Shape {
    let pts = outline(rect, r);
    let col = |p: Pos2| {
        let t = if vertical { (p.y - rect.top()) / rect.height().max(1.0) } else { (p.x - rect.left()) / rect.width().max(1.0) };
        c1.lerp_to_gamma(c2, t.clamp(0.0, 1.0)).gamma_multiply(opacity)
    };
    let mut m = Mesh::default();
    m.colored_vertex(rect.center(), col(rect.center()));
    let n = pts.len() as u32;
    for (p, _) in &pts {
        m.colored_vertex(*p, col(*p));
    }
    for (p, nrm) in &pts {
        m.colored_vertex(*p + *nrm, Color32::TRANSPARENT);
    }
    for i in 0..n {
        let (a, b) = (1 + i, 1 + (i + 1) % n);
        let (fa, fb) = (1 + n + i, 1 + n + (i + 1) % n);
        m.add_triangle(0, a, b);
        m.add_triangle(a, fa, fb);
        m.add_triangle(a, fb, b);
    }
    Shape::mesh(m)
}

pub fn violet_cyan(p: &Pal, rect: Rect, r: f32, opacity: f32) -> Shape {
    gradient(rect, r, p.accent, p.accent2, false, opacity)
}

// ---------- icons ----------

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Power,
    Apps,
    Globe,
    Speaker,
    Clock,
    Plus,
    Send,
    Check,
    Trash,
    Gear,
    Info,
    Menu,
    Back,
}

/// Draws an icon on a 24-unit grid scaled to `size`, with the painter (no emoji, no image files).
pub fn icon(painter: &Painter, kind: Icon, center: Pos2, size: f32, color: Color32) {
    let s = size / 24.0;
    let pt = |x: f32, y: f32| center + vec2((x - 12.0) * s, (y - 12.0) * s);
    let stroke = Stroke::new((1.7 * s).max(1.2), color);
    let line = |pts: &[(f32, f32)]| painter.add(Shape::line(pts.iter().map(|(x, y)| pt(*x, *y)).collect(), stroke));
    let arc = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32| {
        let pts: Vec<(f32, f32)> = (0..=24).map(|i| { let a = (a0 + (a1 - a0) * i as f32 / 24.0).to_radians(); (cx + r * a.cos(), cy + r * a.sin()) }).collect();
        line(&pts);
    };
    match kind {
        Icon::Power => {
            arc(12.0, 13.0, 7.5, -50.0, 230.0);
            line(&[(12.0, 3.5), (12.0, 12.0)]);
        }
        Icon::Apps => {
            for (x, y) in [(4.0, 4.0), (14.0, 4.0), (4.0, 14.0), (14.0, 14.0)] {
                painter.rect_stroke(Rect::from_min_size(pt(x, y), vec2(6.0 * s, 6.0 * s)), CornerRadius::same((1.5 * s) as u8 + 1), stroke, StrokeKind::Inside);
            }
        }
        Icon::Globe => {
            painter.circle_stroke(pt(12.0, 12.0), 9.0 * s, stroke);
            line(&[(3.0, 12.0), (21.0, 12.0)]);
            let e: Vec<(f32, f32)> = (0..=32).map(|i| { let a = (i as f32 / 32.0 * 360.0).to_radians(); (12.0 + 4.2 * a.cos(), 12.0 + 9.0 * a.sin()) }).collect();
            line(&e);
        }
        Icon::Speaker => {
            painter.add(Shape::closed_line([(4.0, 9.5), (8.0, 9.5), (13.0, 5.0), (13.0, 19.0), (8.0, 14.5), (4.0, 14.5)].iter().map(|(x, y)| pt(*x, *y)).collect(), stroke));
            arc(13.0, 12.0, 4.5, -45.0, 45.0);
            arc(13.0, 12.0, 8.0, -45.0, 45.0);
        }
        Icon::Clock => {
            painter.circle_stroke(pt(12.0, 12.0), 9.0 * s, stroke);
            line(&[(12.0, 6.5), (12.0, 12.0), (16.0, 14.5)]);
        }
        Icon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Send => {
            line(&[(12.0, 19.0), (12.0, 6.0)]);
            line(&[(6.0, 12.0), (12.0, 6.0), (18.0, 12.0)]);
        }
        Icon::Check => {
            line(&[(5.0, 12.5), (10.0, 17.5), (19.0, 7.0)]);
        }
        Icon::Trash => {
            line(&[(4.5, 7.0), (19.5, 7.0)]);
            line(&[(9.0, 7.0), (9.0, 4.5), (15.0, 4.5), (15.0, 7.0)]);
            line(&[(6.5, 7.0), (7.5, 19.5), (16.5, 19.5), (17.5, 7.0)]);
            line(&[(10.0, 10.5), (10.0, 16.0)]);
            line(&[(14.0, 10.5), (14.0, 16.0)]);
        }
        Icon::Gear => {
            painter.circle_stroke(pt(12.0, 12.0), 7.0 * s, stroke);
            painter.circle_stroke(pt(12.0, 12.0), 2.8 * s, stroke);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                line(&[(12.0 + 7.0 * a.cos(), 12.0 + 7.0 * a.sin()), (12.0 + 10.0 * a.cos(), 12.0 + 10.0 * a.sin())]);
            }
        }
        Icon::Info => {
            painter.circle_stroke(pt(12.0, 12.0), 9.0 * s, stroke);
            line(&[(12.0, 11.0), (12.0, 17.0)]);
            painter.circle_filled(pt(12.0, 7.6), 1.2 * s + 0.3, color);
        }
        Icon::Menu => {
            line(&[(4.0, 7.0), (20.0, 7.0)]);
            line(&[(4.0, 12.0), (20.0, 12.0)]);
            line(&[(4.0, 17.0), (20.0, 17.0)]);
        }
        Icon::Back => {
            line(&[(15.0, 5.5), (8.5, 12.0), (15.0, 18.5)]);
        }
    }
}

// ---------- widgets ----------

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Outline,
    Ghost,
    Danger,
}

/// Rounded button with hover lift and press scale. Returns the click response.
pub fn button(ui: &mut Ui, p: &Pal, label: &str, kind: Kind, ic: Option<Icon>) -> Response {
    let font = semibold(15.0);
    let fg = match kind {
        Kind::Primary => Color32::WHITE,
        Kind::Danger => p.danger,
        _ => p.text,
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let icon_w = if ic.is_some() { 24.0 } else { 0.0 };
    let size = vec2(galley.size().x + icon_w + 32.0, 38.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let h = ui.ctx().animate_value_with_time(resp.id.with("h"), resp.hovered() as u8 as f32, 0.12);
    let press = ui.ctx().animate_value_with_time(resp.id.with("p"), resp.is_pointer_button_down_on() as u8 as f32, 0.06);
    let rect = rect.translate(vec2(0.0, -h)).shrink(press * 1.5);
    let pa = ui.painter();
    match kind {
        Kind::Primary => {
            if h > 0.0 {
                pa.add(p.shadow((10.0 + 6.0 * h) as u8, 3).as_shape(rect, 10.0));
            }
            pa.rect_filled(rect, 10.0, p.accent.lerp_to_gamma(Color32::WHITE, 0.14 * h));
        }
        Kind::Outline | Kind::Danger => {
            let edge = if kind == Kind::Danger { p.danger } else { p.card_border };
            pa.rect_filled(rect, 10.0, p.active.gamma_multiply(0.8 * h));
            pa.rect_stroke(rect, 10.0, Stroke::new(1.0, edge.lerp_to_gamma(p.accent, 0.5 * h * (kind == Kind::Outline) as u8 as f32)), StrokeKind::Inside);
        }
        Kind::Ghost => {
            pa.rect_filled(rect, 10.0, p.active.gamma_multiply(h));
        }
    }
    let mut x = rect.center().x - (galley.size().x + icon_w) / 2.0;
    if let Some(i) = ic {
        icon(pa, i, pos2(x + 9.0, rect.center().y), 18.0, fg);
        x += icon_w;
    }
    pa.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    resp
}

/// Switch with a gradient track and a sliding knob.
pub fn toggle(ui: &mut Ui, p: &Pal, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
    let resp_c = resp.clone().on_hover_cursor(CursorIcon::PointingHand);
    if resp_c.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
    let pa = ui.painter();
    pa.rect_filled(rect, 12.0, p.border.lerp_to_gamma(p.muted, 0.35));
    if t > 0.0 {
        pa.add(violet_cyan(p, rect, 12.0, t));
    }
    let x = lerp((rect.left() + 12.0)..=(rect.right() - 12.0), t);
    pa.add(p.shadow(6, 1).as_shape(Rect::from_center_size(pos2(x, rect.center().y), vec2(18.0, 18.0)), 9.0));
    pa.circle_filled(pos2(x, rect.center().y), 9.0, Color32::WHITE);
    resp
}

/// Pill-shaped suggestion. Returns true when clicked.
pub fn chip(ui: &mut Ui, p: &Pal, text: &str) -> bool {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(14.0), p.text2);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 28.0, 34.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let h = ui.ctx().animate_value_with_time(resp.id, resp.hovered() as u8 as f32, 0.12);
    let rect = rect.translate(vec2(0.0, -h));
    let pa = ui.painter();
    pa.rect_filled(rect, 17.0, p.active.gamma_multiply(h));
    pa.rect_stroke(rect, 17.0, Stroke::new(1.0, p.border.lerp_to_gamma(p.accent, h)), StrokeKind::Inside);
    pa.galley(pos2(rect.left() + 14.0, rect.center().y - galley.size().y / 2.0), galley, p.text2);
    resp.clicked()
}

/// Gradient progress bar with a slow shimmer while `busy`.
pub fn progress(ui: &mut Ui, p: &Pal, frac: f32, busy: bool) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 10.0), Sense::hover());
    let pa = ui.painter();
    pa.rect_filled(rect, 5.0, p.border);
    let fill = Rect::from_min_size(rect.min, vec2((rect.width() * frac.clamp(0.0, 1.0)).max(10.0), rect.height()));
    pa.add(violet_cyan(p, fill, 5.0, 1.0));
    if busy {
        let t = ui.input(|i| i.time) as f32;
        let band = 60.0;
        let x = fill.left() + ((t * 0.7) % 1.0) * (fill.width() + band) - band;
        let sh = Rect::from_x_y_ranges(x.max(fill.left())..=(x + band).min(fill.right()), fill.y_range());
        if sh.width() > 1.0 {
            pa.rect_filled(sh, 5.0, Color32::from_white_alpha(40));
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
}

/// Surface with a border, soft shadow and a faint highlight on the top edge.
pub fn card<R>(ui: &mut Ui, p: &Pal, border: Color32, fill: Color32, shadow: bool, inner: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    card_m(ui, p, border, fill, shadow, 16, inner)
}

/// `card` with a chosen inner margin.
pub fn card_m<R>(ui: &mut Ui, p: &Pal, border: Color32, fill: Color32, shadow: bool, margin: i8, inner: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    let f = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(14)
        .inner_margin(Margin::same(margin))
        .shadow(if shadow { p.shadow(22, 6) } else { Shadow::NONE });
    let r = f.show(ui, inner);
    if p.dark {
        let rc = r.response.rect;
        ui.painter().line_segment([rc.left_top() + vec2(14.0, 1.0), rc.right_top() + vec2(-14.0, 1.0)], Stroke::new(1.0, Color32::from_white_alpha(16)));
    }
    r
}

/// A vertical scroll area that says there is more below: a thin always-visible bar and a fade at the bottom edge.
/// `to_bottom` jumps to the end (used by the screenshot scene that shows the last cards).
pub fn scroll_with_fade(ui: &mut Ui, p: &Pal, to_bottom: bool, add: impl FnOnce(&mut Ui)) {
    let sa = ScrollArea::vertical().auto_shrink([false, false]).scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysVisible);
    let out = sa.show(ui, |ui| {
        add(ui);
        if to_bottom {
            ui.scroll_to_cursor(Some(Align::BOTTOM));
        }
    });
    let more = out.content_size.y - out.inner_rect.height() - out.state.clamped_offset().y > 1.0;
    if more {
        let r = out.inner_rect;
        let fade = Rect::from_min_max(pos2(r.left(), r.bottom() - 40.0), r.max);
        let mut m = Mesh::default();
        for (pt, c) in [(fade.left_top(), Color32::TRANSPARENT), (fade.right_top(), Color32::TRANSPARENT), (fade.right_bottom(), p.panel), (fade.left_bottom(), p.panel)] {
            m.colored_vertex(pt, c);
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        ui.painter().with_clip_rect(r).add(Shape::mesh(m));
    }
}

/// A centred column of at most `max_w`.
pub fn centered<R>(ui: &mut Ui, max_w: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = ui.available_rect_before_wrap();
    let w = r.width().min(max_w);
    let col = Rect::from_min_max(pos2(r.center().x - w / 2.0, r.top()), pos2(r.center().x + w / 2.0, r.bottom()));
    ui.scope_builder(UiBuilder::new().max_rect(col), add).inner
}

/// The seven-bar waveform from the README banner.
pub fn logo(ui: &mut Ui, p: &Pal, size: f32, animate: bool, glow: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(size * if glow { 1.5 } else { 1.0 }, size), Sense::hover());
    let animate = animate && ui.input(|i| i.focused); // nothing moves (and nothing repaints) in a background window
    let t = if animate { ui.input(|i| i.time) as f32 } else { 0.4 };
    let pa = ui.painter();
    let c = rect.center();
    if glow {
        for i in 0..14 {
            pa.circle_filled(c, size * (0.8 - i as f32 * 0.045), p.accent.gamma_multiply(0.022 * if p.dark { 1.5 } else { 1.0 }));
        }
    }
    let base = [40.0f32, 64.0, 92.0, 120.0, 92.0, 64.0, 40.0];
    let (bw, gap) = (size * 0.1, size * 0.067);
    let total = 7.0 * bw + 6.0 * gap;
    for (i, b) in base.iter().enumerate() {
        let phase = [0.0f32, 0.25, 0.5, 0.15, 0.65, 0.4, 0.8][i];
        let k = if animate { 0.3 + 0.7 * (0.5 + 0.5 * ((t - phase) * std::f32::consts::TAU / 1.3).sin()) } else { 1.0 };
        let h = size * 0.8 * (b / 120.0) * k;
        let x = c.x - total / 2.0 + i as f32 * (bw + gap);
        pa.add(gradient(Rect::from_min_size(pos2(x, c.y - h / 2.0), vec2(bw, h)), bw / 2.0, p.accent2, p.accent, true, 1.0));
    }
    if animate {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
}

/// Three bouncing dots.
pub fn thinking_dots(ui: &mut Ui, p: &Pal) {
    let (rect, _) = ui.allocate_exact_size(vec2(60.0, 26.0), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    for i in 0..3 {
        let y = -5.0 * (t * 7.0 - i as f32 * 0.9).sin().max(0.0);
        ui.painter().circle_filled(pos2(rect.left() + 10.0 + i as f32 * 20.0, rect.center().y + y), 4.5, p.text2);
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

/// Pulsing amber dot for the pending strip.
pub fn pulse_dot(ui: &mut Ui, p: &Pal) {
    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    let k = 0.5 + 0.5 * (t * 4.5).sin();
    ui.painter().circle_filled(rect.center(), 5.0 + 3.0 * k, p.warn.gamma_multiply(0.18 * (1.0 - k) + 0.04));
    ui.painter().circle_filled(rect.center(), 4.5, p.warn.gamma_multiply(0.55 + 0.45 * k));
}

/// Small pill used for "Cancel" in the pending strip. Returns true when clicked.
pub fn pill(ui: &mut Ui, color: Color32, text: &str) -> bool {
    let galley = ui.painter().layout_no_wrap(text.to_string(), semibold(13.0), color);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 26.0, 26.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let h = ui.ctx().animate_value_with_time(resp.id, resp.hovered() as u8 as f32, 0.12);
    let pa = ui.painter();
    pa.rect_filled(rect, 13.0, color.gamma_multiply(0.22 * h));
    pa.rect_stroke(rect, 13.0, Stroke::new(1.0, color), StrokeKind::Inside);
    pa.galley(pos2(rect.left() + 13.0, rect.center().y - galley.size().y / 2.0), galley, color);
    resp.clicked()
}

// ---------- the tool rows (first run and Settings) ----------

const ROWS: &[(Icon, &str, &str, &str)] = &[
    (Icon::Power, "Power", "Turn off, restart or sleep this PC. Unsaved work may be lost.", "power"),
    (Icon::Apps, "Open apps", "Start apps already installed. It cannot install anything.", "launch_app"),
    (Icon::Globe, "Open websites", "Open a web address in your browser.", "open_url"),
    (Icon::Speaker, "Volume", "Change the speaker volume.", "volume"),
    (Icon::Clock, "Do things later", "Do any of the above at a time you pick, within 24 hours. The PC must be on.", "schedule"),
    (Icon::Info, "System info", "Check things like disk space, memory and battery. It only reads information, it never changes anything.", "system_info"),
];

fn pref_mut<'a>(p: &'a mut Prefs, key: &str) -> &'a mut crate::actions::ToolPref {
    let t = &mut p.tools;
    match key {
        "power" => &mut t.power,
        "launch_app" => &mut t.launch_app,
        "open_url" => &mut t.open_url,
        "volume" => &mut t.volume,
        "schedule" => &mut t.schedule,
        _ => &mut t.system_info,
    }
}

/// The same rows on the first-run screen and in Settings. True when something changed.
pub fn tools_ui(ui: &mut Ui, p: &Pal, prefs: &mut Prefs) -> bool {
    let mut changed = false;
    for (ic, name, line, key) in ROWS {
        let tp = pref_mut(prefs, key);
        let enabled = tp.enabled;
        let border = if enabled { p.border } else { p.border.gamma_multiply(0.6) };
        card_m(ui, p, border, p.card, p.dark, 12, |ui| {
            ui.set_width(ui.available_width());
            let narrow = ui.available_width() < 520.0;
            let controls = |ui: &mut Ui, tp: &mut crate::actions::ToolPref, changed: &mut bool| {
                let mut on = tp.enabled;
                if toggle(ui, p, &mut on).changed() {
                    tp.enabled = on;
                    *changed = true;
                }
                if *key != "schedule" {
                    ui.add_enabled_ui(tp.enabled, |ui| {
                        let label = if tp.confirm == Confirm::Ask { "Ask every time" } else { "Do it without asking" };
                        ComboBox::from_id_salt(*key).selected_text(RichText::new(label).size(14.0)).width(170.0).show_ui(ui, |ui| {
                            for (c, t) in [(Confirm::Ask, "Ask every time"), (Confirm::Allow, "Do it without asking")] {
                                if ui.selectable_label(tp.confirm == c, t).clicked() {
                                    tp.confirm = c;
                                    *changed = true;
                                }
                            }
                        });
                    });
                }
            };
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                let tint = if enabled { p.accent } else { p.muted };
                ui.painter().circle_filled(r.center(), 17.0, tint.gamma_multiply(0.18));
                icon(ui.painter(), *ic, r.center(), 19.0, if enabled { p.accent2 } else { p.muted });
                let text_w = if narrow { ui.available_width() } else { (ui.available_width() - if *key == "schedule" { 64.0 } else { 252.0 }).max(120.0) };
                ui.vertical(|ui| {
                    ui.set_width(text_w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(*name).font(semibold(15.0)).color(p.text));
                    ui.label(RichText::new(*line).size(12.5).color(p.text2));
                    if narrow {
                        ui.horizontal(|ui| controls(ui, tp, &mut changed));
                    }
                });
                if !narrow {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| controls(ui, tp, &mut changed));
                }
            });
        });
    }
    changed
}
