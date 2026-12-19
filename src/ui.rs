//! Look and feel: the "Night Flight" (dark) and "Daylight" (light) palettes, fonts, hand-drawn icons and brand mark,
//! gradients, and the few custom widgets (buttons, switch, dropdown, chips) with their hover/press/focus animations.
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
    /// Accent for thin lines, icons and links: bright on dark, deeper on light so it stays readable.
    pub accent_ink: Color32,
    /// Keyboard focus ring and hover border.
    pub focus: Color32,
    /// Text on the accent gradient (the gradient is bright in both themes).
    pub on_accent: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub muted: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub warn_bg: Color32,
    pub danger: Color32,
}

pub const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

impl Pal {
    pub fn new(dark: bool) -> Pal {
        let (accent, accent2, on_accent) = (hex(0x2da8ff), hex(0x22e0d0), hex(0x04101f));
        if dark {
            // Night Flight
            Pal {
                dark,
                bg: hex(0x060b16),
                sidebar: hex(0x0a1222),
                panel: hex(0x0e1729),
                header: hex(0x0b1427),
                border: hex(0x22314f),
                card: hex(0x131f38),
                card_border: hex(0x2e3e63),
                active: hex(0x172a4a),
                input: hex(0x0a1222),
                accent,
                accent2,
                accent_ink: accent2,
                focus: accent,
                on_accent,
                text: hex(0xe8eefb),
                text2: hex(0xb6c2de),
                muted: hex(0x8a97b8),
                ok: hex(0x34d399),
                warn: hex(0xffb020),
                warn_bg: hex(0x1d1a12),
                danger: hex(0xff6b6b),
            }
        } else {
            // Daylight
            Pal {
                dark,
                bg: hex(0xf4f8fe),
                sidebar: hex(0xe8f0fb),
                panel: hex(0xf8fbff),
                header: hex(0xffffff),
                border: hex(0xd5e0f2),
                card: hex(0xffffff),
                card_border: hex(0xb9c9e3),
                active: hex(0xdcebff),
                input: hex(0xffffff),
                accent,
                accent2,
                accent_ink: hex(0x0a7e8a),
                focus: hex(0x0b78d6),
                on_accent,
                text: hex(0x0f1b33),
                text2: hex(0x3a4966),
                muted: hex(0x566683),
                ok: hex(0x0a7f57),
                warn: hex(0x8a5200),
                warn_bg: hex(0xfff3d6),
                danger: hex(0xc42b2b),
            }
        }
    }
    fn shadow(&self, blur: u8, dy: i8) -> Shadow {
        Shadow { offset: [0, dy], blur, spread: 0, color: Color32::from_black_alpha(if self.dark { 120 } else { 30 }) }
    }
}

/// GNOME's dark style. Asking runs `gsettings`, so a thread does that and the frames only read its answer.
#[cfg(target_os = "linux")]
pub fn system_is_light() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    static LIGHT: AtomicBool = AtomicBool::new(false);
    static WATCH: std::sync::Once = std::sync::Once::new();
    let read = || crate::linux::gsetting("color-scheme").is_some_and(|v| v != "prefer-dark"); // no GNOME: dark
    WATCH.call_once(move || {
        LIGHT.store(read(), Relaxed);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(5));
                LIGHT.store(read(), Relaxed);
            }
        });
    });
    LIGHT.load(Relaxed)
}

/// Windows "app mode": true when the user prefers light apps.
#[cfg(windows)]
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

pub const WINDOW_TITLE: &str = "PC Pilot";

/// The window manager draws the title bar on Linux.
#[cfg(target_os = "linux")]
pub fn style_title_bar(_: &Pal) -> bool {
    true
}

/// Dark or light title bar (and its colour) to match the theme. Best effort: needs Windows 11 for the colours.
#[cfg(windows)]
pub fn style_title_bar(p: &Pal) -> bool {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::{HSTRING, PCWSTR};
    let bgr = |c: Color32| COLORREF(c.r() as u32 | (c.g() as u32) << 8 | (c.b() as u32) << 16);
    unsafe {
        let title = HSTRING::from(WINDOW_TITLE);
        let Ok(hwnd) = FindWindowW(PCWSTR::null(), &title) else { return false };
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
    v.selection.bg_fill = p.accent.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, p.accent_ink);
    v.text_cursor.stroke = Stroke::new(2.0, p.accent_ink);
    v.hyperlink_color = p.accent_ink;
    let r = CornerRadius::same(10);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text2);
    w.noninteractive.corner_radius = r;
    for (wv, fill, stroke) in [
        (&mut w.inactive, p.card, p.border),
        (&mut w.hovered, p.active, p.focus.gamma_multiply(0.7)),
        (&mut w.active, p.active, p.focus),
        (&mut w.open, p.active, p.focus.gamma_multiply(0.7)),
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

// ---------- pixels, test states ----------

/// Rounds a rectangle to whole physical pixels, so 1 px borders stay crisp at 125% and 150% scaling.
pub fn snap(ctx: &Context, r: Rect) -> Rect {
    let k = ctx.pixels_per_point();
    let s = |v: f32| (v * k).round() / k;
    Rect::from_min_max(pos2(s(r.min.x), s(r.min.y)), pos2(s(r.max.x), s(r.max.y)))
}

/// One physical pixel, in points.
pub fn px(ctx: &Context) -> f32 {
    1.0 / ctx.pixels_per_point()
}

/// Forces a button into a state for screenshots (`--hover yes`, `--press yes`, `--focus yes`).
#[derive(Clone, Default)]
pub struct Force {
    pub label: String,
    pub hover: bool,
    pub press: bool,
    pub focus: bool,
}

pub fn set_force(ctx: &Context, f: Option<Force>) {
    ctx.data_mut(|d| {
        d.remove::<Force>(Id::new("pcpilot_force"));
        if let Some(f) = f {
            d.insert_temp(Id::new("pcpilot_force"), f);
        }
    });
}

fn forced(ctx: &Context, label: &str) -> Force {
    ctx.data(|d| d.get_temp::<Force>(Id::new("pcpilot_force"))).filter(|f| f.label.eq_ignore_ascii_case(label)).unwrap_or_default()
}

/// Call once per frame: a focus ring shows only after Tab, not after a mouse click.
pub fn track_keyboard(ctx: &Context) {
    let (tab, click) = ctx.input(|i| (i.key_pressed(Key::Tab), i.pointer.any_pressed()));
    if tab || click {
        ctx.data_mut(|d| d.insert_temp(Id::new("pcpilot_kbd"), tab));
    }
}

fn kbd_focus(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::new("pcpilot_kbd"))).unwrap_or(false)
}

