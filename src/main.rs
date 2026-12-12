#![cfg_attr(not(test), windows_subsystem = "windows")]
//! pcpilot: type what you want your PC to do. A small local model turns it into a whitelisted action.
mod actions;
mod download;
mod llm;
mod text;
mod ui;

use actions::*;
use eframe::egui::{self, *};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use ui::Pal;

// ======================================================================
// command line (also the test surface: no network API, no socket)
// ======================================================================

struct Args(Vec<String>);

impl Args {
    fn flag(&self, f: &str) -> bool {
        self.0.iter().any(|a| a == f)
    }
    fn val(&self, f: &str) -> Option<String> {
        self.0.iter().position(|a| a == f).and_then(|i| self.0.get(i + 1)).filter(|v| !v.starts_with("--")).cloned()
    }
}

/// A GUI-subsystem exe has no console. Borrow the parent's, so `--run` prints into PowerShell.
fn attach_console() {
    use windows::Win32::Foundation::GENERIC_WRITE;
    use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
    use windows::core::w;
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        for id in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // Keep a redirected pipe or file; only fill in a missing handle.
            if GetStdHandle(id).map_or(true, |h| h.is_invalid() || h.0.is_null()) {
                if let Ok(f) = CreateFileW(w!("CONOUT$"), GENERIC_WRITE.0, FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) {
                    let _ = SetStdHandle(id, f);
                }
            }
        }
    }
}

fn main() {
    std::panic::set_hook(Box::new(|i| log(&format!("panic: {i}"))));
    let args = Args(std::env::args().skip(1).collect());
    if let Some(d) = args.val("--data-dir") {
        unsafe { std::env::set_var("PCPILOT_DATA_DIR", d) }; // set before any thread starts
    }
    let cli = ["--parse", "--run", "--eval", "--do", "--download", "--screenshot", "--help"].iter().any(|f| args.flag(f));
    if cli {
        attach_console();
    }
    if args.flag("--screenshot") {
        let size = args.val("--size").and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))).unwrap_or((980.0, 680.0));
        let dark = args.val("--theme").map(|t| t != "light");
        return gui(Some(Shot { path: args.val("--screenshot").unwrap_or_default(), scene: args.val("--scene"), dark, size }));
    }
    if cli {
        std::process::exit(run_cli(&args));
    }
    gui(None);
}

const HELP: &str = "pcpilot --parse \"<text>\" [--json]\n\
pcpilot --run \"<text>\" [--yes] [--json]\n\
pcpilot --eval\n\
pcpilot --download\n\
pcpilot --do <id>\n\
pcpilot --screenshot out.png [--scene firstrun|firstrun_bottom|history|chat|confirm|pending|download|settings|empty|memory|flow] [--theme dark|light] [--size 980x680]\n\
Environment: PCPILOT_DATA_DIR, PCPILOT_DRY_RUN=1, PCPILOT_FAKE_MODEL=1, PCPILOT_MODEL=<path>";

fn emit(json_mode: bool, v: Value, plain: &str, code: i32) -> i32 {
    println!("{}", if json_mode { v.to_string() } else { plain.to_string() });
    code
}

fn fail(json_mode: bool, code_name: &str, text: &str, exit: i32) -> i32 {
    if json_mode {
        println!("{}", json!({"ok": false, "error": text, "code": code_name}));
    } else {
        eprintln!("{text}");
    }
    exit
}

fn fake_model() -> bool {
    std::env::var("PCPILOT_FAKE_MODEL").is_ok_and(|v| v == "1")
}

/// Model answer for a sentence: (raw JSON, action). Exit 3 when there is no model.
fn parse_text(text: &str, prefs: &Prefs) -> Result<(String, Action), (&'static str, String, i32)> {
    if fake_model() {
        let a = llm::fake_parse(text);
        return Ok((serde_json::to_string(&a).unwrap_or_default(), a));
    }
    let path = prefs.model_file();
    if !path.exists() {
        return Err(("model_missing", "pcpilot needs its model first. Open pcpilot and choose Download model.".into(), 3));
    }
    let engine = llm::Engine::load(&path).map_err(|e| {
        log(&format!("model: {e}"));
        ("model_error", if e.contains("too old") { e } else { "I couldn't load my model. Try downloading it again.".to_string() }, 5)
    })?;
    engine.ask(text, prefs, now()).map_err(|e| {
        log(&format!("model: {e}"));
        ("model_error", "Sorry, I didn't understand that. Try saying it a different way.".to_string(), 5)
    })
}

fn exit_for(code: &str) -> i32 {
    if code == "tool_disabled" { 4 } else { 5 }
}

fn run_cli(args: &Args) -> i32 {
    let json_mode = args.flag("--json");
    let dir = data_dir();
    let mut prefs = Prefs::load(&dir);
    if args.flag("--help") {
        return emit(false, json!({}), HELP, 0);
    }
    if let Some(id) = args.val("--do") {
        return match id.parse().map(do_pending) {
            Ok(Ok(())) => 0,
            Ok(Err(e)) => fail(json_mode, e.code, &e.text, exit_for(e.code)),
            Err(_) => fail(json_mode, "bad_arguments", "That is not a task number.", 2),
        };
    }
    if args.flag("--download") {
        let dest = prefs.model_file();
        let mut last = 0;
        let r = download::download(&dest, |done, total, verifying| {
            let pct = done * 100 / total.max(1);
            if verifying && last != 101 {
                last = 101;
                println!("Checking the download...");
            } else if !verifying && pct != last && pct % 5 == 0 {
                last = pct;
                println!("{pct}% ({} of {})", text::fmt_gb(done, true), text::fmt_gb(total, true));
            }
        });
        return match r {
            Ok(()) => emit(json_mode, json!({"ok": true}), "The model is ready.", 0),
            Err(f) => fail(json_mode, "download_failed", f.message(), 5),
        };
    }
    if args.flag("--eval") {
        let Ok(engine) = llm::Engine::load(&prefs.model_file()) else { return fail(false, "model_missing", "pcpilot needs its model first.", 3) };
        let r = llm::run_eval(&engine, |l| println!("{l}"));
        println!(
            "core {}/30 ({}%), all {}/{} ({}%), held-out {}/{}, all tools off gives none: {}",
            r.core_hits, r.core_hits * 100 / 30, r.hits, r.total, r.hits * 100 / r.total, r.held_hits, r.held_total, r.open_apps_off_ok
        );
        return if r.core_hits * 10 >= 27 && r.hits == r.total && r.held_hits == r.held_total && r.open_apps_off_ok { 0 } else { 1 };
    }
    if args.flag("--parse") && args.val("--parse").is_none() {
        return fail(json_mode, "bad_arguments", "Missing text. Try: pcpilot --parse \"open Spotify\"", 2);
    }
    if let Some(text) = args.val("--parse") {
        return match parse_text(&text, &prefs) {
            Ok((raw, a)) => emit(json_mode, json!({"ok": true, "action": a}), &raw, 0),
            Err((c, t, e)) => fail(json_mode, c, &t, e),
        };
    }
    let Some(text) = args.val("--run") else { return fail(json_mode, "bad_arguments", "Missing text. Try: pcpilot --run \"open Spotify\"", 2) };
    let (_, action) = match parse_text(&text, &prefs) {
        Ok(x) => x,
        Err((c, t, e)) => return fail(json_mode, c, &t, e),
    };
    let mut state = State::load(&dir);
    prefs.first_run_done = true;
    let a_json = serde_json::to_value(&action).unwrap_or_default();
    match plan(action, &prefs, &state, now()) {
        Plan::Reply(t) => emit(json_mode, json!({"ok": true, "action": a_json, "answer": t, "executed": false}), &t, 0),
        Plan::Disabled => fail(json_mode, "tool_disabled", "That is turned off in Settings.", 4),
        Plan::Cancel => {
            let n = cancel_all(&mut state);
            state.save(&dir);
            let t = cancelled_text(n);
            emit(json_mode, json!({"ok": true, "action": a_json, "answer": t, "executed": true, "dry_run": dry_run(), "data": {"cancelled": n}}), &t, 0)
        }
        Plan::Card { job, title, detail, ask } => {
            let info = matches!(job.action, Action::SystemInfo { .. });
            let confirm_text = text::confirm_line(&title, &detail);
            if !args.flag("--yes") && !(info && !ask) {
                let plain = format!("{title}\n{detail}\nRun again with --yes to do it.");
                return emit(json_mode, json!({"ok": true, "action": a_json, "confirm_text": confirm_text, "executed": false, "dry_run": dry_run()}), &plain, 0);
            }
            match execute(&job, &prefs) {
                Ok(o) => {
                    if let Some(p) = o.pending {
                        add_pending(&mut state, p);
                        state.save(&dir);
                    }
                    let mut plain = o.text.clone();
                    let w = o.rows.iter().map(|r| r.name.chars().count()).max().unwrap_or(0);
                    for r in &o.rows {
                        plain += &format!("\n  {:<w$}  {:>8}  {} process{}", r.name, text::fmt_gb(r.bytes, true), r.processes, if r.processes == 1 { "" } else { "es" });
                    }
                    let v = if info {
                        json!({"ok": true, "action": a_json, "answer": o.text, "data": o.data})
                    } else {
                        json!({"ok": true, "action": a_json, "confirm_text": confirm_text, "executed": true, "dry_run": dry_run(), "result": o.text})
                    };
                    emit(json_mode, v, &plain, 0)
                }
                Err(e) => fail(json_mode, e.code, &e.text, exit_for(e.code)),
            }
        }
    }
}

