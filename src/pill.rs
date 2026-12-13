//! The floating button: a small round, always-on-top window with the PC Pilot mark. Click it to open the app, drag it to move it.
//! It is shown while the main window is not in front (hidden in the tray, minimised, or behind another app) and the user
//! is not in a full-screen app, so it is a way back to PC Pilot from anywhere. The Settings switch and the tray menu turn
//! it off.
//!
//! It is a plain Windows layered window on its own thread, drawn by hand into a bitmap that has an alpha channel, not an
//! egui window. That is what makes it a true circle with a soft edge and nothing square behind it on every graphics driver
//! (a transparent egui window needs the driver to support it, and this PC's does not). It also never takes the keyboard from
//! the app the user is typing in, and it moves with the mouse by itself.
use crate::ui::Pal;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering::{Relaxed, SeqCst}};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE as WSIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

pub const TITLE: &str = "PC Pilot button"; // not "PC Pilot": the tray and the title bar look the main window up by that exact title
/// The window is this many points across (a point is a pixel at 100% scaling). The disc is `DISC` across; the rest is room for its glow.
pub const SIZE: f32 = 72.0;
const DISC: f32 = 50.0;

/// What the main window and the button's own thread tell each other.
#[derive(Default)]
pub struct Shared {
    pub dark: AtomicBool,
    /// The model is working: the ring spins faster.
    pub busy: AtomicBool,
    /// No motion: screenshots, or Windows animations switched off.
    pub still: AtomicBool,
    /// The button should exist. Set false to close it.
    pub open: AtomicBool,
    /// Where the window is now (screen pixels), for saving when it closes.
    pub pos: Mutex<Option<[i32; 2]>>,
    /// Where it opens (screen pixels).
    pub start: Mutex<[i32; 2]>,
    /// Its thread is alive.
    running: AtomicBool,
}

/// Starts the button if it is not running (the main window keeps calling this while the button is switched on).
pub fn open(sh: &Arc<Shared>) {
    sh.open.store(true, SeqCst);
    if sh.running.compare_exchange(false, true, SeqCst, SeqCst).is_ok() {
        let sh = sh.clone();
        std::thread::spawn(move || thread(sh));
    }
}

/// Where a new button goes (screen pixels): where the user left it if that is still on a screen, else the bottom right corner.
/// `saved` is in points of the main window, as older versions stored it; `k` is the main window's pixels per point.
pub fn start_pos(k: f32, saved: Option<[f32; 2]>) -> [i32; 2] {
    let k = k.max(0.5);
    let (vx, vy, vw, vh) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    let size = (SIZE * k).round() as i32;
    if let Some([x, y]) = saved {
        let (px, py) = ((x * k).round() as i32, (y * k).round() as i32);
        if px >= vx && py >= vy && px + size <= vx + vw && py + size <= vy + vh {
            return [px, py];
        }
    }
    let mut work = RECT::default();
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok();
    let (right, bottom) = if ok { (work.right, work.bottom) } else { (vx + vw, vy + vh - (48.0 * k) as i32) };
    [right - size - (24.0 * k) as i32, bottom - size - (24.0 * k) as i32]
}

/// True while the user is in a full-screen app (a video, a game, a presentation): the button stays out of the way then.
fn user_is_full_screen() -> bool {
    use windows::Win32::UI::Shell::{QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE)
}

/// Wanted on screen: the main window is not in front and the user is not in a full-screen app.
fn wanted() -> bool {
    let main = crate::tray::main_window();
    let in_front = main != 0 && unsafe {
        let m = HWND(main as *mut _);
        IsWindowVisible(m).as_bool() && !IsIconic(m).as_bool() && GetForegroundWindow() == m
    };
    !in_front && !user_is_full_screen()
}

// ---- the mouse: the window procedure only records what happened, the thread's timer acts on it ----