// ---------- a steady accessibility tree ----------
//
// A UI Automation client lists the tree, then asks each element about itself. When a screen changes in between
// (a card turns from "Shut down this PC?" into "Done."), the elements that left the tree answer with nothing at
// all and the client trips over them. So a widget that leaves the tree is kept there as an empty, nameless
// container: a stale reference still answers, and nothing named or clickable is left behind.

#[derive(Default)]
struct Watch {
    now: Vec<Id>,
    prev: Vec<Id>,
    ghosts: Vec<Id>,
}

fn watch_mem(ctx: &Context) -> Arc<std::sync::Mutex<Watch>> {
    let key = Id::new("pcpilot_watch");
    if let Some(w) = ctx.data(|d| d.get_temp::<Arc<std::sync::Mutex<Watch>>>(key)) {
        return w;
    }
    let w = Arc::new(std::sync::Mutex::new(Watch::default()));
    ctx.data_mut(|d| d.insert_temp(key, w.clone()));
    w
}

/// Remember that this widget has a node in the accessibility tree this frame.
pub fn watch(resp: &Response) {
    watch_mem(&resp.ctx).lock().unwrap_or_else(|e| e.into_inner()).now.push(resp.id);
}

/// A label that is watched, so it is kept as a ghost when its text goes away.
pub fn label(ui: &mut Ui, text: impl Into<WidgetText>) -> Response {
    let r = ui.label(text);
    watch(&r);
    r
}

/// Call once at the end of every frame.
pub fn end_frame(ctx: &Context) {
    let mem = watch_mem(ctx);
    let mut w = mem.lock().unwrap_or_else(|e| e.into_inner());
    w.now.sort_by_key(|i| i.value());
    w.now.dedup();
    let now = std::mem::take(&mut w.now);
    let gone: Vec<Id> = w.prev.iter().filter(|i| now.binary_search_by_key(&i.value(), |n| n.value()).is_err()).copied().collect();
    for g in gone {
        if !w.ghosts.contains(&g) {
            w.ghosts.push(g);
        }
    }
    w.ghosts.retain(|g| now.binary_search_by_key(&g.value(), |n| n.value()).is_err());
    let extra = w.ghosts.len().saturating_sub(400);
    w.ghosts.drain(..extra);
    for g in &w.ghosts {
        ctx.accesskit_node_builder(*g, |b| b.set_role(Role::GenericContainer));
    }
    w.prev = now;
}

/// Animated hover (ease-out, 150 ms), press (80 ms) and focus (120 ms) of one widget.
struct St {
    h: f32,
    pr: f32,
    fr: f32,
}

fn states(ctx: &Context, resp: &Response, label: &str, enabled: bool) -> St {
    watch(resp);
    let f = forced(ctx, label);
    let hovered = enabled && (resp.hovered() || f.hover);
    let pressed = enabled && (resp.is_pointer_button_down_on() || f.press);
    let focus = enabled && ((resp.has_focus() && kbd_focus(ctx)) || f.focus);
    let h = ctx.animate_value_with_time(resp.id.with("h"), hovered as u8 as f32, 0.15);
    St {
        h: 1.0 - (1.0 - h) * (1.0 - h),
        pr: ctx.animate_value_with_time(resp.id.with("p"), pressed as u8 as f32, 0.08),
        fr: ctx.animate_value_with_time(resp.id.with("f"), focus as u8 as f32, 0.12),
    }
}

/// The painted rectangle: 1 px lift on hover, a 3% shrink while pressed, snapped to physical pixels.
fn lifted(ctx: &Context, base: Rect, st: &St) -> Rect {
    snap(ctx, Rect::from_center_size(base.center() + vec2(0.0, -st.h), base.size() * (1.0 - 0.03 * st.pr)))
}