fn cancelled_text(n: usize) -> String {
    match n {
        0 => "There is nothing pending to cancel.".into(),
        1 => "Done. I cancelled 1 pending item.".into(),
        n => format!("Done. I cancelled {n} pending items."),
    }
}

// ======================================================================
// the app
// ======================================================================

struct Shot {
    path: String,
    scene: Option<String>,
    dark: Option<bool>,
    size: (f32, f32),
}

fn gui(shot: Option<Shot>) {
    let size = shot.as_ref().map_or((980.0, 680.0), |s| s.size);
    let viewport = ViewportBuilder::default().with_title("pcpilot").with_inner_size([size.0, size.1]).with_min_inner_size([720.0, 520.0]).with_icon(window_icon());
    let mut opts = eframe::NativeOptions { viewport, ..Default::default() };
    if shot.is_some() {
        // a window nobody is looking at is throttled by vsync; screenshots should not wait for it
        opts.wgpu_options.surface.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;
    }
    if let Err(e) = eframe::run_native("pcpilot", opts, Box::new(move |cc| Ok(Box::new(App::new(cc, shot))))) {
        log(&format!("window: {e}"));
    }
}

/// 64 px window icon, drawn here so no image file is needed.
fn window_icon() -> IconData {
    let n = 64usize;
    let mut px = vec![0u8; n * n * 4];
    let bars = [14.0f32, 24.0, 38.0, 50.0, 38.0, 24.0, 14.0];
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let (cx, cy) = ((fx - 32.0).abs() - 24.0, (fy - 32.0).abs() - 24.0);
            let d = (cx.max(0.0).powi(2) + cy.max(0.0).powi(2)).sqrt() + cx.max(cy).min(0.0) - 8.0; // rounded square
            let mut c = [11.0, 16.0, 32.0, (1.0 - d).clamp(0.0, 1.0) * 255.0];
            for (i, h) in bars.iter().enumerate() {
                let bx = 9.0 + i as f32 * 7.6;
                if (fx - bx - 2.5).abs() < 2.6 && (fy - 32.0).abs() < h / 2.0 {
                    let t = ((fy - (32.0 - h / 2.0)) / h).clamp(0.0, 1.0);
                    c = [34.0 + (124.0 - 34.0) * t, 211.0 + (92.0 - 211.0) * t, 238.0 + (255.0 - 238.0) * t, c[3]];
                }
            }
            px[(y * n + x) * 4..][..4].copy_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, c[3] as u8]);
        }
    }
    IconData { rgba: px, width: n as u32, height: n as u32 }
}

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    FirstRun,
    Chat,
    Settings,
}

enum Dl {
    Idle,
    Running { done: u64, total: u64, verifying: bool },
    Failed(download::Fail),
}

enum Ev {
    Progress(u64, u64, bool),
    Downloaded(Result<(), download::Fail>),
    Exec { conv: u64, mid: u64, res: Result<Outcome, ExecErr> },
    Shot(std::sync::Arc<ColorImage>),
}

enum Act {
    Yes(u64, u64),
    No(u64, u64),
    CancelPending(u64),
    OpenSettings,
    Suggest(String),
    Select(u64),
    Delete(u64),
    NewChat,
    Download,
    Start,
    Back,
    ToggleSidebar,
    Theme(ThemePref),
    ClearHistory,
    AskReset,
    Reset(bool),
}

