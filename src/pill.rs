//! The floating button: a small always-on-top window with the PC Pilot mark. Click it to open the app, drag it to move it.
//! It is shown while the main window is not in front (hidden in the tray, minimised, or behind another app) and the user
//! is not in a full-screen app, so it is a way back to PC Pilot from anywhere. The Settings switch and the tray menu turn
//! it off. The window is created once, hidden, and a small watcher thread shows and hides it from plain Windows state:
//! eframe only creates a new window on a pass of the main window, and a minimised or tray-hidden main window gets none.
use crate::ui::{self, Pal};
use eframe::egui::*;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const TITLE: &str = "PC Pilot button"; // not "PC Pilot": the tray and the title bar look the main window up by that exact title
pub const SIZE: f32 = 56.0;

/// What the main window and the button window tell each other. The button lives on its own repaint cycle.
#[derive(Default)]
pub struct Shared {
    pub dark: AtomicBool,
    /// The model is working: the ring spins faster.
    pub busy: AtomicBool,
    /// No motion: screenshots, or Windows animations switched off.
    pub still: AtomicBool,
    /// Where the window is now (screen points), for saving when it closes.
    pub pos: Mutex<Option<Pos2>>,
    /// Where it was created. Never changes while it is open, so egui does not move it back after a drag.
    pub start: Mutex<Pos2>,
    /// The button window exists (or is about to) and may be shown.
    pub enabled: AtomicBool,
    /// Its window handle once found (0 until then), and whether it is on screen now.
    hwnd: AtomicIsize,
    shown: AtomicBool,
    born: AtomicU64,
}

impl Shared {
    /// A new button window is about to be created: forget the old one.
    pub fn reset(&self) {
        self.born.store(f64::NAN.to_bits(), Relaxed);
        self.hwnd.store(0, Relaxed);
        self.shown.store(false, Relaxed);
    }
    /// When this button's own clock first saw it (each window keeps its own time, so the main window cannot say).
    fn born(&self, now: f64) -> f64 {
        let b = f64::from_bits(self.born.load(Relaxed));
        if b.is_nan() {
            self.born.store(now.to_bits(), Relaxed);
            return now;
        }
        b
    }
}

/// Opens the button (egui keeps it open for as long as the main window keeps calling this).
pub fn show(ctx: &Context, sh: &Arc<Shared>) {
    let start = *sh.start.lock().unwrap();
    let b = ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size([SIZE, SIZE])
        .with_position(start)
        .with_decorations(false)
        .with_resizable(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_visible(false) // the watcher shows it when it is wanted
        .with_active(false); // appearing must never take the keyboard from what the user is doing
    let sh = sh.clone();
    ctx.show_viewport_deferred(ViewportId::from_hash_of("pcpilot_button"), b, move |ui, _| draw(ui, &sh));
}

/// Where a new button goes: where the user left it if that is still on a screen, else the bottom right corner.
pub fn start_pos(ctx: &Context, saved: Option<[f32; 2]>) -> Pos2 {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let k = ctx.pixels_per_point().max(0.5);
    let (vx, vy, vw, vh) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    if let Some([x, y]) = saved {
        let (px, py, size) = (x * k, y * k, SIZE * k);
        if px >= vx as f32 && py >= vy as f32 && px + size <= (vx + vw) as f32 && py + size <= (vy + vh) as f32 {
            return pos2(x, y);
        }
    }
    let mut work = RECT::default();
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok();
    let (right, bottom) = if ok { (work.right as f32, work.bottom as f32) } else { ((vx + vw) as f32, (vy + vh) as f32 - 48.0 * k) };
    pos2(right / k - SIZE - 24.0, bottom / k - SIZE - 24.0)
}

/// Rounded corners and a shadow from Windows, no focus stealing and no Alt+Tab entry.
fn style_window(h: windows::Win32::Foundation::HWND) {
    use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute};
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW};
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize);
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const _, 4);
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: 1, cxRightWidth: 1, cyTopHeight: 1, cyBottomHeight: 1 }); // the frame shadow
    }
}

/// True while the user is in a full-screen app (a video, a game, a presentation): the button stays out of the way then.
fn user_is_full_screen() -> bool {
    use windows::Win32::UI::Shell::{QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE)
}

/// Starts the watcher (once per run): every 200 ms it shows the button when the main window is not in front and the user is
/// not in a full-screen app, and hides it otherwise. It only reads window state and posts show/hide, so it cannot stall.
pub fn watch(ctx: &Context, sh: &Arc<Shared>) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetForegroundWindow, IsIconic, IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindowAsync};
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Relaxed) {
        return;
    }
    let (ctx, sh) = (ctx.clone(), sh.clone());
    std::thread::spawn(move || {
        let id = ViewportId::from_hash_of("pcpilot_button");
        let mut kick_until = std::time::Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(200));
            if !sh.enabled.load(Relaxed) {
                continue;
            }
            let mut h = sh.hwnd.load(Relaxed);
            if h == 0 {
                // FindWindowW sends no messages, so it is safe next to the event loop
                let Ok(found) = (unsafe { FindWindowW(windows::core::PCWSTR::null(), &windows::core::HSTRING::from(TITLE)) }) else { continue };
                style_window(found);
                h = found.0 as isize;
                sh.hwnd.store(h, Relaxed);
            }
            let main = crate::tray::main_window();
            let main_in_front = main != 0 && unsafe {
                let m = HWND(main as *mut _);
                IsWindowVisible(m).as_bool() && !IsIconic(m).as_bool() && GetForegroundWindow() == m
            };
            let want = !main_in_front && !user_is_full_screen();
            if want != sh.shown.load(Relaxed) {
                sh.shown.store(want, Relaxed);
                if want {
                    sh.born.store(f64::NAN.to_bits(), Relaxed); // the entrance plays each time it appears
                    kick_until = std::time::Instant::now() + Duration::from_millis(1500);
                }
                let _ = unsafe { ShowWindowAsync(HWND(h as *mut _), if want { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
            }
            if std::time::Instant::now() < kick_until {
                ctx.request_repaint_of(id); // a window that was hidden draws again only when asked
            }
        }
    });
}