fn focus_ring(pa: &Painter, p: &Pal, r: Rect, radius: f32, st: &St) {
    if st.fr > 0.01 {
        pa.rect_stroke(r.expand(2.0), radius + 2.0, Stroke::new(2.0, p.focus.gamma_multiply(st.fr)), StrokeKind::Middle);
    }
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

/// A rounded rectangle filled with a gradient (horizontal, or vertical when `vertical`), with a soft edge `feather` wide.
pub fn gradient_f(rect: Rect, r: f32, c1: Color32, c2: Color32, vertical: bool, opacity: f32, feather: f32) -> Shape {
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
        m.colored_vertex(*p + *nrm * feather, Color32::TRANSPARENT);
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

pub fn gradient(rect: Rect, r: f32, c1: Color32, c2: Color32, vertical: bool, opacity: f32) -> Shape {
    gradient_f(rect, r, c1, c2, vertical, opacity, 1.0)
}

/// The sky-blue to teal accent gradient.
pub fn accent_fill(p: &Pal, rect: Rect, r: f32, opacity: f32) -> Shape {
    gradient(rect, r, p.accent, p.accent2, false, opacity)
}

// ---------- icons ----------

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Power,
    Apps,
    Close,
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
    Mic,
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
        Icon::Close => {
            painter.circle_stroke(pt(12.0, 12.0), 9.0 * s, stroke);
            line(&[(8.5, 8.5), (15.5, 15.5)]);
            line(&[(15.5, 8.5), (8.5, 15.5)]);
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
        Icon::Mic => {
            painter.rect_stroke(Rect::from_min_max(pt(9.0, 3.0), pt(15.0, 14.5)), CornerRadius::same((3.0 * s).round().clamp(1.0, 255.0) as u8), stroke, StrokeKind::Middle);
            arc(12.0, 11.0, 6.5, 0.0, 180.0);
            line(&[(12.0, 17.5), (12.0, 21.0)]);
            line(&[(8.5, 21.0), (15.5, 21.0)]);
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

/// What a screen reader (and the UI Automation test) calls an icon-only button.
fn icon_name(i: Icon) -> &'static str {
    match i {
        Icon::Menu => "Menu",
        Icon::Back => "Back",
        Icon::Plus => "New chat",
        Icon::Send => "Send",
        Icon::Gear => "Settings",
        Icon::Trash => "Delete",
        Icon::Mic => "Speak",
        _ => "Button",
    }
}

/// Buttons. 40 px tall, radius 10, a crisp one-physical-pixel border. Primary: accent gradient with a lighter border
/// and a top highlight. Outline: transparent with a neutral border that turns accent on hover. Danger: red border.
/// Hover brightens, grows a glow and lifts 1 px; press shrinks to 97% and darkens; Tab focus draws a 2 px ring.
pub fn button(ui: &mut Ui, p: &Pal, label: &str, kind: Kind, ic: Option<Icon>) -> Response {
    button_w(ui, p, label, kind, ic, None)
}

/// `button`, optionally stretched to a given width.
pub fn button_w(ui: &mut Ui, p: &Pal, label: &str, kind: Kind, ic: Option<Icon>, width: Option<f32>) -> Response {
    let ctx = ui.ctx().clone();
    let galley = ui.painter().layout_no_wrap(label.to_string(), semibold(15.0), Color32::WHITE);
    let icon_w = if ic.is_some() { 24.0 } else { 0.0 };
    let size = vec2(width.unwrap_or_else(|| (galley.size().x + icon_w + 36.0).max(64.0)), 40.0);
    let (base, resp) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    let resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    let st = states(&ctx, &resp, label, enabled);
    let name = if label.is_empty() { ic.map_or("Button", icon_name) } else { label };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let r = lifted(&ctx, base, &st);
    let (px, rad) = (px(&ctx), 10.0);
    let pa = ui.painter();
    focus_ring(pa, p, r, rad, &st);
    let fg = match kind {
        Kind::Primary => p.on_accent,
        Kind::Danger => p.danger,
        _ => p.text2.lerp_to_gamma(p.text, st.h),
    };
    match kind {
        Kind::Primary => {
            let glow = if p.dark { 0.12 + 0.38 * st.h } else { 0.10 + 0.25 * st.h };
            pa.add(Shadow { offset: [0, 3], blur: (8.0 + 10.0 * st.h) as u8, spread: 0, color: p.accent.gamma_multiply(glow) }.as_shape(r, rad));
            let tune = |c: Color32| c.lerp_to_gamma(Color32::WHITE, 0.12 * st.h).lerp_to_gamma(Color32::BLACK, 0.16 * st.pr);
            let (c1, c2) = (tune(p.accent), tune(p.accent2));
            // the border is the lighter hue of the same gradient; the fill sits inside it
            pa.rect_stroke(r, rad, Stroke::new(px, c1.lerp_to_gamma(Color32::WHITE, 0.45)), StrokeKind::Inside);
            pa.add(gradient_f(r.shrink(px), rad - px, c1, c2, false, 1.0, px));
            pa.line_segment([pos2(r.left() + rad, r.top() + px * 1.5), pos2(r.right() - rad, r.top() + px * 1.5)], Stroke::new(px, Color32::from_white_alpha(80)));
        }
        Kind::Outline | Kind::Danger => {
            let danger = kind == Kind::Danger;
            let tint = if danger { p.danger } else { p.active };
            pa.rect_filled(r, rad, tint.gamma_multiply(if danger { 0.16 * st.h } else { 0.6 * st.h }));
            pa.rect_filled(r, rad, Color32::from_black_alpha((50.0 * st.pr) as u8));
            let edge = if danger { p.danger.gamma_multiply(0.7 + 0.3 * st.h) } else { p.card_border.lerp_to_gamma(p.focus, st.h) };
            pa.rect_stroke(r, rad, Stroke::new(px, edge), StrokeKind::Inside);
        }
        Kind::Ghost => {
            pa.rect_filled(r, rad, p.active.gamma_multiply(st.h));
            pa.rect_filled(r, rad, Color32::from_black_alpha((40.0 * st.pr) as u8));
        }
    }
    let mut x = r.center().x - (galley.size().x + icon_w) / 2.0;
    if let Some(i) = ic {
        icon(pa, i, pos2(x + 9.0, r.center().y), 18.0, fg);
        x += icon_w;
    }
    pa.galley_with_override_text_color(pos2(x, r.center().y - galley.size().y / 2.0), galley, fg);
    resp
}

/// Switch with a gradient track and a sliding knob.
pub fn toggle(ui: &mut Ui, p: &Pal, on: &mut bool, name: &str) -> Response {
    let ctx = ui.ctx().clone();
    let (rect, mut resp) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
    let enabled = ui.is_enabled();
    let resp_c = resp.clone().on_hover_cursor(CursorIcon::PointingHand);
    if resp_c.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let st = states(&ctx, &resp, "", enabled);
    let value = *on;
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, value, name));
    let t = ctx.animate_bool_with_time(resp.id, *on, 0.16);
    let rect = snap(&ctx, rect);
    let pa = ui.painter();
    focus_ring(pa, p, rect, 12.0, &st);
    pa.rect_filled(rect, 12.0, p.border.lerp_to_gamma(p.muted, 0.35 + 0.2 * st.h));
    if t > 0.0 {
        pa.add(accent_fill(p, rect, 12.0, t));
    }
    let x = lerp((rect.left() + 12.0)..=(rect.right() - 12.0), t);
    let kr = 9.0 + 0.6 * st.h;
    pa.add(p.shadow(6, 1).as_shape(Rect::from_center_size(pos2(x, rect.center().y), vec2(2.0 * kr, 2.0 * kr)), kr));
    pa.circle_filled(pos2(x, rect.center().y), kr, if t > 0.5 { p.on_accent.lerp_to_gamma(Color32::WHITE, 0.92) } else { Color32::WHITE });
    resp
}

/// Pill-shaped suggestion. Returns true when clicked.
pub fn chip(ui: &mut Ui, p: &Pal, text: &str) -> bool {
    let ctx = ui.ctx().clone();
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(14.0), Color32::WHITE);
    let (base, resp) = ui.allocate_exact_size(vec2(galley.size().x + 28.0, 34.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let st = states(&ctx, &resp, text, true);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    let r = lifted(&ctx, base, &st);
    let pa = ui.painter();
    focus_ring(pa, p, r, 17.0, &st);
    pa.rect_filled(r, 17.0, p.active.gamma_multiply(0.7 * st.h));
    pa.rect_filled(r, 17.0, Color32::from_black_alpha((50.0 * st.pr) as u8));
    pa.rect_stroke(r, 17.0, Stroke::new(px(&ctx), p.card_border.lerp_to_gamma(p.focus, st.h)), StrokeKind::Inside);
    pa.galley_with_override_text_color(pos2(r.left() + 14.0, r.center().y - galley.size().y / 2.0), galley, p.text2.lerp_to_gamma(p.text, st.h));
    resp.clicked()
}

/// Small pill, in `color` (the amber "Cancel" in the pending strip). Returns true when clicked.
pub fn pill(ui: &mut Ui, color: Color32, text: &str) -> bool {
    let ctx = ui.ctx().clone();
    let galley = ui.painter().layout_no_wrap(text.to_string(), semibold(13.0), color);
    let (base, resp) = ui.allocate_exact_size(vec2(galley.size().x + 26.0, 26.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let st = states(&ctx, &resp, text, true);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    let r = lifted(&ctx, base, &st);
    let pa = ui.painter();
    pa.rect_filled(r, 13.0, color.gamma_multiply(0.10 + 0.20 * st.h));
    pa.rect_filled(r, 13.0, Color32::from_black_alpha((50.0 * st.pr) as u8));
    pa.rect_stroke(r, 13.0, Stroke::new(px(&ctx), color), StrokeKind::Inside);
    pa.galley_with_override_text_color(pos2(r.left() + 13.0, r.center().y - galley.size().y / 2.0), galley, color);
    resp.clicked()
}

/// A dropdown whose arrow turns when it opens. Returns the index that was picked, if any.
pub fn dropdown(ui: &mut Ui, p: &Pal, salt: &str, name: &str, items: &[&str], selected: usize) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let (base, resp) = ui.allocate_exact_size(vec2(180.0, 36.0), Sense::click());
    let enabled = ui.is_enabled();
    let resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    let pid = ui.make_persistent_id(("dropdown", salt));
    let open = Popup::is_id_open(&ctx, pid);
    let st = states(&ctx, &resp, "", enabled && !open);
    resp.widget_info(|| WidgetInfo::labeled(Role::ComboBox, enabled, name));
    let turn = ctx.animate_bool_with_time(resp.id.with("open"), open, 0.16);
    let r = snap(&ctx, base);
    let pa = ui.painter();
    focus_ring(pa, p, r, 10.0, &st);
    pa.rect_filled(r, 10.0, p.input.lerp_to_gamma(p.active, 0.6 * st.h.max(turn)));
    let edge = p.card_border.lerp_to_gamma(p.focus, st.h.max(turn));
    pa.rect_stroke(r, 10.0, Stroke::new(px(&ctx), edge), StrokeKind::Inside);
    pa.text(pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, items.get(selected).copied().unwrap_or(""), FontId::proportional(14.0), p.text);
    // the chevron points down, and turns up while the menu is open
    let c = pos2(r.right() - 18.0, r.center().y);
    let a = turn * std::f32::consts::PI;
    let rot = |x: f32, y: f32| c + vec2(x * a.cos() - y * a.sin(), x * a.sin() + y * a.cos());
    pa.add(Shape::line(vec![rot(-4.5, -2.0), rot(0.0, 2.5), rot(4.5, -2.0)], Stroke::new(1.8, p.text2)));
    let mut picked = None;
    // roomy and soft: a rounded card a little wider than the button, lined up with its right edge, with a gap under it
    let frame = Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.card_border.lerp_to_gamma(p.focus, 0.3))).corner_radius(12).inner_margin(Margin::same(6)).shadow(p.shadow(26, 8));
    Popup::menu(&resp).id(pid).align(RectAlign::BOTTOM_END).gap(6.0).frame(frame).width(216.0).show(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 3.0);
        for (i, it) in items.iter().enumerate() {
            if menu_row(ui, p, it, i == selected) {
                picked = Some(i);
            }
        }
    });
    picked
}