struct App {
    dir: PathBuf,
    persist: bool,
    prefs: Prefs,
    state: State,
    screen: Screen,
    cur: Option<u64>,
    input: String,
    focus_input: bool,
    llm: Option<llm::Llm>,
    fake: bool,
    thinking: Option<(u64, u64)>,
    busy: u32,
    model_override: Option<bool>,
    dl: Dl,
    tx: Sender<Ev>,
    rx: Receiver<Ev>,
    pal: Pal,
    sidebar_open: bool,
    confirm_reset: bool,
    shot: Option<Shot>,
    frame: u32,
    flow: u32,
    shot_requested: bool,
    bar_dark: Option<bool>,
    scroll_bottom: bool,
    too_old: bool,
    think_frames: u32,
    think_secs: f32,
    all_secs: f32,
    ui_secs: f32,
    ctx: Context,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, shot: Option<Shot>) -> App {
        let ctx = cc.egui_ctx.clone();
        if let Some(rs) = &cc.wgpu_render_state {
            let i = rs.adapter.get_info();
            log(&format!("graphics: {} ({:?}, {:?})", i.name, i.backend, i.device_type));
        }
        ui::install_fonts(&ctx);
        let dir = data_dir();
        let (tx, rx) = channel();
        let mut app = App {
            persist: shot.is_none(),
            prefs: Prefs::load(&dir),
            state: State::load(&dir),
            dir,
            screen: Screen::Chat,
            cur: None,
            input: String::new(),
            focus_input: true,
            llm: None,
            fake: fake_model(),
            thinking: None,
            busy: 0,
            model_override: None,
            dl: Dl::Idle,
            tx,
            rx,
            pal: Pal::new(true),
            sidebar_open: false,
            confirm_reset: false,
            shot,
            frame: 0,
            flow: 0,
            shot_requested: false,
            bar_dark: None,
            scroll_bottom: false,
            too_old: !std::is_x86_feature_detected!("avx2"),
            think_frames: 0,
            think_secs: 0.0,
            all_secs: 0.0,
            ui_secs: 0.0,
            ctx: ctx.clone(),
        };
        if !app.prefs.first_run_done {
            app.screen = Screen::FirstRun;
        }
        app.cur = app.state.convs.last().map(|c| c.id);
        if let Some(s) = &app.shot {
            let (scene, dark) = (s.scene.clone(), s.dark);
            app.fake = scene.as_deref() != Some("flow") || fake_model(); // the flow scene may use the real model
            if let Some(d) = dark {
                app.prefs.theme = if d { ThemePref::Dark } else { ThemePref::Light };
            }
            match scene.as_deref() {
                // "flow" types a sentence, answers the card and saves like a real run, but only into an explicit test folder.
                Some(s @ ("flow" | "start")) => {
                    app.persist = std::env::var_os("PCPILOT_DATA_DIR").is_some();
                    app.model_override = Some(true);
                    if s == "flow" {
                        app.prefs.first_run_done = true;
                        app.screen = Screen::Chat;
                        app.cur = None;
                    }
                }
                Some(s) => app.load_scene(s),
                None => {}
            }
        }
        app.retheme(true);
        std::thread::spawn(|| {
            let _ = start_apps(); // warm the installed-apps list
        });
        app.start_llm();
        app
    }

    fn model_ok(&self) -> bool {
        self.model_override.unwrap_or_else(|| self.prefs.model_file().exists())
    }

    fn start_llm(&mut self) {
        if self.llm.is_none() && !self.fake && !self.too_old && self.model_ok() {
            let ctx = self.ctx.clone();
            self.llm = Some(llm::Llm::spawn(self.prefs.model_file(), self.prefs.clone(), move || ctx.request_repaint()));
        }
    }

    fn retheme(&mut self, force: bool) {
        let dark = match self.prefs.theme {
            ThemePref::Dark => true,
            ThemePref::Light => false,
            ThemePref::System => !ui::system_is_light(),
        };
        if force || dark != self.pal.dark {
            self.pal = Pal::new(dark);
            ui::apply(&self.ctx, &self.pal);
        }
    }

    fn save(&self) {
        if self.persist {
            self.state.save(&self.dir);
        }
    }

    fn save_prefs(&self) {
        if self.persist {
            self.prefs.save(&self.dir);
        }
    }

    fn conv_index(&self, id: u64) -> Option<usize> {
        self.state.convs.iter().position(|c| c.id == id)
    }

    fn push(&mut self, conv: u64, who: Who, text: &str, card: Option<Card>) -> u64 {
        let id = self.state.id();
        let born = Some(self.ctx.input(|i| i.time));
        if let Some(i) = self.conv_index(conv) {
            self.state.convs[i].msgs.push(Msg { id, who, text: text.to_string(), card, rows: vec![], open_settings: false, born });
        }
        id
    }

    fn msg_mut(&mut self, conv: u64, mid: u64) -> Option<&mut Msg> {
        let i = self.conv_index(conv)?;
        self.state.convs[i].msgs.iter_mut().find(|m| m.id == mid)
    }

    fn submit(&mut self, input: &str) {
        let t = input.trim();
        if t.is_empty() || self.thinking.is_some() {
            return;
        }
        let conv = match self.cur.filter(|c| self.conv_index(*c).is_some()) {
            Some(c) => c,
            None => {
                let id = self.state.id();
                self.state.convs.push(Conv { id, title: "New chat".into(), msgs: vec![] });
                self.cur = Some(id);
                id
            }
        };
        if let Some(i) = self.conv_index(conv) {
            if self.state.convs[i].msgs.is_empty() {
                self.state.convs[i].title = text::title_from_message(t);
            }
        }
        self.push(conv, Who::User, t, None);
        if self.too_old && !self.fake {
            self.push(conv, Who::Bot, "This PC is too old to run my model. It needs a processor from about 2013 or later.", None);
        } else if !self.fake && !self.model_ok() {
            self.push(conv, Who::Bot, "I need my model first. Choose Download model below, then ask me again.", None);
        } else if self.fake {
            self.on_action(conv, llm::fake_parse(t));
        } else if let Some(l) = &self.llm {
            let req = self.state.id();
            self.thinking = Some((req, conv));
            l.ask(llm::Request { id: req, text: t.to_string(), prefs: self.prefs.clone(), now: now() });
        } else {
            self.push(conv, Who::Bot, "I am not ready yet. Give me a moment, then ask again.", None);
        }
        self.save();
    }

    fn on_action(&mut self, conv: u64, a: Action) {
        match plan(a, &self.prefs, &self.state, now()) {
            Plan::Reply(t) => {
                self.push(conv, Who::Bot, &t, None);
            }
            Plan::Disabled => {
                let m = self.push(conv, Who::Bot, "That is turned off in Settings.", None);
                if let Some(m) = self.msg_mut(conv, m) {
                    m.open_settings = true;
                }
            }
            Plan::Cancel => {
                let n = cancel_all(&mut self.state);
                self.push(conv, Who::Bot, &cancelled_text(n), None);
            }
            Plan::Card { job, title, detail, ask } => {
                if !ask && matches!(job.action, Action::SystemInfo { .. }) {
                    self.spawn_exec(conv, 0, job);
                } else {
                    let state = if ask { CardState::Asking } else { CardState::Running };
                    let mid = self.push(conv, Who::Bot, "", Some(Card { job: job.clone(), title, detail, state }));
                    if !ask {
                        self.spawn_exec(conv, mid, job);
                    }
                }
            }
        }
        self.save();
    }

    fn spawn_exec(&mut self, conv: u64, mid: u64, job: Job) {
        self.busy += 1;
        let (prefs, tx, ctx) = (self.prefs.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let res = execute(&job, &prefs);
            let _ = tx.send(Ev::Exec { conv, mid, res });
            ctx.request_repaint();
        });
    }

    fn start_download(&mut self) {
        self.dl = Dl::Running { done: 0, total: download::SIZE, verifying: false };
        let (tx, ctx, dest) = (self.tx.clone(), self.ctx.clone(), self.prefs.model_file());
        std::thread::spawn(move || {
            let r = download::download(&dest, |d, t, v| {
                let _ = tx.send(Ev::Progress(d, t, v));
                ctx.request_repaint();
            });
            let _ = tx.send(Ev::Downloaded(r));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        let replies: Vec<llm::Reply> = self.llm.as_ref().map(|l| l.rx.try_iter().collect()).unwrap_or_default();
        for r in replies {
            if let Some((req, conv)) = self.thinking.filter(|(req, _)| *req == r.id) {
                let _ = req;
                self.thinking = None;
                match r.result {
                    Ok(a) => self.on_action(conv, a),
                    Err(_) => {
                        self.push(conv, Who::Bot, "Sorry, I didn't understand that. Try saying it a different way.", None);
                        self.save();
                    }
                }
            }
        }
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Ev::Progress(done, total, verifying) => self.dl = Dl::Running { done, total, verifying },
                Ev::Downloaded(Ok(())) => {
                    self.dl = Dl::Idle;
                    self.start_llm();
                }
                Ev::Downloaded(Err(f)) => self.dl = Dl::Failed(f),
                Ev::Shot(img) => {
                    let c = self.ctx.clone();
                    self.save_shot(&img, &c);
                }
                Ev::Exec { conv, mid, res } => {
                    self.busy = self.busy.saturating_sub(1);
                    match res {
                        Ok(o) => {
                            if let Some(p) = o.pending {
                                add_pending(&mut self.state, p);
                            }
                            if o.is_answer {
                                let id = self.push(conv, Who::Bot, &o.text, None);
                                if let Some(m) = self.msg_mut(conv, id) {
                                    m.rows = o.rows;
                                }
                                if let Some(c) = self.msg_mut(conv, mid).and_then(|m| m.card.as_mut()) {
                                    c.state = CardState::Done("Done.".into());
                                }
                            } else if let Some(c) = self.msg_mut(conv, mid).and_then(|m| m.card.as_mut()) {
                                c.state = CardState::Done(o.text);
                            }
                        }
                        Err(e) => {
                            if let Some(c) = self.msg_mut(conv, mid).and_then(|m| m.card.as_mut()) {
                                c.state = CardState::Failed(e.text);
                            } else {
                                self.push(conv, Who::Bot, &e.text, None);
                            }
                        }
                    }
                    self.save();
                }
            }
        }
        let t = now();
        self.state.pending.retain(|p| p.fire_at + chrono::Duration::seconds(60) > t);
    }

    fn act(&mut self, a: Act) {
        match a {
            Act::Yes(conv, mid) => {
                let job = self.msg_mut(conv, mid).and_then(|m| m.card.as_mut()).filter(|c| c.state == CardState::Asking).map(|c| {
                    c.state = CardState::Running;
                    c.job.clone()
                });
                if let Some(j) = job {
                    self.spawn_exec(conv, mid, j);
                }
            }
            Act::No(conv, mid) => {
                if let Some(c) = self.msg_mut(conv, mid).and_then(|m| m.card.as_mut()) {
                    c.state = CardState::Cancelled;
                }
            }
            Act::CancelPending(id) => {
                if let Some(i) = self.state.pending.iter().position(|p| p.id == id) {
                    let p = self.state.pending.remove(i);
                    cancel_one(&p);
                }
            }
            Act::OpenSettings => self.screen = Screen::Settings,
            Act::Suggest(t) => {
                self.input = t;
                self.focus_input = true;
            }
            Act::Select(id) => {
                self.cur = Some(id);
                self.screen = Screen::Chat;
                self.sidebar_open = false;
            }
            Act::Delete(id) => {
                self.state.convs.retain(|c| c.id != id);
                if self.cur == Some(id) {
                    self.cur = self.state.convs.last().map(|c| c.id);
                }
            }
            Act::NewChat => {
                self.cur = None;
                self.screen = Screen::Chat;
                self.focus_input = true;
                self.sidebar_open = false;
            }
            Act::Download => self.start_download(),
            Act::Start => {
                self.prefs.first_run_done = true;
                self.save_prefs();
                self.screen = Screen::Chat;
                self.start_llm();
            }
            Act::Back => self.screen = Screen::Chat,
            Act::ToggleSidebar => self.sidebar_open = !self.sidebar_open,
            Act::Theme(t) => {
                self.prefs.theme = t;
                self.save_prefs();
                self.retheme(true);
            }
            Act::ClearHistory => {
                self.state.convs.clear();
                self.cur = None;
            }
            Act::AskReset => self.confirm_reset = true,
            Act::Reset(yes) => {
                self.confirm_reset = false;
                if yes {
                    cancel_all(&mut self.state);
                    if self.persist {
                        let _ = std::fs::remove_file(self.dir.join("prefs.json"));
                    }
                    self.prefs = Prefs { theme: self.prefs.theme, ..Prefs::default() };
                    self.screen = Screen::FirstRun;
                }
            }
        }
        self.save();
    }

    // ------------------------------------------------------------------
    // screenshot scenes
    // ------------------------------------------------------------------

    fn load_scene(&mut self, scene: &str) {
        // A fixed evening, so the screenshots read like the README demo: "Tomorrow at 04:00, in 6 hours 20 minutes".
        let t = now().date().and_hms_opt(21, 40, 0).unwrap();
        let tomorrow4 = (t.date() + chrono::Duration::days(1)).and_hms_opt(4, 0, 0).unwrap();
        self.prefs = Prefs { theme: self.prefs.theme, first_run_done: true, ..Prefs::default() };
        self.state = State::default();
        self.screen = Screen::Chat;
        let shutdown = Job { action: Action::Shutdown { when: When { at: Some("04:00".into()), in_minutes: None } }, fire_at: Some(tomorrow4), replace: false };
        let card = |state: CardState| Card {
            job: shutdown.clone(),
            title: "Shut down this PC?".into(),
            detail: format!("{} · {}", text::when_phrase(t, tomorrow4), text::humanize_duration((tomorrow4 - t).num_seconds())),
            state,
        };
        let s = &mut self.state;
        let mut conv = |s: &mut State, title: &str, msgs: Vec<(Who, &str, Option<Card>)>| {
            let id = s.id();
            let msgs = msgs.into_iter().map(|(who, text, card)| Msg { id: s.id(), who, text: text.into(), card, rows: vec![], open_settings: false, born: None }).collect();
            s.convs.push(Conv { id, title: title.into(), msgs });
        };
        let others = |s: &mut State, conv: &mut dyn FnMut(&mut State, &str, Vec<(Who, &str, Option<Card>)>)| {
            conv(s, "Restart in 30 min", vec![(Who::User, "restart in 30 min", None)]);
            conv(s, "Set volume to 40", vec![(Who::User, "set volume to 40", None)]);
            conv(s, "Open Spotify", vec![(Who::User, "open Spotify", None)]);
        };
        self.model_override = Some(true);
        let mut no_chat = false;
        match scene {
            "firstrun" | "firstrun_bottom" | "download" => {
                self.prefs.first_run_done = false;
                self.screen = Screen::FirstRun;
                self.model_override = Some(false);
                self.scroll_bottom = scene == "firstrun_bottom";
                if scene == "download" {
                    self.dl = Dl::Running { done: 468_000_000, total: download::SIZE, verifying: false };
                }
            }
            "settings" => {
                self.screen = Screen::Settings;
                self.prefs.tools.volume.enabled = false;
                self.prefs.tools.launch_app.confirm = Confirm::Allow;
                others(s, &mut conv);
            }
            "empty" => {
                others(s, &mut conv);
                no_chat = true;
            }
            "confirm" => {
                others(s, &mut conv);
                conv(s, "Shut down my pc at 4am", vec![(Who::User, "shut down my pc at 4am", None), (Who::Bot, "", Some(card(CardState::Asking)))]);
            }
            "chat" => {
                others(s, &mut conv);
                let gib = |n: f64| (n * (1u64 << 30) as f64) as u64; // Windows-style sizes: a 511 GB disk shows as 476 GB
                let disk = format!("Your C: drive is 87% full. {} free out of {}.", text::fmt_gb(gib(62.0), false), text::fmt_gb(gib(476.0), false));
                conv(s, "What's the C drive usage", vec![(Who::User, "what's the C drive usage", None), (Who::Bot, &disk, None)]);
            }
            "memory" => {
                others(s, &mut conv);
                conv(s, "What's eating my RAM", vec![(Who::User, "what's eating my RAM?", None), (Who::Bot, "Memory is 87% used: 13.4 GB of 15.3 GB. The biggest users are listed below.", None)]);
                let rows = [("Chrome", 64, 6.1), ("Rustc", 11, 2.6), ("VS Code", 15, 1.9), ("Windows memory compression", 1, 1.5), ("Windows services", 84, 1.4)];
                if let Some(m) = s.convs.last_mut().and_then(|c| c.msgs.last_mut()) {
                    m.rows = rows.iter().map(|(n, p, g)| Row { name: n.to_string(), process: n.to_string(), processes: *p, bytes: (*g * (1u64 << 30) as f64) as u64 }).collect();
                }
            }
            _ => {
                // history, pending
                others(s, &mut conv);
                let when = text::mid_sentence(&text::when_phrase(t, tomorrow4));
                let done = format!("Done. Scheduled for {when}. You can cancel it any time.");
                conv(s, "Shut down at 4am", vec![(Who::User, "shut down my PC at 4am", None), (Who::Bot, "", Some(card(CardState::Done(done))))]);
                s.pending.push(Pending { id: 1, job: shutdown.clone(), kind: Kind::Shutdown, fire_at: tomorrow4 });
            }
        }
        self.cur = if no_chat { None } else { self.state.convs.last().map(|c| c.id) };
    }

    fn drive_shot(&mut self, ctx: &Context) {
        let Some(scene) = self.shot.as_ref().map(|s| s.scene.clone()) else { return };
        self.frame += 1;
        if self.frame > 10 {
            self.all_secs += ctx.input(|i| i.unstable_dt).min(1.0);
        }
        if self.thinking.is_some() {
            self.think_frames += 1;
            self.think_secs += ctx.input(|i| i.unstable_dt);
        }
        ctx.request_repaint();
        if scene.as_deref() == Some("start") && self.frame == 3 {
            self.act(Act::Start); // what pressing Start does: saves prefs.json
        }
        if scene.as_deref() == Some("flow") {
            // scripted: type a sentence, wait for the card, press Yes, wait for Done
            if self.frame == 4 {
                self.submit("shut down at 4am");
            }
            if self.frame > 8 && self.flow == 0 {
                let asking = self.state.convs.last().and_then(|c| c.msgs.last()).and_then(|m| m.card.as_ref().map(|c| (c.state == CardState::Asking, m.id)));
                if let (Some((true, mid)), Some(conv)) = (asking, self.cur) {
                    self.act(Act::Yes(conv, mid));
                    self.flow = self.frame;
                }
            }
            if self.flow != 0 && self.frame == self.flow + 15 && std::env::var_os("PCPILOT_FLOW_CANCEL").is_some() {
                // then cancel the pending shutdown, as pressing the Cancel pill does
                if let Some(id) = self.state.pending.first().map(|p| p.id) {
                    self.act(Act::CancelPending(id));
                }
            }
            if self.flow == 0 || self.frame < self.flow + 25 {
                return;
            }
        } else if self.frame < std::env::var("PCPILOT_SHOT_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(if scene.as_deref() == Some("firstrun_bottom") { 90 } else { 12 }) {
            return; // PCPILOT_SHOT_FRAMES: run longer, to measure the frame rate
        }
        if !self.shot_requested {
            self.shot_requested = true;
            let (tx, c2) = (self.tx.clone(), ctx.clone());
            ctx.request_screenshot(move |img| {
                let _ = tx.send(Ev::Shot(img));
                c2.request_repaint();
            });
        }
    }

    fn save_shot(&mut self, img: &ColorImage, ctx: &Context) {
        let path = self.shot.as_ref().map(|s| s.path.clone()).unwrap_or_default();
        if let Some(dir) = std::path::Path::new(&path).parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let r = image::save_buffer(&path, img.as_raw(), img.width() as u32, img.height() as u32, image::ColorType::Rgba8);
        println!("{}", if r.is_ok() { format!("saved {path} ({}x{}), frames drawn while the model was thinking: {} in {:.1}s ({:.0} fps); whole run {} frames, {:.0} fps, ui() takes {:.1} ms per frame", img.width(), img.height(), self.think_frames, self.think_secs, self.think_frames as f32 / self.think_secs.max(0.01), self.frame, (self.frame as f32 - 10.0) / self.all_secs.max(0.01), self.ui_secs * 1000.0 / self.frame.max(1) as f32) } else { "could not save the screenshot".into() });
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
}

