//! The Linux side of `tray`: the same names as tray.rs, for what main.rs calls here.
//! tray-icon needs GTK running on the thread that makes the icon, and an appindicator has no click event, so "Open" is
//! in its menu. One copy per data folder is a lock file; a second copy leaves a "raise" file for the first to find.
use eframe::egui::{Context, ViewportCommand, ViewportId};
use std::fs::{self, File, TryLockError};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

pub enum Cmd {
    Quit,
}

/// The app's context, for hiding the window.
static CTX: OnceLock<Context> = OnceLock::new();

/// Held until the process ends: that is what marks this copy as the running one.
static LOCK: OnceLock<File> = OnceLock::new();

pub struct Tray {
    pub rx: Receiver<Cmd>,
}

fn viewport(ctx: &Context, cmd: ViewportCommand) {
    ctx.send_viewport_cmd_to(ViewportId::ROOT, cmd);
}

/// Shows and focuses this app's window, from any thread.
fn raise(ctx: &Context) {
    for cmd in [ViewportCommand::Visible(true), ViewportCommand::Minimized(false), ViewportCommand::Focus] {
        viewport(ctx, cmd);
    }
    ctx.request_repaint();
}

/// Hides this app's window (it stays in the tray).
pub fn hide_own() {
    if let Some(c) = CTX.get() {
        viewport(c, ViewportCommand::Visible(false));
    }
}

fn icon(tx: Sender<Cmd>, ctx: Context) -> Option<TrayIcon> {
    let img = image::load_from_memory_with_format(include_bytes!("../res/icon-32.png"), image::ImageFormat::Png).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let icon = Icon::from_rgba(img.into_raw(), w, h).ok()?;
    let (open, quit) = (MenuItem::new("Open PC Pilot", true, None), MenuItem::new("Quit PC Pilot", true, None));
    let menu = Menu::new();
    menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit]).ok()?;
    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        if e.id == open_id {
            raise(&ctx);
        } else if e.id == quit_id {
            let _ = tx.send(Cmd::Quit);
            raise(&ctx); // the window must be drawing for the app to see the request
        }
    })));
    TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("PC Pilot").with_icon(icon).build().ok()
}

/// None when there is no tray to sit in; closing the window then quits.
pub fn start(ctx: &Context, _button_on: bool) -> Option<Tray> {
    let _ = CTX.set(ctx.clone());
    let (c, asked) = (ctx.clone(), crate::actions::data_dir().join("raise"));
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            if fs::remove_file(&asked).is_ok() {
                raise(&c);
            }
        }
    });
    let ((tx, rx), (ready_tx, ready_rx)) = (channel(), channel());
    let c = ctx.clone();
    std::thread::spawn(move || {
        if gtk::init().is_err() {
            return;
        }
        let Some(_icon) = icon(tx, c) else { return };
        let _ = ready_tx.send(());
        gtk::main();
    });
    // a missing appindicator library panics that thread, which closes the channel
    ready_rx.recv().ok()?;
    Some(Tray { rx })
}

/// True when another copy already uses this data folder and was asked to come forward; the caller should exit.
pub fn another_is_running(dir: &Path) -> bool {
    let _ = fs::create_dir_all(dir);
    let Ok(f) = File::options().create(true).truncate(false).write(true).open(dir.join("pcpilot.lock")) else { return false };
    match f.try_lock() {
        Ok(()) => {
            let _ = LOCK.set(f);
            let _ = fs::remove_file(dir.join("raise"));
            false
        }
        Err(TryLockError::WouldBlock) => fs::write(dir.join("raise"), b"").is_ok(),
        Err(TryLockError::Error(_)) => false,
    }
}