/// One choice in a dropdown's menu: a tall rounded row, a soft highlight under the pointer, and a tick on the one in use.
fn menu_row(ui: &mut Ui, p: &Pal, text: &str, selected: bool) -> bool {
    let ctx = ui.ctx().clone();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let st = states(&ctx, &resp, text, true);
    resp.widget_info(|| WidgetInfo::selected(Role::MenuItem, true, selected, text));
    let r = snap(&ctx, r);
    let pa = ui.painter();
    if selected {
        pa.rect_filled(r, 9.0, p.accent.gamma_multiply(0.16));
    }
    pa.rect_filled(r, 9.0, p.active.gamma_multiply(st.h * if selected { 0.4 } else { 0.9 }));
    pa.rect_filled(r, 9.0, Color32::from_black_alpha((50.0 * st.pr) as u8));
    if st.fr > 0.0 {
        pa.rect_stroke(r, 9.0, Stroke::new(2.0, p.focus.gamma_multiply(st.fr)), StrokeKind::Inside);
    }
    let (color, font) = if selected { (p.accent2, semibold(15.0)) } else { (p.text2.lerp_to_gamma(p.text, st.h), FontId::proportional(15.0)) };
    pa.text(pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, text, font, color);
    if selected {
        let c = pos2(r.right() - 20.0, r.center().y);
        pa.add(Shape::line(vec![c + vec2(-5.0, 0.5), c + vec2(-1.5, 4.0), c + vec2(5.5, -3.5)], Stroke::new(2.0, p.accent2)));
    }
    resp.clicked()
}