// ======================================================================
// drawing
// ======================================================================

impl eframe::App for App {
    fn ui(&mut self, root: &mut Ui, _frame: &mut eframe::Frame) {
        let t_start = std::time::Instant::now();
        let ctx = root.ctx().clone();
        self.retheme(false);
        if self.bar_dark != Some(self.pal.dark) && ui::style_title_bar(&self.pal) {
            self.bar_dark = Some(self.pal.dark); // retried each frame until the window exists
        }
        self.poll();
        self.drive_shot(&ctx);
        let p = self.pal;
        let mut acts: Vec<Act> = vec![];
        let narrow = root.available_width() < 760.0;
        if !self.state.pending.is_empty() || self.thinking.is_some() || self.busy > 0 {
            ctx.request_repaint_after(Duration::from_millis(66));
        }
        root.painter().rect_filled(root.max_rect(), 0.0, p.bg);
        match self.screen {
            Screen::FirstRun => self.first_run(root, &mut acts),
            _ => {
                if self.screen == Screen::Settings || !narrow || self.sidebar_open {
                    Panel::left("sidebar")
                        .exact_size(if narrow { 220.0 } else { 252.0 })
                        .resizable(false)
                        .show_separator_line(false)
                        .frame(Frame::new().fill(p.sidebar).inner_margin(Margin::same(14)).stroke(Stroke::new(1.0, p.border)))
                        .show(root, |ui| self.sidebar(ui, &mut acts));
                }
                CentralPanel::default().frame(Frame::new().fill(p.panel)).show(root, |ui| {
                    if self.screen == Screen::Settings {
                        self.settings(ui, &mut acts);
                    } else {
                        self.chat(ui, narrow, &mut acts);
                    }
                });
            }
        }
        self.ui_secs += t_start.elapsed().as_secs_f32();
        let had = !acts.is_empty();
        for a in acts {
            self.act(a);
        }
        if had {
            ctx.request_repaint();
        }
    }
}

