//! The system tray icon, and one running copy per data folder.
//! Closing the window hides it to the tray; "Quit PC Pilot" in the tray menu really exits.
use crate::ui::WINDOW_TITLE;
use eframe::egui::Context;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow};
use windows::core::{BOOL, HSTRING};

pub enum Cmd {
    Quit,
}

/// Dropping this removes the icon from the tray.
pub struct Tray {
    _icon: TrayIcon,
    pub rx: Receiver<Cmd>,
}

pub fn start(ctx: &Context) -> Option<Tray> {
    let img = image::load_from_memory_with_format(include_bytes!("../res/icon-32.png"), image::ImageFormat::Png).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let icon = Icon::from_rgba(img.into_raw(), w, h).ok()?;
    let (open, quit) = (MenuItem::new("Open PC Pilot", true, None), MenuItem::new("Quit PC Pilot", true, None));
    let menu = Menu::new();
    menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit]).ok()?;
    let (tx, rx) = channel();
    let (open_id, quit_id, c) = (open.id().clone(), quit.id().clone(), ctx.clone());
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        if e.id == open_id {
            raise(true);
        } else if e.id == quit_id {
            raise(true); // the window must be drawing for the app to see the request
            let _ = tx.send(Cmd::Quit);
        }
        c.request_repaint();
    })));
    let c = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if matches!(e, TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }) {
            raise(true);
            c.request_repaint();
        }
    }));
    let icon = TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false).with_tooltip("PC Pilot").with_icon(icon).build().ok()?;
    Some(Tray { _icon: icon, rx })
}

struct Search {
    own: u32,
    want_own: bool,
    found: Option<HWND>,
}

unsafe extern "system" fn each_window(hwnd: HWND, lp: LPARAM) -> BOOL {
    let s = unsafe { &mut *(lp.0 as *mut Search) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let mut buf = [0u16; 64];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
    if (pid == s.own) == s.want_own && String::from_utf16_lossy(&buf[..n]) == WINDOW_TITLE {
        s.found = Some(hwnd);
        return false.into();
    }
    true.into()
}

fn find_window(own: bool) -> Option<HWND> {
    let mut s = Search { own: std::process::id(), want_own: own, found: None };
    let _ = unsafe { EnumWindows(Some(each_window), LPARAM(&mut s as *mut Search as isize)) };
    s.found
}

/// Hides this app's window (it stays in the tray). Not egui's Visible(false): winit remembers its own "visible" flag,
/// and a window brought back with ShowWindow would then ignore the next Visible(false).
pub fn hide_own() {
    if let Some(h) = find_window(true) {
        let _ = unsafe { ShowWindow(h, SW_HIDE) };
    }
}

/// Shows and focuses this app's window (`own`), or the one of another running copy. False when there is none.
/// Hidden windows are found too: this is how a window hidden in the tray comes back.
fn raise(own: bool) -> bool {
    let Some(h) = find_window(own) else { return false };
    unsafe {
        let _ = ShowWindow(h, SW_SHOW);
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
    true
}

/// True when another copy already uses this data folder and its window was brought forward; the caller should exit.
/// Copies with different data folders (the tests) do not meet. A copy that cannot find a window carries on.
pub fn another_is_running(dir: &Path) -> bool {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    dir.to_string_lossy().to_lowercase().hash(&mut h);
    // the handle is kept until the process ends: that is what holds the name
    let made = unsafe { CreateMutexW(None, false, &HSTRING::from(format!("Local\\PCPilot-{:x}", h.finish()))) };
    made.is_ok() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS && raise(false)
}