/// Gradient progress bar with a slow shimmer while `busy`.
pub fn progress(ui: &mut Ui, p: &Pal, frac: f32, busy: bool) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 10.0), Sense::hover());
    let pa = ui.painter();
    pa.rect_filled(rect, 5.0, p.border);
    let fill = Rect::from_min_size(rect.min, vec2((rect.width() * frac.clamp(0.0, 1.0)).max(10.0), rect.height()));
    pa.add(accent_fill(p, fill, 5.0, 1.0));
    if busy {
        let t = ui.input(|i| i.time) as f32;
        let band = 60.0;
        let x = fill.left() + ((t * 0.7) % 1.0) * (fill.width() + band) - band;
        let sh = Rect::from_x_y_ranges(x.max(fill.left())..=(x + band).min(fill.right()), fill.y_range());
        if sh.width() > 1.0 {
            pa.rect_filled(sh, 5.0, Color32::from_white_alpha(46));
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
}

/// Surface with a border, soft shadow and a thin accent hairline along the top edge.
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
    // cockpit hairline: accent at the left, fading out to the right
    let rc = r.response.rect;
    let y = rc.top() + 1.0;
    let (x0, x1) = (rc.left() + 16.0, (rc.right() - 16.0).max(rc.left() + 20.0));
    let a = if p.dark { 0.55 } else { 0.35 };
    let mut m = Mesh::default();
    for (pt, c) in [(pos2(x0, y), p.accent.gamma_multiply(a)), (pos2(x1, y), Color32::TRANSPARENT), (pos2(x1, y + 1.0), Color32::TRANSPARENT), (pos2(x0, y + 1.0), p.accent.gamma_multiply(a))] {
        m.colored_vertex(pt, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(m));
    r
}

/// A chat message bubble: the surface and border of a card, with no accent hairline. (The hairline is for large cards;
/// on a one-line bubble it showed up as a stray short line in the corner.)
pub fn bubble<R>(ui: &mut Ui, p: &Pal, inner: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(14).inner_margin(Margin::same(16)).show(ui, inner)
}

/// The coloured card of a troubleshooting answer: a verdict pill, one row per measured fact (status dot, value and bar in
/// the status colour, a plain-words note) and what to try. The colour is never the only signal: every row also reads
/// "Needs attention" or "Worth a look" to a screen reader, and the pill says it in words.
pub fn report_card(ui: &mut Ui, p: &Pal, r: &crate::report::Report, grow: f32) {
    use crate::report::Level;
    let tint = |l: Level| match l {
        Level::Good => p.ok,
        Level::Watch => p.warn,
        Level::Bad => p.danger,
    };
    let w = ui.available_width().max(300.0);
    let (head, hr) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    hr.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {}", r.title, r.level.word())));
    {
        let pa = ui.painter();
        pa.text(head.left_center(), Align2::LEFT_CENTER, &r.title, semibold(13.0), p.muted);
        let c = tint(r.level);
        let g = pa.layout_no_wrap(r.level.word().to_string(), semibold(12.5), c);
        let pill = Rect::from_min_size(pos2(head.right() - g.size().x - 24.0, head.center().y - g.size().y / 2.0 - 4.0), g.size() + vec2(24.0, 8.0));
        pa.rect_filled(pill, pill.height() / 2.0, c.gamma_multiply(0.16));
        pa.circle_filled(pos2(pill.left() + 11.0, pill.center().y), 3.5, c);
        pa.galley(pos2(pill.left() + 19.0, pill.top() + 4.0), g, c);
    }
    let n = r.findings.len() as f32;
    for (i, f) in r.findings.iter().enumerate() {
        let note = (!f.note.is_empty()).then(|| ui.painter().layout(f.note.clone(), FontId::proportional(12.5), p.muted, w - 18.0));
        let h = 26.0 + if f.fraction.is_some() { 15.0 } else { 0.0 } + note.as_ref().map_or(0.0, |g| g.size().y + 2.0) + 10.0;
        let (rect, rr) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        rr.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {}. {}. {}", f.label, f.value, f.level.word_for_row(), f.note)));
        let pa = ui.painter();
        let c = tint(f.level);
        pa.circle_filled(rect.left_top() + vec2(5.0, 12.0), 4.5, c);
        pa.text(rect.left_top() + vec2(18.0, 3.0), Align2::LEFT_TOP, &f.label, FontId::proportional(14.0), p.text);
        pa.text(rect.right_top() + vec2(0.0, 3.0), Align2::RIGHT_TOP, &f.value, semibold(14.0), c);
        let mut y = 26.0;
        if let Some(fr) = f.fraction {
            let bar = Rect::from_min_size(rect.left_top() + vec2(18.0, y), vec2(w - 18.0, 7.0));
            pa.rect_filled(bar, 3.5, p.border);
            // the bars grow in one after another, like the memory bars
            let each = ((grow * (n + 1.5) - i as f32) / 1.5).clamp(0.0, 1.0);
            let each = 1.0 - (1.0 - each).powi(3);
            let len = (bar.width() * fr.max(0.02)).max(7.0) * each;
            if len > 0.5 {
                pa.rect_filled(Rect::from_min_size(bar.min, vec2(len, 7.0)), 3.5, c.gamma_multiply((len / 7.0).clamp(0.0, 1.0)));
            }
            y += 15.0;
        }
        if let Some(g) = note {
            pa.galley(rect.left_top() + vec2(18.0, y + 2.0), g, p.muted);
        }
    }
    if !r.tips.is_empty() {
        ui.add_space(4.0);
        label_caps(ui, "What to try", p);
        for t in &r.tips {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (d, _) = ui.allocate_exact_size(vec2(10.0, 20.0), Sense::hover());
                ui.painter().circle_filled(d.center(), 3.0, p.accent_ink);
                label(ui, second(t, p));
            });
        }
    }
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

// ---------- the PC Pilot mark ----------

/// The brand mark: a monitor with pilot wings, dark on the accent-gradient tile. res/make_icon.py draws the same
/// shapes for the exe, window and tray icons; keep the two in step.
pub fn mark(pa: &Painter, rect: Rect, p: &Pal, opacity: f32) {
    pa.add(gradient(rect, rect.width() * 0.26, p.accent, p.accent2, false, opacity));
    let w = rect.width();
    let u = |x: f32, y: f32| pos2(rect.left() + x * w, rect.top() + y * rect.height());
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(u(x0, y0), u(x1, y1));
    let ink = p.on_accent.gamma_multiply(opacity);
    let tri = |pts: [(f32, f32); 3]| pa.add(Shape::convex_polygon(pts.iter().map(|(x, y)| u(*x, *y)).collect(), ink, Stroke::NONE));
    // three swept feathers on each side
    for q in [
        [(0.31, 0.335), (0.06, 0.255), (0.13, 0.335), (0.31, 0.405)],
        [(0.31, 0.43), (0.10, 0.375), (0.17, 0.445), (0.31, 0.50)],
        [(0.31, 0.52), (0.15, 0.495), (0.21, 0.555), (0.31, 0.585)],
    ] {
        for mirror in [false, true] {
            let pts = q.iter().map(|(x, y)| u(if mirror { 1.0 - x } else { *x }, *y)).collect();
            pa.add(Shape::convex_polygon(pts, ink, Stroke::NONE));
        }
    }
    pa.rect_filled(r(0.31, 0.29, 0.69, 0.62), 0.06 * w, ink);
    pa.rect_filled(r(0.455, 0.60, 0.545, 0.71), 0.0, ink);
    pa.rect_filled(r(0.36, 0.69, 0.64, 0.755), 0.03 * w, ink);
    // the screen shows the tile through the monitor, with a heading arrow on it
    let at = |x: f32| p.accent.lerp_to_gamma(p.accent2, x);
    pa.add(gradient(r(0.355, 0.335, 0.645, 0.575), 0.035 * w, at(0.355), at(0.645), false, opacity));
    tri([(0.50, 0.375), (0.575, 0.535), (0.50, 0.50)]);
    tri([(0.50, 0.375), (0.50, 0.50), (0.425, 0.535)]);
}