thread_local! {
    static HELD: Cell<bool> = const { Cell::new(false) };
    static MOVED: Cell<bool> = const { Cell::new(false) };
    /// cursor x, cursor y, window left, window top when the button went down
    static GRAB: Cell<[i32; 4]> = const { Cell::new([0; 4]) };
    static CLICKED: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn cursor() -> POINT {
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

fn scale(h: HWND) -> f32 {
    unsafe { GetDpiForWindow(h) }.max(96) as f32 / 96.0
}

/// The mouse is over the disc (a little generously), in pixels from the window's centre.
fn over_disc(h: HWND, at: POINT) -> bool {
    let mut r = RECT::default();
    if unsafe { GetWindowRect(h, &mut r) }.is_err() {
        return false;
    }
    let (dx, dy) = ((at.x - (r.left + r.right) / 2) as f32, (at.y - (r.top + r.bottom) / 2) as f32);
    (dx * dx + dy * dy).sqrt() <= (DISC / 2.0 + 3.0) * scale(h)
}

/// "Hide this button" was chosen. The button closes itself at once; the app turns the setting off (and saves it) the next time it
/// draws, which a minimised window does not do until it is opened again.
static HIDE: AtomicBool = AtomicBool::new(false);

/// True once after the menu's "Hide this button": the app should now switch the Floating button setting off.
pub fn take_hide() -> bool {
    HIDE.swap(false, SeqCst)
}

/// The right-click menu: the tray menu's requests. A menu only closes when the user clicks elsewhere if its window is in
/// front, so the button comes to the front for as long as the menu is open and the app that was there gets the keyboard back after.
fn menu(h: HWND) {
    use crate::tray;
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(m, MF_STRING, 1, w!("Open PC Pilot"));
        let _ = AppendMenuW(m, MF_STRING, 2, w!("Hide this button"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(m, MF_STRING, 3, w!("Quit PC Pilot"));
        let (prev, at) = (GetForegroundWindow(), cursor());
        let _ = SetForegroundWindow(h);
        let pick = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, h, None).0;
        let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        match pick {
            1 => {
                tray::raise(true);
            }
            2 => {
                HIDE.store(true, SeqCst);
                tray::wake();
            }
            3 => tray::quit(),
            _ => {}
        }
        if pick != 1 && pick != 3 && prev != h && !prev.0.is_null() && IsWindow(Some(prev)).as_bool() {
            let _ = SetForegroundWindow(prev);
        }
    }
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => {
            // only the disc takes the mouse; the glow around it lets clicks through to what is below
            let at = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
            LRESULT(if over_disc(h, at) { 1 } else { -1 })
        }
        WM_MOUSEACTIVATE => LRESULT(3), // MA_NOACTIVATE
        WM_SETCURSOR => {
            if let Ok(c) = unsafe { LoadCursorW(None, IDC_HAND) } {
                unsafe { SetCursor(Some(c)) };
            }
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            let (at, mut r) = (cursor(), RECT::default());
            let _ = unsafe { GetWindowRect(h, &mut r) };
            GRAB.set([at.x, at.y, r.left, r.top]);
            HELD.set(true);
            MOVED.set(false);
            unsafe { SetCapture(h) };
            LRESULT(0)
        }
        WM_MOUSEMOVE if HELD.get() => {
            let (at, [cx, cy, wx, wy]) = (cursor(), GRAB.get());
            let (dx, dy) = (at.x - cx, at.y - cy);
            if dx * dx + dy * dy > 25 {
                MOVED.set(true); // five pixels: from here on it is a drag, not a click
            }
            if MOVED.get() {
                let _ = unsafe { SetWindowPos(h, None, wx + dx, wy + dy, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let was = HELD.replace(false);
            let _ = unsafe { ReleaseCapture() };
            if was && !MOVED.get() {
                CLICKED.set(Some(Instant::now()));
                crate::tray::raise(true);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            menu(h);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            HELD.set(false);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}

// ---- drawing ----

/// A 32-bit bitmap with an alpha channel, selected into its own device context.
struct Dib {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    n: i32,
}

impl Dib {
    fn new(n: i32) -> Option<Dib> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: n, biHeight: -n, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bmp.into());
            Some(Dib { dc, bmp, old, bits: bits as *mut u32, n })
        }
    }
    fn pixels(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.n * self.n) as usize) }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// How the button looks at this moment.
struct Look {
    pal: Pal,
    /// 0 to 1 while it grows in
    intro: f32,
    /// 0 to 1 hovered, pressed
    hov: f32,
    down: f32,
    busy: bool,
    /// seconds of animation
    t: f32,
    /// 0 to 1 through the click ripple
    ripple: Option<f32>,
}

fn rgb(c: eframe::egui::Color32) -> [f32; 3] {
    [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0]
}

fn mix(a: [f32; 3], b: [f32; 3], f: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
}

/// `col` at opacity `al` over what is already in `px` (colours and opacity are premultiplied in `px`).
fn over(px: &mut [f32; 4], col: [f32; 3], al: f32) {
    let al = al.clamp(0.0, 1.0);
    for i in 0..3 {
        px[i] = col[i] * al + px[i] * (1.0 - al);
    }
    px[3] = al + px[3] * (1.0 - al);
}

fn ease_out_back(x: f32) -> f32 {
    let (c1, x) = (1.701_58f32, x - 1.0);
    1.0 + (c1 + 1.0) * x * x * x + c1 * x * x
}

/// A comet: a short arc whose tail fades out behind its head. Opacity at this pixel, 0 to 1, and how far along it (1 at the head).
fn comet(ang: f32, off_ring: f32, head: f32, span: f32, half_width: f32, px_per_pt: f32) -> Option<(f32, f32)> {
    let behind = (head - ang).rem_euclid(std::f32::consts::TAU);
    if behind >= span {
        return None;
    }
    let along = 1.0 - behind / span;
    let cover = ((half_width - off_ring.abs()) * px_per_pt + 0.5).clamp(0.0, 1.0);
    (cover > 0.0).then_some((cover * along.powf(1.6), along))
}

const MARK: usize = 64;
type Mark = [[f32; 4]; MARK * MARK];

/// Draws the whole button into `out` (premultiplied BGRA, `n` by `n` pixels, one point = `s` pixels).
fn render(out: &mut [u32], n: usize, s: f32, k: &Look, mark: &Mark) {
    let p = &k.pal;
    let (card, accent, accent2) = (rgb(p.card), rgb(p.accent), rgb(p.accent2));
    let breathe = 0.5 + 0.5 * (k.t * 1.6).sin();
    let centre = SIZE / 2.0;
    let disc_r = DISC / 2.0 * (0.6 + 0.4 * k.intro);
    let glow = (0.16 + 0.12 * breathe + 0.24 * k.hov + if k.busy { 0.12 } else { 0.0 }) * k.intro;
    let head = k.t * if k.busy { 3.6 } else { 1.1 };
    let ring = DISC / 2.0 - 1.5;
    let lit = 0.75 + 0.25 * k.hov;
    let back = 0.30 + 0.35 * k.hov.max(k.busy as u8 as f32);
    let mark_size = 30.0 * (1.0 + 0.035 * breathe) * (1.0 + 0.12 * k.hov) * (1.0 - 0.07 * k.down) * ease_out_back(k.intro).max(0.0);
    for y in 0..n {
        for x in 0..n {
            let (mx, my) = ((x as f32 + 0.5) / s - centre, (y as f32 + 0.5) / s - centre);
            let d = (mx * mx + my * my).sqrt();
            let mut a = [0.0f32; 4];
            if d < centre + 0.5 {
                // a soft shadow under the disc, then the accent glow: both reach nothing before the window's edge
                let dy = (mx * mx + (my - 2.0) * (my - 2.0)).sqrt();
                over(&mut a, [0.0; 3], 0.5 * k.intro * (1.0 - ((dy - 10.0) / 25.0).clamp(0.0, 1.0)).powf(2.2));
                over(&mut a, accent, glow * (1.0 - (d / centre).clamp(0.0, 1.0)).powf(1.6));
                // the disc, with a soft one-pixel edge
                over(&mut a, card, ((disc_r - d) * s + 0.5).clamp(0.0, 1.0));
                // the comets run along the inside of its rim
                let ang = my.atan2(mx);
                if let Some((al, f)) = comet(ang, d - ring, head, 2.3, 1.2, s) {
                    over(&mut a, mix(accent, accent2, f), al * k.intro * lit);
                }
                if let Some((al, f)) = comet(ang, d - ring, head + std::f32::consts::PI, 1.1, 0.9, s) {
                    over(&mut a, mix(accent2, accent, f), al * k.intro * back);
                }
                if let Some(r) = k.ripple {
                    let e = 1.0 - (1.0 - r) * (1.0 - r);
                    let half = 1.2 * (1.0 - r);
                    over(&mut a, accent2, ((half - (d - (12.0 + 24.0 * e)).abs()) * s + 0.5).clamp(0.0, 1.0) * (1.0 - r));
                }
                // the mark, from its picture
                let (u, v) = (mx / mark_size + 0.5, my / mark_size + 0.5);
                if mark_size > 1.0 && (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                    let src = sample(mark, u * MARK as f32 - 0.5, v * MARK as f32 - 0.5);
                    let keep = 1.0 - src[3] * k.intro;
                    for i in 0..4 {
                        a[i] = src[i] * k.intro + a[i] * keep;
                    }
                }
            }
            let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            out[y * n + x] = (b(a[3]) << 24) | (b(a[0]) << 16) | (b(a[1]) << 8) | b(a[2]);
        }
    }
}

/// The PC Pilot mark as premultiplied floats, cut down to what the button needs.
fn mark_picture() -> Box<Mark> {
    let img = image::load_from_memory_with_format(include_bytes!("../res/icon-128.png"), image::ImageFormat::Png).map(|i| i.to_rgba8()).unwrap_or_default();
    let mut out = Box::new([[0.0f32; 4]; MARK * MARK]);
    if img.width() == 0 {
        return out;
    }
    let img = image::imageops::resize(&img, MARK as u32, MARK as u32, image::imageops::FilterType::Triangle);
    for (i, px) in img.pixels().enumerate() {
        let a = px[3] as f32 / 255.0;
        out[i] = [px[0] as f32 / 255.0 * a, px[1] as f32 / 255.0 * a, px[2] as f32 / 255.0 * a, a];
    }
    out
}

/// A smooth read of the mark between its pixels. Outside the picture it is nothing.
fn sample(m: &Mark, x: f32, y: f32) -> [f32; 4] {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let at = |ix: f32, iy: f32| -> [f32; 4] {
        if ix < 0.0 || iy < 0.0 || ix >= MARK as f32 || iy >= MARK as f32 { [0.0; 4] } else { m[iy as usize * MARK + ix as usize] }
    };
    let (a, b, c, d) = (at(x0, y0), at(x0 + 1.0, y0), at(x0, y0 + 1.0), at(x0 + 1.0, y0 + 1.0));
    let mut o = [0.0; 4];
    for i in 0..4 {
        o[i] = (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy;
    }
    o
}

// ---- the thread ----

fn thread(sh: Arc<Shared>) {
    loop {
        session(&sh);
        sh.running.store(false, SeqCst);
        // switched on again while it was closing: carry on instead of leaving no button
        if !(sh.open.load(SeqCst) && sh.running.compare_exchange(false, true, SeqCst, SeqCst).is_ok()) {
            break;
        }
    }
}

/// What changes from frame to frame.
struct Anim {
    dib: Option<Dib>,
    born: Instant,
    last: Instant,
    t: f32,
    hov: f32,
    down: f32,
}

/// One life of the button's window: made hidden, shown and hidden as the main window comes and goes, destroyed when closed.
fn session(sh: &Shared) {
    let Ok(inst) = (unsafe { GetModuleHandleW(None) }) else { return };
    let class = w!("PCPilotButton");
    let wc = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: class, ..Default::default() };
    unsafe { RegisterClassExW(&wc) }; // a second try says "exists", which is fine
    let [x, y] = *sh.start.lock().unwrap();
    let first = SIZE.round() as i32;
    let Ok(h) = (unsafe {
        CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, &HSTRING::from(TITLE), WS_POPUP, x, y, first, first, None, None, Some(inst.into()), None)
    }) else {
        return;
    };
    let mark = mark_picture();
    let now = Instant::now();
    let mut an = Anim { dib: None, born: now, last: now, t: 0.0, hov: 0.0, down: 0.0 };
    let (mut shown, mut checked) = (false, now - Duration::from_secs(1));
    *sh.pos.lock().unwrap() = Some([x, y]);
    let mut msg = MSG::default();
    let mut every = 33u32;
    unsafe { SetTimer(Some(h), 1, every, None) };
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        if msg.message != WM_TIMER {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            continue;
        }
        if HIDE.load(SeqCst) {
            sh.open.store(false, SeqCst); // the thread must not start a new session while the app is still catching up
        }
        if !sh.open.load(SeqCst) {
            break;
        }
        let now = Instant::now();
        if now.duration_since(checked) >= Duration::from_millis(200) {
            checked = now;
            let want = wanted();
            if want != shown {
                shown = want;
                if want {
                    (an.born, an.last) = (now, now); // the entrance plays each time it appears
                } else {
                    let _ = unsafe { ReleaseCapture() };
                }
                let _ = unsafe { ShowWindow(h, if want { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
            }
        }
        let next = if shown { frame(sh, h, &mark, &mut an, now) } else { 200 };
        if next != every {
            every = next;
            unsafe { SetTimer(Some(h), 1, every, None) };
        }
    }
    unsafe {
        let _ = KillTimer(Some(h), 1);
        let _ = DestroyWindow(h);
    }
}

/// Draws one frame and puts it on screen. Returns the milliseconds until the next one.
fn frame(sh: &Shared, h: HWND, mark: &Mark, an: &mut Anim, now: Instant) -> u32 {
    let (s, still) = (scale(h), sh.still.load(Relaxed));
    let n = (SIZE * s).round() as i32;
    if an.dib.as_ref().is_none_or(|d| d.n != n) {
        an.dib = Dib::new(n);
    }
    let Some(d) = an.dib.as_mut() else { return 200 };
    let dt = now.duration_since(an.last).as_secs_f32().min(0.1);
    an.last = now;
    let held = HELD.get();
    let target = (held || over_disc(h, cursor())) as u8 as f32;
    an.hov += (target - an.hov) * (dt / 0.15).min(1.0);
    an.down += (held as u8 as f32 - an.down) * (dt / 0.08).min(1.0);
    if !still {
        an.t += dt;
    }
    let intro = if still { 1.0 } else { (now.duration_since(an.born).as_secs_f32() / 0.55).clamp(0.0, 1.0) };
    let ripple = CLICKED.get().map(|c| now.duration_since(c).as_secs_f32() / 0.6).filter(|r| *r < 1.0);
    let busy = sh.busy.load(Relaxed);
    let look = Look { pal: Pal::new(sh.dark.load(Relaxed)), intro, hov: if still { target } else { an.hov }, down: an.down, busy, t: if still { 3.0 } else { an.t }, ripple };
    render(d.pixels(), n as usize, s, &look, mark);
    unsafe {
        let screen = GetDC(None);
        let (size, from) = (WSIZE { cx: n, cy: n }, POINT::default());
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let _ = UpdateLayeredWindow(h, Some(screen), None, Some(&size), Some(d.dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
        ReleaseDC(None, screen);
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_ok() {
            *sh.pos.lock().unwrap() = Some([r.left, r.top]);
        }
    }
    if still {
        120
    } else if held || an.hov > 0.01 || an.down > 0.01 || busy || ripple.is_some() || intro < 1.0 {
        16
    } else {
        33
    }
}