fn ease_out_back(x: f32) -> f32 {
    let (c1, x) = (1.701_58f32, x - 1.0);
    1.0 + (c1 + 1.0) * x * x * x + c1 * x * x
}

/// A comet: a short arc whose tail fades out behind its head, in the accent gradient.
fn comet(pa: &Painter, c: Pos2, r: f32, head: f32, span: f32, width: f32, from: Color32, to: Color32, alpha: f32) {
    const N: usize = 30;
    for i in 0..N {
        let (f0, f1) = (i as f32 / N as f32, (i + 1) as f32 / N as f32);
        let (a0, a1) = (head - span * (1.0 - f0), head - span * (1.0 - f1));
        let col = from.lerp_to_gamma(to, f1).gamma_multiply(alpha * f1.powf(1.6));
        pa.line_segment([c + vec2(a0.cos(), a0.sin()) * r, c + vec2(a1.cos(), a1.sin()) * r], Stroke::new(width, col));
    }
}

fn draw(ui: &mut Ui, sh: &Shared) {
    let ctx = ui.ctx().clone();
    if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
        *sh.pos.lock().unwrap() = Some(r.min);
    }
    let p = Pal::new(sh.dark.load(Relaxed));
    let still = sh.still.load(Relaxed);
    let time = ctx.input(|i| i.time);
    let rect = ui.max_rect();
    let id = Id::new("pcpilot_button");
    let resp = ui.interact(rect, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Open PC Pilot"));
    if resp.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if resp.clicked() {
        ctx.data_mut(|d| d.insert_temp(id.with("click"), time));
        crate::tray::raise(true);
    }

    let age = if still { 1.0e3 } else { time - sh.born(time) };
    let intro = (age as f32 / 0.55).clamp(0.0, 1.0);
    let hov = ctx.animate_value_with_time(id.with("hover"), resp.hovered() as u8 as f32, 0.15);
    let down = ctx.animate_value_with_time(id.with("down"), resp.is_pointer_button_down_on() as u8 as f32, 0.08);
    let busy = sh.busy.load(Relaxed);
    let click = ctx.data(|d| d.get_temp::<f64>(id.with("click")));
    let rippling = click.is_some_and(|ct| (0.0..0.6).contains(&(time - ct)));

    // The animation clock only runs while something is going on: when the button appears (8 s), on hover, on click, and
    // while PC Pilot is working. After that it stands still and stops repainting, so a resting button costs nothing.
    let (mut anim, last, mut active_until) = ctx.data(|d| d.get_temp::<(f32, f64, f64)>(id.with("clock"))).unwrap_or((0.0, time, time + 8.0));
    if age < 0.1 {
        active_until = time + 8.0;
    }
    if hov > 0.01 || down > 0.01 || busy || rippling || intro < 1.0 {
        active_until = active_until.max(time + 3.0);
    }
    let settled = still || time > active_until;
    if !settled {
        anim += (time - last).clamp(0.0, 0.1) as f32;
    }
    ctx.data_mut(|d| d.insert_temp(id.with("clock"), (anim, time, active_until)));
    let t = if still { 3.0 } else { anim };

    let breathe = 0.5 + 0.5 * (t * 1.6).sin();
    let c = rect.center();
    let pa = ui.painter();
    pa.rect_filled(rect, 0.0, p.card);
    ui::glow(pa, c, 36.0, p.accent.gamma_multiply((0.12 + 0.10 * breathe + 0.20 * hov + if busy { 0.10 } else { 0.0 }) * intro));
    let r = 24.0;
    pa.circle_stroke(c, r, Stroke::new(1.0, p.card_border.gamma_multiply(0.7 * intro)));
    let head = t * if busy { 3.6 } else { 0.9 };
    comet(pa, c, r, head, 2.3, 2.4, p.accent, p.accent2, intro * (0.7 + 0.3 * hov));
    if hov > 0.01 || busy {
        comet(pa, c, r, head + std::f32::consts::PI, 1.4, 2.0, p.accent2, p.accent, intro * 0.55 * hov.max(busy as u8 as f32));
    }
    if let Some(ct) = click {
        let k = ((time - ct) / 0.6) as f32;
        if (0.0..1.0).contains(&k) {
            let e = 1.0 - (1.0 - k) * (1.0 - k);
            pa.circle_stroke(c, 12.0 + 26.0 * e, Stroke::new(2.4 * (1.0 - k), p.accent2.gamma_multiply(1.0 - k)));
        }
    }
    let s = 30.0 * (1.0 + 0.035 * breathe) * (1.0 + 0.12 * hov) * (1.0 - 0.07 * down) * ease_out_back(intro).max(0.0);
    ui::mark(pa, Rect::from_center_size(c, vec2(s, s)), &p, intro);

    if !settled {
        let fast = hov > 0.01 || down > 0.01 || busy || rippling || intro < 1.0;
        ctx.request_repaint_after(Duration::from_millis(if fast { 16 } else { 40 }));
    }
}