/// The mark at `size`. With `glow` (the empty state) a faint horizon and a radar sweep turn behind it, but only
/// while the window has focus, so nothing repaints in the background.
pub fn logo(ui: &mut Ui, p: &Pal, size: f32, animate: bool, glow: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(size * if glow { 2.2 } else { 1.0 }, size), Sense::hover());
    let live = animate && ui.input(|i| i.focused);
    let t = if live { ui.input(|i| i.time) as f32 } else { 0.7 };
    let c = rect.center();
    if glow {
        let pa = ui.painter();
        let radius = size * 1.25;
        for k in 1..=3 {
            pa.circle_stroke(c, radius * k as f32 / 3.0, Stroke::new(1.0, p.accent.gamma_multiply(if p.dark { 0.10 } else { 0.18 })));
        }
        pa.line_segment([c - vec2(radius * 1.5, 0.0), c + vec2(radius * 1.5, 0.0)], Stroke::new(1.0, p.accent.gamma_multiply(if p.dark { 0.10 } else { 0.18 })));
        let (steps, span, a0) = (28, 1.2f32, t * 0.9);
        let mut m = Mesh::default();
        m.colored_vertex(c, Color32::TRANSPARENT);
        for i in 0..=steps {
            let f = i as f32 / steps as f32;
            let a = a0 - span * f;
            let alpha = (if p.dark { 0.22 } else { 0.30 }) * (1.0 - f).powf(1.6);
            m.colored_vertex(c + vec2(a.cos(), a.sin()) * radius, p.accent.gamma_multiply(alpha));
        }
        for i in 0..steps as u32 {
            m.add_triangle(0, 1 + i, 2 + i);
        }
        pa.add(Shape::mesh(m));
    }
    mark(ui.painter(), Rect::from_center_size(c, vec2(size, size)), p, 1.0);
    if live {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
}

/// Three dots in the accent gradient with a pulse running through them. No outline: it is just the dots.
pub fn thinking_dots(ui: &mut Ui, p: &Pal) {
    let (rect, _) = ui.allocate_exact_size(vec2(60.0, 26.0), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    for i in 0..3 {
        let k = (t * 4.2 - i as f32 * 0.7).sin() * 0.5 + 0.5; // 0..1, travels from the first dot to the last
        let col = p.accent.lerp_to_gamma(p.accent_ink, i as f32 / 2.0);
        ui.painter().circle_filled(pos2(rect.left() + 10.0 + i as f32 * 20.0, rect.center().y - 3.5 * k), 3.6 + 1.8 * k, col.gamma_multiply(0.4 + 0.6 * k));
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

// ---------- background motion ----------

/// GNOME's "animations" switch. When it is off, nothing here moves by itself.
#[cfg(target_os = "linux")]
pub fn motion_ok() -> bool {
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OK.get_or_init(|| crate::linux::gsetting("enable-animations").is_none_or(|v| v != "false"))
}

/// Windows' own "Show animations in Windows" switch. When it is off, nothing here moves by itself.
#[cfg(windows)]
pub fn motion_ok() -> bool {
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OK.get_or_init(|| {
        use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
        let mut on = windows::core::BOOL(1);
        let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
        read.is_err() || on.as_bool()
    })
}

/// A soft round glow: bright in the middle, fading to nothing at the edge (a mesh, so it costs a few hundred triangles).
pub fn glow(pa: &Painter, c: Pos2, r: f32, col: Color32) {
    const N: u32 = 28;
    let mut m = Mesh::default();
    m.colored_vertex(c, col);
    for (f, a) in [(0.35f32, 0.62f32), (0.65, 0.22), (1.0, 0.0)] {
        for i in 0..N {
            let ang = i as f32 / N as f32 * std::f32::consts::TAU;
            m.colored_vertex(c + vec2(ang.cos(), ang.sin()) * r * f, col.gamma_multiply(a));
        }
    }
    for i in 0..N {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % N);
    }
    for ring in 0..2 {
        let (a, b) = (1 + ring * N, 1 + (ring + 1) * N);
        for i in 0..N {
            let j = (i + 1) % N;
            m.add_triangle(a + i, b + i, b + j);
            m.add_triangle(a + i, b + j, a + j);
        }
    }
    pa.add(Shape::mesh(m));
}

fn hash01(x: f32) -> f32 {
    (x.sin() * 43758.547).fract().abs()
}

/// Slow ambient light behind the chat and the sidebar: three soft glows drifting in the brand colours, and a few specks
/// rising like a climb out of the clouds. It only moves while the window is in front (and Windows animations are on);
/// otherwise it stands still, so nothing repaints in the background. `still` is for screenshots.
pub fn ambient(ui: &Ui, rect: Rect, p: &Pal, seed: f32, dots: usize, still: bool) {
    let live = !still && motion_ok() && ui.input(|i| i.focused);
    let time = if live { ui.input(|i| i.time) } else { 24.0 };
    let t = time as f32;
    let pa = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let (w, h) = (rect.width(), rect.height());
    let r = (0.42 * (w + h) / 2.0).clamp(150.0, 420.0);
    let a = if p.dark { 0.12 } else { 0.14 };
    for (k, col) in [p.accent, p.accent2, p.accent].into_iter().enumerate() {
        let ph = seed + k as f32 * 2.1;
        let (u, v) = (0.5 + 0.42 * (t * 0.071 + ph).sin(), 0.5 + 0.42 * (t * 0.053 + ph * 1.7).cos());
        glow(&pa, pos2(rect.left() + u * w, rect.top() + v * h), r, col.gamma_multiply(a));
    }
    for i in 0..dots {
        let f = i as f32;
        let (h1, h2, h3) = (hash01(f * 1.7 + seed), hash01(f * 3.1 + seed + 9.0), hash01(f * 5.3 + seed + 3.0));
        let rise = ((time * (0.010 + 0.018 * h2 as f64)) + h1 as f64).fract() as f32; // 0 at the bottom, 1 at the top
        let x = rect.left() + h3 * w + 9.0 * (t * 0.6 + f).sin();
        let col = if i % 2 == 0 { p.accent } else { p.accent_ink };
        pa.circle_filled(pos2(x, rect.bottom() - rise * h), 0.9 + 1.7 * h2, col.gamma_multiply((rise * std::f32::consts::PI).sin() * if p.dark { 0.55 } else { 0.5 }));
    }
    if live {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
}

/// Body text written out from left to right: `k` (0 to 1) is how much of it shows. The line breaks are those of the
/// finished text, so nothing jumps while it is written; a small glowing dot marks the place being written.
pub fn typed(ui: &mut Ui, p: &Pal, text: &str, k: f32) -> Response {
    if k >= 1.0 {
        return label(ui, body(text, p));
    }
    let g = ui.painter().layout(text.to_owned(), FontId::proportional(15.0), p.text, ui.available_width());
    let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, text.to_owned())); // screen readers get all of it at once
    let total: usize = g.rows.iter().map(|r| r.glyphs.len()).sum();
    let mut left = (k * total as f32) as usize;
    let (mut full, mut part, mut dot) = (None::<Rect>, None::<Rect>, None::<Pos2>);
    for row in &g.rows {
        let (top, n) = (rect.top() + row.pos.y, row.glyphs.len());
        let band = |x: f32| Rect::from_min_max(pos2(rect.left(), top - 2.0), pos2(rect.left() + x, top + row.size.y + 2.0));
        if left >= n {
            full = Some(full.map_or(band(rect.width() + 4.0), |f| f.union(band(rect.width() + 4.0))));
            left -= n;
        } else {
            let x = if left == 0 { 0.0 } else { row.glyphs[left].pos.x };
            part = Some(band(x));
            dot = Some(pos2(rect.left() + x, top + row.size.y * 0.5));
            break;
        }
    }
    let pa = ui.painter().clone();
    for clip in [full, part].into_iter().flatten() {
        pa.with_clip_rect(clip.intersect(ui.clip_rect())).galley(rect.min, g.clone(), p.text);
    }
    if let Some(d) = dot {
        glow(&pa, d, 9.0, p.accent2.gamma_multiply(0.55));
        pa.circle_filled(d, 2.2, p.accent2);
    }
    resp
}

/// A Settings row with one switch: the floating button, and starting at sign-in. True when the switch was changed.
pub fn switch_row(ui: &mut Ui, p: &Pal, on: &mut bool, title: &str, line: &str) -> bool {
    let mut changed = false;
    card_m(ui, p, if *on { p.border } else { p.border.gamma_multiply(0.6) }, p.card, p.dark, 12, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 17.0, p.accent.gamma_multiply(0.18));
            mark(ui.painter(), Rect::from_center_size(r.center(), vec2(22.0, 22.0)), p, if *on { 1.0 } else { 0.45 });
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 70.0).max(120.0));
                ui.spacing_mut().item_spacing.y = 2.0;
                label(ui, RichText::new(title).font(semibold(15.0)).color(p.text));
                label(ui, RichText::new(line).size(12.5).color(p.text2));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                changed = toggle(ui, p, on, title).changed();
            });
        });
    });
    changed
}