impl App {
    fn sidebar(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = self.pal;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui::logo(ui, &p, 28.0, false, false);
            ui.add_space(8.0);
            ui.label(RichText::new("pcpilot").font(ui::semibold(19.0)).color(p.text));
        });
        ui.add_space(6.0);
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let h = ui.ctx().animate_value_with_time(resp.id, resp.hovered() as u8 as f32, 0.12);
        ui.painter().add(ui::violet_cyan(&p, rect.translate(vec2(0.0, -h)), 12.0, 0.9 + 0.1 * h));
        ui::icon(ui.painter(), ui::Icon::Plus, pos2(rect.left() + 26.0, rect.center().y - h), 18.0, Color32::WHITE);
        ui.painter().text(pos2(rect.left() + 46.0, rect.center().y - h), Align2::LEFT_CENTER, "New chat", ui::semibold(15.0), Color32::WHITE);
        if resp.clicked() {
            acts.push(Act::NewChat);
        }
        ui.add_space(12.0);
        ui::label_caps(ui, "Conversations", &p);
        ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 56.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for c in self.state.convs.iter().rev() {
                let active = self.cur == Some(c.id) && self.screen == Screen::Chat;
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                let h = ui.ctx().animate_value_with_time(resp.id, resp.hovered() as u8 as f32, 0.12);
                if active {
                    ui.painter().rect_filled(rect, 10.0, p.active);
                    ui.painter().rect_filled(Rect::from_min_size(rect.min + vec2(0.0, 9.0), vec2(3.0, 20.0)), 2.0, p.accent2);
                } else if h > 0.0 {
                    ui.painter().rect_filled(rect, 10.0, p.active.gamma_multiply(0.5 * h));
                }
                let (font, color) = if active { (ui::semibold(14.0), p.text) } else { (FontId::proportional(14.0), p.text2) };
                let mut job = egui::text::LayoutJob::simple(c.title.clone(), font, color, rect.width() - if resp.hovered() { 56.0 } else { 30.0 });
                job.wrap.max_rows = 1;
                job.wrap.overflow_character = Some('…');
                let g = ui.painter().layout_job(job);
                ui.painter().galley(pos2(rect.left() + 14.0, rect.center().y - g.size().y / 2.0), g, color);
                if resp.hovered() {
                    let tr = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(26.0, 26.0));
                    let tresp = ui.interact(tr, resp.id.with("del"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    ui::icon(ui.painter(), ui::Icon::Trash, tr.center(), 16.0, if tresp.hovered() { p.danger } else { p.muted });
                    if tresp.clicked() {
                        acts.push(Act::Delete(c.id));
                        continue;
                    }
                }
                if resp.clicked() {
                    acts.push(Act::Select(c.id));
                }
            }
        });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let h = ui.ctx().animate_value_with_time(resp.id, resp.hovered() as u8 as f32, 0.12);
            let fill = if self.screen == Screen::Settings { p.active } else { p.active.gamma_multiply(0.5 * h) };
            ui.painter().rect_filled(rect, 10.0, fill);
            ui::icon(ui.painter(), ui::Icon::Gear, pos2(rect.left() + 24.0, rect.center().y), 18.0, p.text2);
            ui.painter().text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, "Settings", FontId::proportional(14.0), p.text2);
            if resp.clicked() {
                acts.push(Act::OpenSettings);
            }
        });
    }

    fn chat(&mut self, ui: &mut Ui, narrow: bool, acts: &mut Vec<Act>) {
        let p = self.pal;
        let conv = self.cur.and_then(|id| self.state.convs.iter().find(|c| c.id == id)).cloned();
        Panel::top("header").exact_size(56.0).show_separator_line(false).frame(Frame::new().fill(p.header).inner_margin(Margin::symmetric(16, 0)).stroke(Stroke::new(1.0, p.border))).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                if narrow && ui::button(ui, &p, "", ui::Kind::Ghost, Some(ui::Icon::Menu)).clicked() {
                    acts.push(Act::ToggleSidebar);
                }
                let title = conv.as_ref().map_or("New chat".to_string(), |c| c.title.clone());
                ui.label(RichText::new(title).font(ui::semibold(18.0)).color(p.text));
                if dry_run() {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Dry run: nothing is really done").size(12.0).color(p.warn));
                }
            });
        });
        Panel::bottom("input").show_separator_line(false).frame(Frame::new().fill(p.panel).inner_margin(Margin { left: 20, right: 20, top: 6, bottom: 18 })).show(ui, |ui| {
            ui::centered(ui, 760.0, |ui| {
                self.pending_strip(ui, acts);
                if !self.model_ok() {
                    self.model_card(ui, acts, true);
                    ui.add_space(8.0);
                }
                self.input_bar(ui);
            });
        });
        let now_t = ui.input(|i| i.time);
        CentralPanel::default().frame(Frame::new().fill(p.panel).inner_margin(Margin::symmetric(20, 0))).show(ui, |ui| {
            let empty = conv.as_ref().is_none_or(|c| c.msgs.is_empty());
            if empty && self.thinking.is_none() {
                self.empty_state(ui, acts);
                return;
            }
            ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                ui::centered(ui, 760.0, |ui| {
                    ui.add_space(20.0);
                    ui.spacing_mut().item_spacing.y = 14.0;
                    if let Some(c) = &conv {
                        for m in &c.msgs {
                            self.message(ui, c.id, m, now_t, acts);
                        }
                    }
                    if self.thinking.is_some() || self.busy > 0 {
                        ui::card(ui, &p, p.border, p.card, false, |ui| ui::thinking_dots(ui, &p));
                    }
                    ui.add_space(8.0);
                });
            });
        });
    }

    fn empty_state(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = self.pal;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.5 - 150.0).max(8.0));
            ui::logo(ui, &p, 110.0, true, true);
            ui.add_space(8.0);
            ui.label(ui::title(text::greeting(chrono::Timelike::hour(&now())), &p));
            ui.label(ui::second("What can I do for you?", &p));
            ui.add_space(14.0);
            ui.horizontal_wrapped(|ui| {
                let chips = ["Shut down at 4am", "Open Spotify", "Set volume to 40", "Restart in 30 min"];
                let total: f32 = chips.iter().map(|c| c.chars().count() as f32 * 7.4 + 28.0 + 8.0).sum();
                ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
                for c in chips {
                    if ui::chip(ui, &p, c) {
                        acts.push(Act::Suggest(c.to_string()));
                    }
                }
            });
        });
    }

    fn message(&self, ui: &mut Ui, conv: u64, m: &Msg, now_t: f64, acts: &mut Vec<Act>) {
        let p = self.pal;
        let t = m.born.map_or(1.0, |b| ((now_t - b) / 0.3).clamp(0.0, 1.0) as f32);
        let e = 1.0 - (1.0 - t).powi(3);
        if t < 1.0 {
            ui.ctx().request_repaint();
        }
        ui.scope(|ui| {
            ui.set_opacity(e);
            ui.add_space((1.0 - e) * 12.0);
            match m.who {
                Who::User => {
                    let max_w = ui.available_width() * 0.78;
                    let g = ui.painter().layout(text::display_user_text(&m.text), FontId::proportional(15.0), Color32::WHITE, max_w - 36.0); // shown tidied; the stored text stays as typed
                    let size = g.size() + vec2(36.0, 24.0);
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
                    let rect = Rect::from_min_size(pos2(row.right() - size.x, row.top()), size);
                    if p.dark {
                        ui.painter().add(Shadow { offset: [0, 4], blur: 14, spread: 0, color: p.accent.gamma_multiply(0.25) }.as_shape(rect, 16.0));
                    }
                    ui.painter().add(ui::gradient(rect, 16.0, p.accent, p.accent.lerp_to_gamma(p.accent2, 0.8), false, 1.0));
                    ui.painter().galley(rect.min + vec2(18.0, 12.0), g, Color32::WHITE);
                }
                Who::Bot => {
                    if let Some(c) = &m.card {
                        self.confirm_card(ui, conv, m.id, c, acts);
                    } else {
                        ui.scope(|ui| {
                            ui.set_max_width(ui.available_width() * 0.88);
                            ui::card(ui, &p, p.border, p.card, false, |ui| {
                                ui.label(ui::body(&m.text, &p));
                                if !m.rows.is_empty() {
                                    ui.add_space(4.0);
                                    self.memory_rows(ui, &m.rows);
                                }
                                if m.open_settings {
                                    ui.add_space(4.0);
                                    if ui::button(ui, &p, "Open Settings", ui::Kind::Outline, Some(ui::Icon::Gear)).clicked() {
                                        acts.push(Act::OpenSettings);
                                    }
                                }
                            });
                        });
                    }
                }
            }
        });
    }

    fn memory_rows(&self, ui: &mut Ui, rows: &[Row]) {
        let p = self.pal;
        let max = rows.iter().map(|r| r.bytes).max().unwrap_or(1).max(1) as f32;
        let w = ui.available_width().max(300.0);
        for r in rows {
            let (rect, _) = ui.allocate_exact_size(vec2(w, 42.0), Sense::hover());
            let pa = ui.painter();
            let g = pa.layout_no_wrap(r.name.clone(), FontId::proportional(14.0), p.text);
            let gw = g.size().x;
            pa.galley(rect.left_top() + vec2(0.0, 2.0), g, p.text);
            if r.processes > 1 {
                pa.text(rect.left_top() + vec2(gw + 8.0, 4.0), Align2::LEFT_TOP, format!("{} processes", r.processes), FontId::proportional(12.0), p.muted);
            }
            pa.text(rect.right_top() + vec2(0.0, 2.0), Align2::RIGHT_TOP, text::fmt_gb(r.bytes, true), ui::semibold(14.0), p.text);
            let bar = Rect::from_min_size(rect.left_top() + vec2(0.0, 27.0), vec2(w, 7.0));
            pa.rect_filled(bar, 3.5, p.border);
            pa.add(ui::violet_cyan(&p, Rect::from_min_size(bar.min, vec2((w * r.bytes as f32 / max).max(7.0), 7.0)), 3.5, 1.0));
        }
    }

    fn confirm_card(&self, ui: &mut Ui, conv: u64, mid: u64, c: &Card, acts: &mut Vec<Act>) {
        let p = self.pal;
        let (border, fill) = match &c.state {
            CardState::Done(_) => (p.ok, p.card),
            CardState::Failed(_) => (p.danger, p.card),
            CardState::Cancelled => (p.border, p.card.gamma_multiply(0.7)),
            _ => (p.card_border, p.card),
        };
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width().min(560.0));
            ui::card(ui, &p, border, fill, !matches!(c.state, CardState::Cancelled), |ui| {
                ui.set_width(ui.available_width());
                match &c.state {
                    CardState::Done(t) => {
                        let (head, rest) = t.split_once(". ").map_or((t.clone(), String::new()), |(a, b)| (format!("{a}."), b.to_string()));
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                            ui::icon(ui.painter(), ui::Icon::Check, r.center(), 22.0, p.ok);
                            ui.label(RichText::new(head).font(ui::semibold(19.0)).color(p.ok));
                        });
                        if !rest.is_empty() {
                            ui.label(ui::second(&rest, &p));
                        }
                    }
                    CardState::Failed(t) => {
                        ui.label(RichText::new(&c.title).font(ui::semibold(19.0)).color(p.text));
                        ui.label(RichText::new(t).size(15.0).color(p.danger));
                    }
                    CardState::Cancelled => {
                        ui.label(RichText::new(&c.title).font(ui::semibold(19.0)).color(p.muted));
                        ui.label(ui::caption("Cancelled. Nothing was done.", &p));
                    }
                    CardState::Running => {
                        ui.label(RichText::new(&c.title).font(ui::semibold(19.0)).color(p.text));
                        ui::thinking_dots(ui, &p);
                    }
                    CardState::Asking => {
                        ui.label(RichText::new(&c.title).font(ui::semibold(19.0)).color(p.text));
                        for line in c.detail.lines() {
                            ui.label(ui::second(line, &p));
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui::button(ui, &p, "Yes", ui::Kind::Primary, None).clicked() {
                                acts.push(Act::Yes(conv, mid));
                            }
                            if ui::button(ui, &p, "Cancel", ui::Kind::Outline, None).clicked() {
                                acts.push(Act::No(conv, mid));
                            }
                        });
                    }
                }
            });
        });
    }

    fn pending_strip(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = self.pal;
        for pe in &self.state.pending {
            Frame::new().fill(p.warn_bg).stroke(Stroke::new(1.0, p.warn.gamma_multiply(0.5))).corner_radius(12).inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui::pulse_dot(ui, &p);
                    ui.label(RichText::new(pe.label(now())).size(15.0).color(p.warn));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui::pill(ui, p.warn, "Cancel") {
                            acts.push(Act::CancelPending(pe.id));
                        }
                    });
                });
            });
            ui.add_space(6.0);
        }
    }

    fn input_bar(&mut self, ui: &mut Ui) {
        let p = self.pal;
        #[allow(deprecated)]
        let id = Id::new("pcpilot_input");
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        let focused = ui.memory(|m| m.has_focus(id));
        let ring = ui.ctx().animate_bool_with_time(id.with("ring"), focused, 0.15);
        let pa = ui.painter();
        pa.add(Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if p.dark { 120 } else { 34 }) }.as_shape(rect, 18.0));
        if ring > 0.0 {
            pa.add(ui::violet_cyan(&p, rect.expand(2.0 * ring), 18.0 + 2.0 * ring, ring));
        }
        pa.rect_filled(rect, 18.0, p.input);
        pa.rect_stroke(rect, 18.0, Stroke::new(1.0, p.border.gamma_multiply(1.0 - ring)), StrokeKind::Inside);
        let te = Rect::from_min_max(rect.min + vec2(20.0, 6.0), rect.max - vec2(70.0, 6.0));
        let mut input = std::mem::take(&mut self.input);
        let edit = TextEdit::singleline(&mut input)
            .id(id)
            .frame(Frame::NONE)
            .font(FontId::proportional(16.0))
            .text_color(p.text)
            .hint_text(RichText::new("Ask pcpilot to do something...").size(16.0).color(p.muted))
            .align(Align2::LEFT_CENTER)
            .desired_width(te.width());
        let resp = ui.put(te, edit);
        if self.focus_input {
            resp.request_focus();
            self.focus_input = false;
        }
        let btn = Rect::from_center_size(pos2(rect.right() - 32.0, rect.center().y), vec2(40.0, 40.0));
        let bresp = ui.interact(btn, id.with("send"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let can = !input.trim().is_empty() && self.thinking.is_none();
        let h = ui.ctx().animate_value_with_time(id.with("sendh"), (bresp.hovered() && can) as u8 as f32, 0.12);
        let c = btn.center();
        let pa = ui.painter();
        pa.add(ui::gradient(Rect::from_center_size(c, vec2(40.0 + 2.0 * h, 40.0 + 2.0 * h)), 20.0 + h, p.accent, p.accent2, false, if can { 1.0 } else { 0.35 }));
        ui::icon(pa, ui::Icon::Send, c, 20.0, Color32::WHITE.gamma_multiply(if can { 1.0 } else { 0.8 }));
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if can && (enter || bresp.clicked()) {
            self.submit(&input);
            self.focus_input = true;
        } else {
            self.input = input;
        }
    }

    /// The download card: on the first-run screen, in Settings, and above the input when the model is missing.
    fn model_card(&self, ui: &mut Ui, acts: &mut Vec<Act>, compact: bool) {
        let p = self.pal;
        ui::card(ui, &p, p.card_border, p.card, true, |ui| {
            ui.set_width(ui.available_width());
            if self.model_ok() {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                    ui::icon(ui.painter(), ui::Icon::Check, r.center(), 22.0, p.ok);
                    ui.label(RichText::new("The model is ready.").font(ui::semibold(16.0)).color(p.ok));
                });
                return;
            }
            let wide = ui.available_width() > 460.0;
            let button = |ui: &mut Ui, label: &str, acts: &mut Vec<Act>| {
                if ui::button(ui, &p, label, ui::Kind::Primary, None).clicked() {
                    acts.push(Act::Download);
                }
            };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_max_width(if wide { ui.available_width() - 180.0 } else { ui.available_width() });
                    ui.label(RichText::new(if compact { "pcpilot needs its model" } else { "Download the model" }).font(ui::semibold(16.0)).color(p.text));
                    ui.label(RichText::new("About 1.1 GB, kept on this PC. Internet is used once, to download the model.").size(13.0).color(p.text2));
                });
                if wide {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match &self.dl {
                        Dl::Idle => button(ui, "Download model", acts),
                        Dl::Failed(_) => button(ui, "Retry", acts),
                        Dl::Running { .. } => {}
                    });
                }
            });
            match &self.dl {
                Dl::Idle if !wide => button(ui, "Download model", acts),
                Dl::Idle => {}
                Dl::Running { done, total, verifying } => {
                    ui::progress(ui, &p, *done as f32 / (*total).max(1) as f32, true);
                    let line = if *verifying { "Checking the download...".to_string() } else { format!("{} of {}", text::fmt_gb(*done, true), text::fmt_gb(*total, true)) };
                    ui.label(ui::caption(&line, &p));
                }
                Dl::Failed(f) => {
                    ui.label(RichText::new(f.message()).size(14.0).color(p.danger));
                    if !wide {
                        button(ui, "Retry", acts);
                    }
                }
            }
        });
    }

    fn first_run(&mut self, root: &mut Ui, acts: &mut Vec<Act>) {
        let p = self.pal;
        // The model download and the Start button stay in view; the tool list scrolls above them.
        Panel::bottom("fr_footer").show_separator_line(false).frame(Frame::new().fill(p.header).stroke(Stroke::new(1.0, p.border)).inner_margin(Margin::symmetric(20, 14))).show(root, |ui| {
            ui::centered(ui, 680.0, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                self.model_card(ui, acts, false);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_max_width((ui.available_width() - 110.0).max(200.0));
                        ui.label(RichText::new("pcpilot never asks for administrator rights. If Windows shows an admin prompt, it is not from pcpilot.").size(12.0).color(p.muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui::button(ui, &p, "Start", ui::Kind::Primary, None).clicked() {
                            acts.push(Act::Start);
                        }
                    });
                });
            });
        });
        // header fixed at the top, the tool list in its own scroll area, the footer below it (never overlapping)
        CentralPanel::default().frame(Frame::new().fill(p.panel).inner_margin(Margin::symmetric(20, 0))).show(root, |ui| {
            ui::centered(ui, 680.0, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui::logo(ui, &p, 46.0, false, false);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(ui::title("Welcome to pcpilot", &p));
                        ui.label(ui::second("Tell your PC what to do, in your own words.", &p));
                    });
                });
                ui.add_space(6.0);
                ui.label(ui::section("What may pcpilot do?", &p));
                let to_bottom = self.scroll_bottom;
                ui::scroll_with_fade(ui, &p, to_bottom, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.set_max_width(ui.available_width() - 12.0); // room for the scroll bar
                    ui.add_space(2.0);
                    if ui::tools_ui(ui, &p, &mut self.prefs) {
                        self.save_prefs();
                    }
                    ui.add_space(8.0);
                });
            });
        });
    }
    fn settings(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = self.pal;
        Panel::top("shdr").exact_size(56.0).show_separator_line(false).frame(Frame::new().fill(p.header).inner_margin(Margin::symmetric(16, 0)).stroke(Stroke::new(1.0, p.border))).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                if ui::button(ui, &p, "Back", ui::Kind::Ghost, Some(ui::Icon::Back)).clicked() {
                    acts.push(Act::Back);
                }
                ui.label(RichText::new("Settings").font(ui::semibold(18.0)).color(p.text));
            });
        });
        CentralPanel::default().frame(Frame::new().fill(p.panel).inner_margin(Margin::symmetric(20, 0))).show(ui, |ui| {
            ui::scroll_with_fade(ui, &p, false, |ui| {
                ui::centered(ui, 680.0, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    ui.add_space(20.0);
                    ui.label(ui::section("What pcpilot may do", &p));
                    if ui::tools_ui(ui, &p, &mut self.prefs) {
                        cancel_disabled(&mut self.state, &self.prefs);
                        self.save_prefs();
                        self.save();
                    }
                    ui.add_space(10.0);
                    ui.label(ui::section("Appearance", &p));
                    ui.horizontal(|ui| {
                        for (t, name) in [(ThemePref::System, "System"), (ThemePref::Dark, "Dark"), (ThemePref::Light, "Light")] {
                            let kind = if self.prefs.theme == t { ui::Kind::Primary } else { ui::Kind::Outline };
                            if ui::button(ui, &p, name, kind, None).clicked() {
                                acts.push(Act::Theme(t));
                            }
                        }
                    });
                    ui.add_space(10.0);
                    ui.label(ui::section("Model", &p));
                    self.model_card(ui, acts, false);
                    ui.add_space(10.0);
                    ui.label(ui::section("Your data", &p));
                    ui.label(ui::caption("Neither button deletes the model.", &p));
                    ui.horizontal(|ui| {
                        if ui::button(ui, &p, "Clear history", ui::Kind::Outline, Some(ui::Icon::Trash)).clicked() {
                            acts.push(Act::ClearHistory);
                        }
                        if ui::button(ui, &p, "Reset pcpilot", ui::Kind::Danger, None).clicked() {
                            acts.push(Act::AskReset);
                        }
                    });
                    if self.confirm_reset {
                        ui::card(ui, &p, p.danger, p.card, true, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("Reset pcpilot?").font(ui::semibold(17.0)).color(p.text));
                            ui.label(ui::second("This cancels everything pending and shows the first-run screen again. Your conversations stay.", &p));
                            ui.horizontal(|ui| {
                                if ui::button(ui, &p, "Reset pcpilot", ui::Kind::Danger, None).clicked() {
                                    acts.push(Act::Reset(true));
                                }
                                if ui::button(ui, &p, "Cancel", ui::Kind::Outline, None).clicked() {
                                    acts.push(Act::Reset(false));
                                }
                            });
                        });
                    }
                    ui.add_space(28.0);
                });
            });
        });
    }
}