/// The "Talk to PC Pilot" row in Settings. True when the switch was changed.
pub fn voice_row(ui: &mut Ui, p: &Pal, on: &mut bool) -> bool {
    let mut changed = false;
    card_m(ui, p, if *on { p.border } else { p.border.gamma_multiply(0.6) }, p.card, p.dark, 12, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 17.0, p.accent.gamma_multiply(0.18));
            icon(ui.painter(), Icon::Mic, r.center(), 20.0, if *on { p.accent2 } else { p.muted });
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 70.0).max(120.0));
                ui.spacing_mut().item_spacing.y = 2.0;
                label(ui, RichText::new("Talk to PC Pilot").font(semibold(15.0)).color(p.text));
                label(ui, RichText::new("Adds a microphone button to the chat. The microphone is on only while you are talking to it. Nothing is recorded, and what it hears is written in the chat like anything you type.").size(12.5).color(p.text2));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                changed = toggle(ui, p, on, "Talk to PC Pilot").changed();
            });
        });
    });
    changed
}

/// The listening light: a disc with the microphone on it and a ring that swells with how loud it is.
pub fn listening_orb(pa: &Painter, p: &Pal, c: Pos2, level: f32, t: f32) {
    let k = (level * 6.0).clamp(0.0, 1.0);
    let breathe = 0.5 + 0.5 * (t * 3.0).sin();
    pa.circle_filled(c, 19.0 + 9.0 * k, p.accent.gamma_multiply(0.10 + 0.18 * k));
    pa.circle_stroke(c, 19.0 + 4.0 * breathe + 6.0 * k, Stroke::new(1.5, p.accent2.gamma_multiply(0.35 + 0.4 * k)));
    pa.add(gradient(Rect::from_center_size(c, vec2(34.0, 34.0)), 17.0, p.accent, p.accent2, false, 1.0));
    icon(pa, Icon::Mic, c, 20.0, p.on_accent);
}

/// Pulsing amber dot for the pending strip.
pub fn pulse_dot(ui: &mut Ui, p: &Pal) {
    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    let k = 0.5 + 0.5 * (t * 4.5).sin();
    ui.painter().circle_filled(rect.center(), 5.0 + 3.0 * k, p.warn.gamma_multiply(0.18 * (1.0 - k) + 0.04));
    ui.painter().circle_filled(rect.center(), 4.5, p.warn.gamma_multiply(0.55 + 0.45 * k));
}

/// A small status LED: green ready, amber working or pending, red error.
pub fn led(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 7.0, color.gamma_multiply(0.18));
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

// ---------- the tool rows (first run and Settings) ----------

const ROWS: &[(Icon, &str, &str, &str)] = &[
    (Icon::Power, "Power", "Turn off, restart or sleep this PC. Unsaved work may be lost.", "power"),
    (Icon::Apps, "Open apps", "Start apps already installed. It cannot install anything.", "launch_app"),
    (Icon::Close, "Close apps", "Stop a running app by name. It always asks first, and unsaved work in that app is lost.", "close_app"),
    (Icon::Globe, "Open websites", "Open a web address in your browser.", "open_url"),
    (Icon::Speaker, "Volume", "Change the speaker volume.", "volume"),
    (Icon::Clock, "Do things later", "Do any of the above at a time you pick, within 24 hours. The PC must be on.", "schedule"),
    (Icon::Info, "System info", "Check things like disk space, memory, battery and your internet connection. It only reads information, it never changes anything. Connection checks send a few small test pings.", "system_info"),
];

fn pref_mut<'a>(p: &'a mut Prefs, key: &str) -> &'a mut crate::actions::ToolPref {
    let t = &mut p.tools;
    match key {
        "power" => &mut t.power,
        "launch_app" => &mut t.launch_app,
        "close_app" => &mut t.close_app,
        "open_url" => &mut t.open_url,
        "volume" => &mut t.volume,
        "schedule" => &mut t.schedule,
        _ => &mut t.system_info,
    }
}

/// The same rows on the first-run screen and in Settings. True when something changed.
pub fn tools_ui(ui: &mut Ui, p: &Pal, prefs: &mut Prefs) -> bool {
    let mut changed = false;
    // closing apps is not on Linux yet, so there is no switch for it
    for (ic, name, line, key) in ROWS.iter().filter(|r| cfg!(windows) || r.3 != "close_app") {
        let line = if !cfg!(windows) && *key == "system_info" { "Check things like disk space, memory and battery. It only reads information, it never changes anything." } else { *line };
        let tp = pref_mut(prefs, key);
        let enabled = tp.enabled;
        let border = if enabled { p.border } else { p.border.gamma_multiply(0.6) };
        card_m(ui, p, border, p.card, p.dark, 12, |ui| {
            ui.set_width(ui.available_width());
            let narrow = ui.available_width() < 520.0;
            let controls = |ui: &mut Ui, tp: &mut crate::actions::ToolPref, changed: &mut bool| {
                let mut on = tp.enabled;
                if toggle(ui, p, &mut on, name).changed() {
                    tp.enabled = on;
                    *changed = true;
                }
                if !matches!(*key, "schedule" | "close_app") { // closing an app has no "without asking" choice
                    ui.add_enabled_ui(tp.enabled, |ui| {
                        let sel = if tp.confirm == Confirm::Ask { 0 } else { 1 };
                        if let Some(i) = dropdown(ui, p, key, &format!("{name} confirmation"), &["Ask every time", "Do it without asking"], sel) {
                            tp.confirm = if i == 0 { Confirm::Ask } else { Confirm::Allow };
                            *changed = true;
                        }
                    });
                }
            };
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                let tint = if enabled { p.accent } else { p.muted };
                ui.painter().circle_filled(r.center(), 17.0, tint.gamma_multiply(0.18));
                icon(ui.painter(), *ic, r.center(), 19.0, if enabled { p.accent_ink } else { p.muted });
                let text_w = if narrow { ui.available_width() } else { (ui.available_width() - if matches!(*key, "schedule" | "close_app") { 64.0 } else { 258.0 }).max(120.0) };
                ui.vertical(|ui| {
                    ui.set_width(text_w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    label(ui, RichText::new(*name).font(semibold(15.0)).color(p.text));
                    label(ui, RichText::new(line).size(12.5).color(p.text2));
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

// ---------- contrast ----------

/// WCAG relative luminance and contrast ratio.
#[cfg(test)]
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let lin = |v: u8| {
        let c = v as f32 / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let l = |c: Color32| 0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b());
    let (la, lb) = (l(a), l(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_card_draws_every_row_in_both_themes() {
        let slow = serde_json::json!({"cpu_percent": 91.0, "top_cpu": [{"name": "Chrome", "percent": 60.0}], "memory_percent": 93.0, "top": [{"name": "Chrome", "bytes": 6_552_000_000u64, "processes": 64}],
            "disk_free_bytes": 9u64 << 30, "disk_total_bytes": 500u64 << 30, "disk_drive": "C", "uptime_days": 30.0, "fast_startup": true});
        let net = serde_json::json!({"connected": false, "verdict": "wifi_off", "headline": "Wi-Fi is switched off.", "wifi_present": true, "wifi_nearby": 0, "wifi_saved": 2});
        let reports = [crate::report::build(crate::actions::What::Slow, &slow).unwrap(), crate::report::build(crate::actions::What::Network, &net).unwrap()];
        for dark in [true, false] {
            let p = Pal::new(dark);
            let ctx = Context::default();
            install_fonts(&ctx);
            for r in &reports {
                for grow in [0.0, 0.5, 1.0] {
                    let mut height = 0.0;
                    for _ in 0..2 {
                        // the second frame is the one with the fonts installed
                        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(700.0, 900.0))), ..Default::default() };
                        ctx.run_ui(input, |ui| {
                            let top = ui.cursor().top();
                            report_card(ui, &p, r, grow);
                            height = ui.cursor().top() - top;
                        })
                        .drop_without_applying_deltas();
                    }
                    let rows = r.findings.len() as f32;
                    assert!(height >= 30.0 + rows * 30.0, "{}: {height} px for {rows} rows", r.title);
                }
            }
        }
    }

    #[test]
    fn text_contrast_meets_wcag_in_both_themes() {
        for dark in [true, false] {
            let p = Pal::new(dark);
            let name = if dark { "Night Flight" } else { "Daylight" };
            // body text (4.5:1) on every surface it appears on
            for (surf, sn) in [(p.bg, "bg"), (p.sidebar, "sidebar"), (p.panel, "panel"), (p.header, "header"), (p.card, "card"), (p.input, "input"), (p.active, "active")] {
                for (fg, fname) in [(p.text, "text"), (p.text2, "text2"), (p.muted, "muted")] {
                    let c = contrast(fg, surf);
                    // muted captions are small text too, so they need 4.5:1 on the surfaces they sit on (not on the selected row)
                    if fname == "muted" && sn == "active" {
                        continue;
                    }
                    assert!(c >= 4.5, "{name}: {fname} on {sn} is {c:.2}:1");
                }
            }
            // text on the bright accent gradient, at both ends and the middle
            let mid = p.accent.lerp_to_gamma(p.accent2, 0.5);
            for (bgc, n) in [(p.accent, "accent"), (p.accent2, "accent2"), (mid, "mid")] {
                let c = contrast(p.on_accent, bgc);
                assert!(c >= 4.5, "{name}: button text on {n} is {c:.2}:1");
            }
            // status colours as text on a card, and amber on its strip
            for (fg, n) in [(p.ok, "ok"), (p.warn, "amber"), (p.danger, "danger")] { // the report card prints values in these
                let c = contrast(fg, p.card);
                assert!(c >= 4.5, "{name}: {n} on card is {c:.2}:1");
            }
            assert!(contrast(p.warn, p.warn_bg) >= 4.5, "{name}: amber on its strip");
            assert!(contrast(p.warn, p.panel) >= 4.5, "{name}: amber on panel");
            // large text (titles) and UI parts need 3:1
            for surf in [p.bg, p.panel, p.card] {
                assert!(contrast(p.text, surf) >= 3.0);
                assert!(contrast(p.accent_ink, surf) >= 3.0, "{name}: accent ink on a surface is {:.2}:1", contrast(p.accent_ink, surf));
                assert!(contrast(p.focus, surf) >= 3.0, "{name}: focus ring on a surface is {:.2}:1", contrast(p.focus, surf));
            }
            // a control's own border (the Cancel button) against the panel it sits on
            assert!(contrast(p.card_border, p.panel) >= 1.4, "{name}: neutral button border is invisible");
        }
    }
}
