#![cfg_attr(not(test), windows_subsystem = "windows")]
#![allow(deprecated)]
//! PC Pilot (pcpilot): type what you want your PC to do. A small local model turns it into a whitelisted action.
mod actions;
mod autostart;
mod claude;
#[cfg(windows)]
mod deep;
mod download;
mod llm;
#[cfg(windows)]
mod mic;
#[cfg(windows)]
mod crashes;
#[cfg(target_os = "linux")]
mod linux;
mod linuxlog;
#[cfg(windows)]
mod netdiag;
#[cfg(windows)]
mod pill;
mod report;
mod speech;
mod text;
#[cfg(windows)]
mod voice;
#[cfg(windows)]
mod voicepack;
#[cfg_attr(target_os = "linux", path = "tray_linux.rs")]
mod tray;
mod ui;
mod when;
#[cfg(not(windows))]
mod voice_off;
#[cfg(not(windows))]
use voice_off::{voice, voicepack};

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
#[cfg(windows)]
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
    let cli = ["--parse", "--parse-batch", "--run", "--eval", "--do", "--download", "--screenshot", "--transcribe", "--hear", "--download-voice", "--voice-pack", "--claude", "--help"].iter().any(|f| args.flag(f));
    #[cfg(windows)]
    if cli {
        attach_console();
    }
    if args.flag("--screenshot") {
        let size = args.val("--size").and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))).unwrap_or((980.0, 680.0));
        let dark = args.val("--theme").map(|t| t != "light");
        let scale = args.val("--scale").and_then(|s| s.parse().ok());
        // --hover/--press/--focus <label> render that button settled in that state (one label at a time)
        let (h, p, f) = (args.val("--hover"), args.val("--press"), args.val("--focus"));
        let force = h.clone().or(p.clone()).or(f.clone()).map(|label| ui::Force { label, hover: h.is_some() || p.is_some(), press: p.is_some(), focus: f.is_some() });
        return gui(Some(Shot { path: args.val("--screenshot").unwrap_or_default(), scene: args.val("--scene"), dark, size, scale, force }), false);
    }
    if cli {
        std::process::exit(run_cli(&args));
    }
    gui(None, args.flag(autostart::FLAG));
}

const HELP: &str = "pcpilot --parse \"<text>\" [--json]\n\
pcpilot --parse-batch <file>   (one prompt per line; one JSON line per prompt; the model loads once)\n\
pcpilot --run \"<text>\" [--yes] [--json]\n\
        (add --voice to --parse or --run: the text came from a speech recogniser; spoken numbers become digits and every change asks)\n\
pcpilot --transcribe <file.wav> [--json]   (needs the voice pack; PCPILOT_VOICE_PACK and PCPILOT_VOICE_MODEL name its folders)\n\
pcpilot --hear <file.wav> [--yes] [--json]   (transcribe, then run it as a spoken request: every change asks)\n\
pcpilot --download-voice   (fetch the voice pack into its folders, each file checked against a pinned sha256)\n\
pcpilot --voice-pack --json   (what the voice pack is made of, and whether it is in place)\n\
pcpilot --claude \"<text>\" [--yes] [--json]   (what would be sent to Claude for this sentence; --yes sends it and shows the answer. It never does anything itself)\n\
pcpilot --eval\n\
pcpilot --download\n\
pcpilot --do <id>\n\
pcpilot --autostart   (what the sign-in entry runs: the window starts hidden in the tray)\n\
pcpilot --screenshot out.png [--scene NAME] [--theme dark|light] [--size 980x680] [--scale 1.25]\n\
        [--hover|--press|--focus yes|cancel|start|...]\n\
  scenes: firstrun firstrun_bottom history chat confirm pending download settings empty memory\n\
          flow start (scripted, need PCPILOT_DATA_DIR) focus (typing after Back/New chat/dismiss) disabled\n\
          anim and animmsg (give a FOLDER instead of out.png: writes frame_0..5.png)\n\
Environment: PCPILOT_DATA_DIR, PCPILOT_DRY_RUN=1, PCPILOT_FAKE_MODEL=1, PCPILOT_MODEL=<path>, ANTHROPIC_API_KEY (for --claude), PCPILOT_FAKE_CLAUDE=<text> (stands in for Claude's answer)";
/// What `--voice` heard after tidying, added to every JSON answer so a test can see it.
static HEARD: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn emit(json_mode: bool, mut v: Value, plain: &str, code: i32) -> i32 {
    if let (Some(h), Some(o)) = (HEARD.get(), v.as_object_mut()) {
        o.insert("heard".into(), json!(h));
    }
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
        return Err(("model_missing", "PC Pilot needs its model first. Open PC Pilot and choose Download model.".into(), 3));
    }
    let engine = llm::Engine::load(&path).map_err(|e| {
        log(&format!("model: {e}"));
        ("model_error", if e.contains("too old") { e } else { "I couldn't load my model. Try downloading it again.".to_string() }, 5)
    })?;
    engine.ask(text).map_err(|e| {
        log(&format!("model: {e}"));
        ("model_error", "Sorry, I didn't understand that. Try saying it a different way.".to_string(), 5)
    })
}

/// One prompt per line in, exactly one JSON line per prompt out ({"ok":true,"action":{...}}), the model loaded once.
fn parse_batch(file: &str, prefs: &Prefs) -> i32 {
    let Ok(txt) = std::fs::read_to_string(file) else { return fail(true, "bad_arguments", "I could not read that file.", 2) };
    let prompts: Vec<&str> = txt.lines().map(|l| l.trim_start_matches('\u{feff}').trim()).filter(|l| !l.is_empty()).collect();
    let engine = if fake_model() {
        None
    } else {
        let path = prefs.model_file();
        if !path.exists() {
            return fail(true, "model_missing", "PC Pilot needs its model first. Open PC Pilot and choose Download model.", 3);
        }
        match llm::Engine::load(&path) {
            Ok(e) => Some(e),
            Err(e) => {
                log(&format!("model: {e}"));
                return fail(true, "model_error", "I couldn't load my model. Try downloading it again.", 5);
            }
        }
    };
    let mut session = engine.as_ref().and_then(|e| e.session().ok());
    for p in prompts {
        let r = match (&engine, session.as_mut()) {
            (Some(e), Some(s)) => e.ask_in(s, p).map(|x| x.1),
            (None, _) => Ok(llm::fake_parse(p)),
            _ => Err("no session".to_string()),
        };
        match r {
            Ok(a) => println!("{}", json!({"ok": true, "action": a})),
            Err(e) => {
                log(&format!("model: {e}"));
                println!("{}", json!({"ok": false, "error": "Sorry, I didn't understand that. Try saying it a different way.", "code": "model_error"}));
            }
        }
    }
    0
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
        let Ok(engine) = llm::Engine::load(&prefs.model_file()) else { return fail(false, "model_missing", "PC Pilot needs its model first.", 3) };
        let r = llm::run_eval(&engine, |l| println!("{l}"));
        println!(
            "core {}/30 ({}%), all {}/{} ({}%), held-out {}/{}, switched-off tools explained {}/{}",
            r.core_hits, r.core_hits * 100 / 30, r.hits, r.total, r.hits * 100 / r.total, r.held_hits, r.held_total, r.off_hits, r.off_total
        );
        return if r.core_hits * 10 >= 27 && r.hits == r.total && r.held_hits == r.held_total && r.off_hits == r.off_total { 0 } else { 1 };
    }
    if let Some(file) = args.val("--parse-batch") {
        return parse_batch(&file, &prefs);
    }
    if args.flag("--parse") && args.val("--parse").is_none() {
        return fail(json_mode, "bad_arguments", "Missing text. Try: pcpilot --parse \"open Spotify\"", 2);
    }
    #[cfg(not(windows))]
    if args.flag("--transcribe") || args.flag("--hear") || args.flag("--voice-pack") || args.flag("--download-voice") {
        return fail(json_mode, "voice_error", "Voice isn't available on Linux yet.", 5);
    }
    #[cfg(windows)]
    if args.flag("--voice-pack") {
        let items: Vec<Value> = voicepack::ITEMS.iter().map(|i| json!({"name": i.name, "url": voicepack::url(i), "size": i.size, "sha256": i.sha256})).collect();
        return emit(json_mode, json!({"ok": true, "installed": voicepack::installed(), "total": voicepack::total(), "items": items}), &format!("{} files, {} MB, {}", items.len(), voicepack::total() / 1_048_576, if voicepack::installed() { "installed" } else { "not installed" }), 0);
    }
    #[cfg(windows)]
    if args.flag("--download-voice") {
        let mut last = 101;
        let r = voicepack::install(|done, total, verifying| {
            let pct = done * 100 / total.max(1);
            if pct != last && pct % 5 == 0 && !verifying {
                last = pct;
                println!("{pct}% ({} of {} MB)", done / 1_048_576, total / 1_048_576);
            }
        });
        return match r {
            Ok(()) => emit(json_mode, json!({"ok": true}), "The voice pack is ready.", 0),
            Err(f) => fail(json_mode, "download_failed", f.message(), 5),
        };
    }
    #[cfg(windows)]
    if let Some(wav) = args.val("--transcribe") {
        return match voice::transcribe_file(&wav) {
            Ok(h) => emit(json_mode, json!({"ok": true, "text": h.text, "partials": h.partials, "audio_s": h.audio_s, "load_ms": h.load_ms as u64, "process_s": h.process_s}), &h.text, 0),
            Err(e) => fail(json_mode, "voice_error", &e, 5),
        };
    }
    // --hear: a recording stands in for the microphone: what it says is run as a spoken request
    #[cfg(not(windows))]
    let heard: Option<String> = None;
    #[cfg(windows)]
    let heard = match args.val("--hear").map(|w| voice::transcribe_file(&w)) {
        Some(Ok(h)) => Some(h.text),
        Some(Err(e)) => return fail(json_mode, "voice_error", &e, 5),
        None => None,
    };
    // --voice: the text is what a speech recogniser wrote. Spoken numbers become digits, and everything asks first.
    let voice = args.flag("--voice") || heard.is_some();
    let tidy = |t: String| if voice { speech::normalize_spoken(&t) } else { t };
    if let Some(text) = args.val("--parse").map(tidy) {
        if voice {
            let _ = HEARD.set(text.clone());
        }
        return match parse_text(&text, &prefs) {
            Ok((raw, a)) => emit(json_mode, json!({"ok": true, "action": a}), &raw, 0),
            Err((c, t, e)) => fail(json_mode, c, &t, e),
        };
    }
    if args.flag("--claude") {
        return match args.val("--claude") {
            Some(text) => claude_cli(args, &text, &prefs, json_mode),
            None => fail(json_mode, "bad_arguments", "Missing text. Try: pcpilot --claude \"why is my pc slow\"", 2),
        };
    }
    let Some(text) = args.val("--run").or(heard).map(tidy) else { return fail(json_mode, "bad_arguments", "Missing text. Try: pcpilot --run \"open Spotify\"", 2) };
    if voice {
        let _ = HEARD.set(text.clone());
    }
    if let Some(t) = linuxlog::answer(&text) {
        return emit(json_mode, json!({"ok": true, "action": {"action": "linux_log"}, "answer": t, "executed": false}), &t, 0);
    }
    let (_, action) = match parse_text(&text, &prefs) {
        Ok(x) => x,
        Err((c, t, e)) => return fail(json_mode, c, &t, e),
    };
    let mut state = State::load(&dir);
    prefs.first_run_done = true;
    let a_json = serde_json::to_value(&action).unwrap_or_default();
    match plan_with(action, &prefs, &state, now(), voice) {
        Plan::Reply(t) => emit(json_mode, json!({"ok": true, "action": a_json, "answer": t, "executed": false}), &t, 0),
        Plan::Disabled(why) => fail(json_mode, "tool_disabled", &why, 4),
        Plan::Cancel => {
            let n = cancel_all(&mut state);
            state.save(&dir);
            let t = cancelled_text(n);
            emit(json_mode, json!({"ok": true, "action": a_json, "answer": t, "executed": true, "dry_run": dry_run(), "data": {"cancelled": n}, "commands": take_dry_log()}), &t, 0)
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
                        json!({"ok": true, "action": a_json, "confirm_text": confirm_text, "executed": true, "dry_run": dry_run(), "result": o.text, "commands": take_dry_log()})
                    };
                    emit(json_mode, v, &plain, 0)
                }
                Err(e) => fail(json_mode, e.code, &e.text, exit_for(e.code)),
            }
        }
    }
}

/// `--claude "<text>"`: what PC Pilot would send to Claude for this sentence, and with `--yes` what Claude said. It never does
/// anything itself: a proposal is shown with its confirm text, and doing it takes a normal `--run`.
fn claude_cli(args: &Args, text: &str, prefs: &Prefs, json_mode: bool) -> i32 {
    let action = match parse_text(text, prefs) {
        Ok((_, a)) => a,
        Err((c, t, e)) => return fail(json_mode, c, &t, e),
    };
    let (kind, sent) = match &action {
        Action::Nothing { say } if say != llm::TOO_FAR && say != llm::NO_LEVEL => (claude::Kind::Advise, claude::advise_text(text)),
        Action::SystemInfo { what: What::Slow | What::Network | What::AppCrashes | What::SystemCrashes, .. } => {
            // the check is read-only; its card is what Claude would explain
            match execute(&Job { action: action.clone(), fire_at: None, replace: false }, prefs) {
                Ok(Outcome { report: Some(r), .. }) => (claude::Kind::Explain, claude::explain_text(text, &r)),
                Ok(_) => return emit(json_mode, json!({"ok": true, "asked": false}), "That answer has no card to explain.", 0),
                Err(e) => return fail(json_mode, e.code, &e.text, exit_for(e.code)),
            }
        }
        _ => return emit(json_mode, json!({"ok": true, "asked": false}), "PC Pilot understood that itself, so Claude was not asked.", 0),
    };
    let kind_name = if kind == claude::Kind::Explain { "explain" } else { "advise" };
    if !args.flag("--yes") {
        let plain = format!("Would send to Claude ({}):\n{sent}\nRun again with --yes to send it.", claude::MODEL);
        return emit(json_mode, json!({"ok": true, "sent": false, "kind": kind_name, "model": claude::MODEL, "would_send": sent}), &plain, 0);
    }
    if !claude::available() {
        return fail(json_mode, "claude_key_missing", "There is no Claude key. Set ANTHROPIC_API_KEY, or save one in Settings.", 5);
    }
    match claude::ask_for_real(kind, &sent, &claude::key().unwrap_or_default()) {
        Err(e) => fail(json_mode, "claude_failed", &e, 5),
        Ok(claude::Answer::Say(t)) => emit(json_mode, json!({"ok": true, "sent": true, "kind": kind_name, "answer": t}), &t, 0),
        Ok(claude::Answer::Do(a)) => {
            let a = llm::guard(text, a); // Claude's proposal meets the same rules as the model's
            let a_json = serde_json::to_value(&a).unwrap_or_default();
            match plan_with(a, prefs, &State::load(&data_dir()), now(), true) {
                Plan::Card { title, detail, .. } => {
                    let confirm_text = text::confirm_line(&title, &detail);
                    emit(json_mode, json!({"ok": true, "sent": true, "kind": kind_name, "proposal": a_json, "confirm_text": confirm_text, "executed": false}), &format!("Claude suggested: {confirm_text}\nNothing was done. To do it, run it with --run."), 0)
                }
                Plan::Reply(t) => emit(json_mode, json!({"ok": true, "sent": true, "kind": kind_name, "proposal": a_json, "answer": t, "executed": false}), &t, 0),
                Plan::Disabled(why) => fail(json_mode, "tool_disabled", &why, 4),
                Plan::Cancel => emit(json_mode, json!({"ok": true, "sent": true, "kind": kind_name, "proposal": a_json, "executed": false}), "Claude suggested cancelling what is pending. Nothing was done.", 0),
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
    scale: Option<f32>,
    force: Option<ui::Force>,
}

/// Set by a scripted test scene that failed, so the process exits non-zero.
static EXIT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

fn gui(shot: Option<Shot>, at_sign_in: bool) {
    if shot.is_none() && tray::another_is_running(&data_dir()) {
        return; // it came forward instead
    }
    let size = shot.as_ref().map_or((980.0, 680.0), |s| s.size);
    let viewport = ViewportBuilder::default().with_app_id("pcpilot").with_title(ui::WINDOW_TITLE).with_inner_size([size.0, size.1]).with_min_inner_size([720.0, 520.0]).with_icon(window_icon());
    let mut opts = eframe::NativeOptions { viewport, ..Default::default() };
    if shot.is_some() {
        // a window nobody is looking at is throttled by vsync; screenshots should not wait for it
        opts.wgpu_options.surface.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;
    }
    // Wayland lets no app hide or place its own window, which the tray needs, so ask for X11 (XWayland) when it is there.
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()) {
        opts.event_loop_builder = Some(Box::new(|b| {
            winit::platform::x11::EventLoopBuilderExtX11::with_x11(b);
        }));
    }
    if let Err(e) = eframe::run_native(ui::WINDOW_TITLE, opts, Box::new(move |cc| Ok(Box::new(App::new(cc, shot, at_sign_in))))) {
        log(&format!("window: {e}"));
    }
    let code = EXIT.load(std::sync::atomic::Ordering::Relaxed);
    if code != 0 {
        std::process::exit(code);
    }
}

/// The window and taskbar icon: the PC Pilot mark, drawn by res/make_icon.py.
fn window_icon() -> IconData {
    let img = image::load_from_memory_with_format(include_bytes!("../res/icon-128.png"), image::ImageFormat::Png).map(|i| i.to_rgba8()).unwrap_or_default();
    IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}
#[derive(Clone, Copy, PartialEq)]
enum Screen {
    FirstRun,
    Chat,
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
enum SettingsTab {
    Permissions,
    Appearance,
    Startup,
    ModelData,
}

enum Dl {
    Idle,
    Running { done: u64, total: u64, verifying: bool },
    Failed(download::Fail),
}

enum Ev {
    Progress(u64, u64, bool),
    Downloaded(Result<(), download::Fail>),
    VoicePack(u64, u64, bool),
    VoicePackDone(Result<(), download::Fail>),
    Exec { conv: u64, mid: u64, res: Result<Outcome, ExecErr> },
    Shot(std::sync::Arc<ColorImage>),
    Frame(u32, std::sync::Arc<ColorImage>),
    /// Claude's answer to an offer; `question` is the sentence it was about.
    Claude { conv: u64, mid: u64, question: String, res: Result<claude::Answer, String> },
}

enum Act {
    Yes(u64, u64),
    No(u64, u64),
    CancelPending(u64),
    OpenSettings,
    SettingsTab(SettingsTab),
    Suggest(String),
    Select(u64),
    Delete(u64),
    NewChat,
    Download,
    DownloadVoice,
    RemoveVoice,
    Start,
    Back,
    ToggleSidebar,
    Theme(ThemePref),
    ClearHistory,
    AskReset,
    Reset(bool),
    ClaudeOffer(u64, u64),
    ClaudeSend(u64, u64),
    ClaudeCancel(u64, u64),
    /// Settings: true saves the typed key, false forgets the saved one.
    ClaudeKey(bool),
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
    t0: std::time::Instant,
    stick: u32,
    inject: Vec<Event>,
    anim_t0: Option<f32>,
    anim_next: u32,
    anim_saved: u32,
    scroll_bottom: bool,
    too_old: bool,
    think_frames: u32,
    think_secs: f32,
    all_secs: f32,
    ui_secs: f32,
    ctx: Context,
    tray: Option<tray::Tray>,
    quitting: bool,
    /// The floating button: what it shares with its window, and whether its window exists.
    #[cfg(windows)]
    pill: std::sync::Arc<pill::Shared>,
    #[cfg(windows)]
    pill_on: bool,
    /// The voice pack download (Settings).
    vdl: Dl,
    /// Listening now: the worker, and the words heard so far.
    listener: Option<voice::Listener>,
    heard: String,
    /// The next request came from speech: it always asks before it changes anything.
    voice_next: bool,
    /// Settings, Ask Claude: the key being typed, the last note about it, and whether one is saved.
    claude_key_input: String,
    claude_note: Option<String>,
    claude_has_key: bool,
    voice_req: Option<u64>,
    /// Whether PC Pilot starts at sign-in, as last read or set.
    autostart: bool,
    /// Started by the sign-in entry: frames left until the window goes to the tray (0: it stays).
    hide_in: u8,
    /// Which Settings tab is open. Not saved: Settings always opens on Permissions.
    settings_tab: SettingsTab,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, shot: Option<Shot>, at_sign_in: bool) -> App {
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
            t0: std::time::Instant::now(),
            stick: 0,
            inject: vec![],
            anim_t0: None,
            anim_next: 0,
            anim_saved: 0,
            scroll_bottom: false,
            too_old: !std::is_x86_feature_detected!("avx2"),
            think_frames: 0,
            think_secs: 0.0,
            all_secs: 0.0,
            ui_secs: 0.0,
            ctx: ctx.clone(),
            tray: None,
            quitting: false,
            #[cfg(windows)]
            pill: Default::default(),
            #[cfg(windows)]
            pill_on: false,
            vdl: Dl::Idle,
            listener: None,
            heard: String::new(),
            voice_next: false,
            claude_key_input: String::new(),
            claude_note: None,
            claude_has_key: claude::key().is_some(),
            voice_req: None,
            autostart: false,
            hide_in: 0,
            settings_tab: SettingsTab::Permissions,
        };
        if app.persist {
            app.tray = tray::start(&ctx, app.prefs.button); // no tray icon for screenshot scenes
            app.autostart = autostart::is_on();
        }
        // Hide only when there is a way back and nothing to set up. The first frame shows the window whatever we ask,
        // so hiding waits for the second.
        if at_sign_in && app.tray.is_some() && app.prefs.first_run_done {
            app.hide_in = 2;
        }
        if !app.prefs.first_run_done {
            app.screen = Screen::FirstRun;
        }
        // A new launch starts a new chat; the earlier ones stay in the sidebar. (Screenshot scenes show the last one.)
        app.cur = if app.shot.is_some() { app.state.convs.last().map(|c| c.id) } else { None };
        if let Some(s) = &app.shot {
            let (scene, dark) = (s.scene.clone(), s.dark);
            app.fake = scene.as_deref() != Some("flow") || fake_model(); // the flow scene may use the real model
            if let Some(k) = app.shot.as_ref().and_then(|s| s.scale) {
                ctx.set_pixels_per_point(k);
            }
            ui::set_force(&ctx, app.shot.as_ref().and_then(|s| s.force.clone()));
            if let Some(d) = dark {
                app.prefs.theme = if d { ThemePref::Dark } else { ThemePref::Light };
            }
            match scene.as_deref() {
                // "flow" types a sentence, answers the card and saves like a real run, but only into an explicit test folder.
                Some(s @ ("flow" | "start" | "focus")) => {
                    app.persist = std::env::var_os("PCPILOT_DATA_DIR").is_some();
                    app.model_override = Some(true);
                    if s != "start" {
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

    /// The model file is there, and did not fail to load.
    fn model_ok(&self) -> bool {
        self.model_override.unwrap_or_else(|| !self.model_failed() && self.prefs.model_file().exists())
    }

    fn model_failed(&self) -> bool {
        self.llm.as_ref().is_some_and(|l| l.loaded.get() == Some(&false))
    }

    fn start_llm(&mut self) {
        if self.llm.is_none() && !self.fake && !self.too_old && self.model_ok() {
            let ctx = self.ctx.clone();
            self.llm = Some(llm::Llm::spawn(self.prefs.model_file(), move || ctx.request_repaint()));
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
        self.stick = 40; // keep the newest message in view while it slides in
        if let Some(i) = self.conv_index(conv) {
            self.state.convs[i].msgs.push(Msg { id, who, text: text.to_string(), card, rows: vec![], report: None, ask: None, open_settings: false, born });
        }
        id
    }

    /// What the person last typed in this chat.
    fn last_user_text(&self, conv: u64) -> String {
        self.conv_index(conv).and_then(|i| self.state.convs[i].msgs.iter().rev().find(|m| m.who == Who::User)).map_or(String::new(), |m| m.text.clone())
    }

    /// Ask Claude is switched on and there is a key to use.
    fn claude_ready(&self) -> bool {
        self.prefs.claude && claude::available()
    }

    fn msg_mut(&mut self, conv: u64, mid: u64) -> Option<&mut Msg> {
        let i = self.conv_index(conv)?;
        self.state.convs[i].msgs.iter_mut().find(|m| m.id == mid)
    }

    /// The chat that is open, or a new one.
    fn current_conv(&mut self) -> u64 {
        match self.cur.filter(|c| self.conv_index(*c).is_some()) {
            Some(c) => c,
            None => {
                let id = self.state.id();
                self.state.convs.push(Conv { id, title: "New chat".into(), msgs: vec![] });
                self.cur = Some(id);
                id
            }
        }
    }

    /// A line from PC Pilot itself in the open chat (something went wrong, say).
    fn bot_say(&mut self, text: &str) {
        let conv = self.current_conv();
        self.push(conv, Who::Bot, text, None);
        self.save();
    }

    fn submit(&mut self, input: &str) {
        let voice = std::mem::take(&mut self.voice_next);
        let t = input.trim();
        if t.is_empty() || self.thinking.is_some() {
            return;
        }
        let conv = self.current_conv();
        if let Some(i) = self.conv_index(conv) {
            if self.state.convs[i].msgs.is_empty() {
                self.state.convs[i].title = text::title_from_message(t);
            }
        }
        // a pasted Linux log, or a question about Linux crash logs, is read here: the model never sees it (see linuxlog.rs)
        let log = linuxlog::answer(t);
        self.push(conv, Who::User, &if log.is_some() { linuxlog::shorten(t) } else { t.to_string() }, None);
        if let Some(a) = log {
            self.push(conv, Who::Bot, &a, None);
        } else if self.too_old && !self.fake {
            self.push(conv, Who::Bot, "This PC is too old to run my model. It needs a processor from about 2013 or later.", None);
        } else if !self.fake && !self.model_ok() {
            self.push(conv, Who::Bot, "I need my model first. Choose Download model below, then ask me again.", None);
        } else if self.fake {
            self.on_action(conv, llm::fake_parse(t), voice);
        } else if let Some(l) = &self.llm {
            let req = self.state.id();
            self.thinking = Some((req, conv));
            self.voice_req = voice.then_some(req);
            l.ask(llm::Request { id: req, text: t.to_string() });
        } else {
            self.push(conv, Who::Bot, "I am not ready yet. Give me a moment, then ask again.", None);
        }
        self.save();
    }

    fn on_action(&mut self, conv: u64, a: Action, voice: bool) {
        self.on_action_with(conv, a, voice, true);
    }

    /// `voice` makes the card always ask (a spoken request, and a proposal from Claude). `offer`: a plain refusal may carry the
    /// "Ask Claude" button; not when the action is itself Claude's proposal.
    fn on_action_with(&mut self, conv: u64, a: Action, voice: bool, offer: bool) {
        let refused = offer && matches!(&a, Action::Nothing { say } if say != llm::TOO_FAR && say != llm::NO_LEVEL);
        match plan_with(a, &self.prefs, &self.state, now(), voice) {
            Plan::Reply(t) => {
                let id = self.push(conv, Who::Bot, &t, None);
                if refused && self.claude_ready() {
                    let q = self.last_user_text(conv);
                    if let Some(m) = self.msg_mut(conv, id) {
                        m.ask = Some(claude::Offer::new(claude::Kind::Advise, &q, claude::advise_text(&q)));
                    }
                }
            }
            Plan::Disabled(why) => {
                let m = self.push(conv, Who::Bot, &why, None);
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
        if dest.exists() && dest != self.dir.join("model.gguf") {
            let _ = std::fs::rename(&dest, dest.with_extension("gguf.bad")); // a model the user picked themselves: not ours to overwrite
        }
        std::thread::spawn(move || {
            let r = download::download(&dest, |d, t, v| {
                let _ = tx.send(Ev::Progress(d, t, v));
                ctx.request_repaint();
            });
            let _ = tx.send(Ev::Downloaded(r));
            ctx.request_repaint();
        });
    }

    fn start_voice_download(&mut self) {
        self.vdl = Dl::Running { done: 0, total: voicepack::total(), verifying: false };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = voicepack::install(|d, t, v| {
                let _ = tx.send(Ev::VoicePack(d, t, v));
                ctx.request_repaint();
            });
            let _ = tx.send(Ev::VoicePackDone(r));
            ctx.request_repaint();
        });
    }

    /// Talking is on and the speech files are here.
    fn voice_ready(&self) -> bool {
        self.prefs.voice && voicepack::installed()
    }

    fn start_listening(&mut self) {
        if self.listener.is_some() || self.thinking.is_some() {
            return;
        }
        // PCPILOT_VOICE_WAV: a recording plays instead of the microphone (the test stand-in)
        let src = std::env::var_os("PCPILOT_VOICE_WAV").map_or(voice::Source::Mic, |p| voice::Source::File(p.into()));
        let ctx = self.ctx.clone();
        self.heard.clear();
        self.listener = Some(voice::Listener::start(src, move || ctx.request_repaint()));
    }

    fn poll_voice(&mut self) {
        let said: Vec<voice::Say> = match &self.listener {
            Some(l) => l.rx.try_iter().collect(),
            None => return,
        };
        for s in said {
            match s {
                voice::Say::Partial(t) => self.heard = t,
                voice::Say::Done(t) => {
                    self.listener = None;
                    self.heard.clear();
                    let t = speech::normalize_spoken(t.trim());
                    if !t.is_empty() {
                        self.voice_next = true;
                        self.submit(&t);
                        self.focus_input = true;
                    }
                    return;
                }
                voice::Say::Failed(m) => {
                    self.listener = None;
                    self.heard.clear();
                    self.bot_say(&m);
                    return;
                }
            }
        }
    }

    fn poll(&mut self) {
        self.poll_voice();
        let replies: Vec<llm::Reply> = self.llm.as_ref().map(|l| l.rx.try_iter().collect()).unwrap_or_default();
        for r in replies {
            if let Some((req, conv)) = self.thinking.filter(|(req, _)| *req == r.id) {
                let voice = self.voice_req.take() == Some(req); // a spoken request always asks
                self.thinking = None;
                match r.result {
                    Ok(a) => self.on_action(conv, a, voice),
                    Err(_) => {
                        let say = if self.model_failed() { "I couldn't load my model. Choose Download model below, then ask me again." } else { "Sorry, I didn't understand that. Try saying it a different way." };
                        self.push(conv, Who::Bot, say, None);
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
                    self.llm = None; // one that failed to load gets another go with the new file
                    self.start_llm();
                }
                Ev::Downloaded(Err(f)) => self.dl = Dl::Failed(f),
                Ev::VoicePack(done, total, verifying) => self.vdl = Dl::Running { done, total, verifying },
                Ev::VoicePackDone(Ok(())) => {
                    self.vdl = Dl::Idle;
                    self.prefs.voice = true; // they asked for the files, so talking is on; the microphone itself stays off until they press it
                    self.save_prefs();
                }
                Ev::VoicePackDone(Err(f)) => self.vdl = Dl::Failed(f),
                Ev::Shot(img) => {
                    let c = self.ctx.clone();
                    self.save_shot(&img, &c);
                }
                Ev::Frame(k, img) => {
                    let c = self.ctx.clone();
                    self.save_frame(k, &img, &c);
                }
                Ev::Claude { conv, mid, question, res } => {
                    if let Some(m) = self.msg_mut(conv, mid) {
                        m.ask = None;
                    }
                    match res {
                        Err(e) => {
                            self.push(conv, Who::Bot, &e, None);
                        }
                        Ok(claude::Answer::Say(t)) => {
                            self.push(conv, Who::Bot, &format!("Claude says: {t}"), None);
                        }
                        Ok(claude::Answer::Do(a)) => {
                            self.push(conv, Who::Bot, "Claude suggested this action. I checked it against my own rules first, and it still asks you before it does anything.", None);
                            let a = llm::guard(&question, a);
                            self.on_action_with(conv, a, true, false);
                        }
                    }
                    self.save();
                }
                Ev::Exec { conv, mid, res } => {
                    self.busy = self.busy.saturating_sub(1);
                    match res {
                        Ok(o) => {
                            if let Some(p) = o.pending {
                                add_pending(&mut self.state, p);
                            }
                            if o.is_answer {
                                // a coloured card carries the numbers, so the message is just its plain-words verdict
                                let shown = o.report.as_ref().and_then(|r| r.headline.clone()).unwrap_or_else(|| o.text.clone());
                                let question = self.last_user_text(conv);
                                let offer = o.report.as_ref().filter(|_| self.claude_ready()).map(|r| claude::Offer::new(claude::Kind::Explain, &question, claude::explain_text(&question, r)));
                                let id = self.push(conv, Who::Bot, &shown, None);
                                if let Some(m) = self.msg_mut(conv, id) {
                                    m.rows = o.rows;
                                    m.report = o.report;
                                    m.ask = offer;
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
        self.state.pending.retain(|p| p.fire_at + jiff::Span::new().seconds(60) > t);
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
            Act::CancelPending(id) => cancel_pending(&mut self.state, id),
            Act::OpenSettings => {
                self.screen = Screen::Settings;
                self.settings_tab = SettingsTab::Permissions;
            }
            Act::SettingsTab(t) => {
                self.settings_tab = t;
                self.confirm_reset = false; // leaving Model & data: don't let a hidden confirm card resurface later
            }
            Act::Suggest(t) => {
                self.input = t;
                self.focus_input = true;
            }
            Act::Select(id) => {
                self.cur = Some(id);
                self.screen = Screen::Chat;
                self.sidebar_open = false;
                self.stick = 40;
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
            Act::DownloadVoice => self.start_voice_download(),
            Act::RemoveVoice => {
                self.listener = None;
                voicepack::remove();
                self.prefs.voice = false;
                self.vdl = Dl::Idle;
                self.save_prefs();
            }
            Act::Start => {
                self.prefs.first_run_done = true;
                self.save_prefs();
                self.screen = Screen::Chat;
                self.start_llm();
            }
            Act::Back => {
                self.screen = Screen::Chat;
                self.stick = 40;
            }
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
            Act::ClaudeOffer(conv, mid) => {
                if let Some(o) = self.msg_mut(conv, mid).and_then(|m| m.ask.as_mut()) {
                    o.stage = claude::Stage::Preview; // show the exact text first; nothing is sent yet
                }
            }
            Act::ClaudeCancel(conv, mid) => {
                if let Some(m) = self.msg_mut(conv, mid) {
                    m.ask = None;
                }
            }
            Act::ClaudeSend(conv, mid) => {
                if !claude::available() {
                    if let Some(m) = self.msg_mut(conv, mid) {
                        m.ask = None;
                    }
                    let id = self.push(conv, Who::Bot, "There is no Claude key yet. Add one in Settings, then ask again.", None);
                    if let Some(m) = self.msg_mut(conv, id) {
                        m.open_settings = true;
                    }
                    return;
                }
                let offer = self.msg_mut(conv, mid).and_then(|m| m.ask.as_mut()).filter(|o| o.stage == claude::Stage::Preview).map(|o| {
                    o.stage = claude::Stage::Sending;
                    (o.kind, o.text.clone(), o.question.clone())
                });
                if let Some((kind, text, question)) = offer {
                    let (key, tx, ctx) = (claude::key().unwrap_or_default(), self.tx.clone(), self.ctx.clone());
                    std::thread::spawn(move || {
                        let res = claude::ask_for_real(kind, &text, &key);
                        let _ = tx.send(Ev::Claude { conv, mid, question, res });
                        ctx.request_repaint();
                    });
                }
            }
            Act::ClaudeKey(save) => {
                self.claude_note = Some(if save {
                    match claude::save_key(&self.dir, &self.claude_key_input) {
                        Ok(()) => {
                            self.claude_key_input.clear();
                            "The key is saved on this PC.".to_string()
                        }
                        Err(e) => e,
                    }
                } else {
                    claude::forget_key(&self.dir);
                    "The saved key is removed.".to_string()
                });
                self.claude_has_key = claude::key().is_some();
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
        if self.screen == Screen::Chat {
            self.focus_input = true; // after any click, typing goes to the input box again
        }
        self.save();
    }

    // ------------------------------------------------------------------
    // screenshot scenes
    // ------------------------------------------------------------------

    fn load_scene(&mut self, scene: &str) {
        // A fixed evening, so the screenshots read like the README demo: "Tomorrow at 04:00, in 6 hours 20 minutes".
        let t = now().date().at(21, 40, 0, 0);
        let tomorrow4 = (t.date() + jiff::Span::new().days(1)).at(4, 0, 0, 0);
        self.prefs = Prefs { theme: self.prefs.theme, first_run_done: true, ..Prefs::default() };
        self.state = State::default();
        self.screen = Screen::Chat;
        let shutdown = Job { action: Action::Shutdown { when: When { at: Some("04:00".into()), in_minutes: None } }, fire_at: Some(tomorrow4), replace: false };
        let card = |state: CardState| Card {
            job: shutdown.clone(),
            title: "Shut down this PC?".into(),
            detail: format!("{} · {}", text::when_phrase(t, tomorrow4), text::humanize_duration(tomorrow4.duration_since(t).as_secs())),
            state,
        };
        let s = &mut self.state;
        let mut conv = |s: &mut State, title: &str, msgs: Vec<(Who, &str, Option<Card>)>| {
            let id = s.id();
            let msgs = msgs.into_iter().map(|(who, text, card)| Msg { id: s.id(), who, text: text.into(), card, rows: vec![], report: None, ask: None, open_settings: false, born: None }).collect();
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
            "empty" | "animmsg" => {
                others(s, &mut conv);
                no_chat = true;
            }
            "disabled" => {
                others(s, &mut conv);
                conv(s, "Open notepad", vec![(Who::User, "open notepad", None), (Who::Bot, "Opening apps is turned off in Settings.", None)]);
                if let Some(m) = s.convs.last_mut().and_then(|c| c.msgs.last_mut()) {
                    m.open_settings = true;
                }
            }
            "confirm" | "anim" => {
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

    fn type_text(&mut self, s: &str) {
        self.inject.push(Event::Text(s.to_string()));
        for pressed in [true, false] {
            self.inject.push(Event::Key { key: Key::Enter, physical_key: Some(Key::Enter), pressed, repeat: false, modifiers: Modifiers::NONE });
        }
    }

    /// `--scene focus`: types into the real input box (as raw key events) after leaving Settings, after New chat and
    /// after dismissing a card. Every message must arrive. Exits non-zero if one is lost.
    fn focus_script(&mut self) -> bool {
        let last_card = |a: &App| a.state.convs.last().and_then(|c| c.msgs.iter().rev().find(|m| m.card.is_some()).map(|m| (c.id, m.id)));
        match self.frame {
            3 => self.act(Act::OpenSettings),
            10 => self.act(Act::Back),
            16 => self.type_text("what's the C drive usage"),
            40 => self.act(Act::NewChat),
            46 => self.type_text("how much memory am I using"),
            70 => self.type_text("shut down at 4am"),
            100 => {
                if let Some((c, m)) = last_card(self) {
                    self.act(Act::No(c, m)); // dismiss the card
                }
            }
            106 => self.type_text("restart in 30 minutes"),
            130 => self.act(Act::OpenSettings),
            136 => self.act(Act::Back),
            142 => self.type_text("cancel"),
            200 => {
                let got = self.state.convs.iter().flat_map(|c| &c.msgs).filter(|m| m.who == Who::User).count();
                println!("focus test: {got}/5 typed messages arrived");
                if got != 5 {
                    EXIT.store(1, std::sync::atomic::Ordering::Relaxed);
                }
            }
            _ => {}
        }
        self.frame < 210
    }

    /// `--scene anim` / `animmsg`: six consecutive frames of a hover transition (30 ms apart) or of a new message arriving (50 ms apart).
    fn anim_step(&mut self, ctx: &Context, scene: &str) {
        let age = self.t0.elapsed().as_secs_f32();
        if age < 0.8 {
            return; // let the scene settle first
        }
        let t0 = *self.anim_t0.get_or_insert(age);
        if self.anim_next == 0 && self.anim_saved == 0 && age - t0 < 0.001 {
            if scene == "anim" {
                ui::set_force(ctx, Some(ui::Force { label: "Yes".into(), hover: true, ..Default::default() }));
            } else {
                self.submit("shut down at 4am");
            }
        }
        let every = if scene == "anim" { 0.03 } else { 0.05 };
        let due = (((age - t0) / every) as u32 + 1).min(6);
        while self.anim_next < due {
            let k = self.anim_next;
            self.anim_next += 1;
            let (tx, c2) = (self.tx.clone(), ctx.clone());
            ctx.request_screenshot(move |img| {
                let _ = tx.send(Ev::Frame(k, img));
                c2.request_repaint();
            });
        }
    }

    fn drive_shot(&mut self, ctx: &Context) {
        let Some((scene, scale)) = self.shot.as_ref().map(|s| (s.scene.clone(), s.scale)) else { return };
        if let Some(k) = scale.filter(|k| (ctx.pixels_per_point() - k).abs() > 0.01) {
            ctx.set_pixels_per_point(k);
        }
        self.frame += 1;
        if self.frame > 10 {
            self.all_secs += ctx.input(|i| i.unstable_dt).min(1.0);
        }
        if self.thinking.is_some() {
            self.think_frames += 1;
            self.think_secs += ctx.input(|i| i.unstable_dt);
        }
        ctx.request_repaint();
        let age = self.t0.elapsed().as_secs_f32();
        match scene.as_deref() {
            Some("start") if self.frame == 3 => self.act(Act::Start), // what pressing Start does: saves prefs.json
            Some("focus") => {
                if self.focus_script() {
                    return;
                }
            }
            Some("anim" | "animmsg") => {
                self.anim_step(ctx, scene.as_deref().unwrap_or("anim"));
                return;
            }
            Some("flow") => {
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
            }
            _ => {}
        }
        // PCPILOT_SHOT_FRAMES: run longer, to measure the frame rate. The time check lets hover/scroll animations settle.
        let min_frames = std::env::var("PCPILOT_SHOT_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
        if (self.frame < min_frames || age < 0.7) && scene.as_deref() != Some("flow") {
            return;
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

    fn save_frame(&mut self, k: u32, img: &ColorImage, ctx: &Context) {
        let dir = self.shot.as_ref().map(|s| s.path.clone()).unwrap_or_default();
        let _ = std::fs::create_dir_all(&dir);
        let path = format!("{dir}/frame_{k}.png");
        let _ = image::save_buffer(&path, img.as_raw(), img.width() as u32, img.height() as u32, image::ColorType::Rgba8);
        self.anim_saved += 1;
        if self.anim_saved >= 6 {
            println!("saved 6 frames to {dir}");
            ctx.send_viewport_cmd(ViewportCommand::Close);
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
    /// Lets the scripted scenes type into the real input box.
    fn raw_input_hook(&mut self, _ctx: &Context, raw: &mut RawInput) {
        raw.events.append(&mut self.inject);
    }

    fn ui(&mut self, root: &mut Ui, frame: &mut eframe::Frame) {
        let t_start = std::time::Instant::now();
        let ctx = root.ctx().clone();
        #[cfg(not(windows))]
        let _ = frame; // only Windows needs the window's handle
        if self.hide_in > 0 {
            self.hide_in -= 1;
            if self.hide_in == 0 {
                tray::hide_own();
            } else {
                ctx.request_repaint();
            }
        }
        #[cfg(windows)]
        if tray::main_window() == 0 {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(RawWindowHandle::Win32(w)) = frame.window_handle().map(|h| h.as_raw()) {
                tray::set_main(w.hwnd.get()); // the tray and the floating button bring this window forward
            }
        }
        self.retheme(false);
        while let Some(Ok(cmd)) = self.tray.as_ref().map(|t| t.rx.try_recv()) {
            match cmd {
                tray::Cmd::Quit => {
                    self.quitting = true;
                    #[cfg(windows)]
                    self.close_pill();
                    self.tray = None; // takes the icon out of the tray
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                #[cfg(windows)]
                tray::Cmd::Button => {
                    self.prefs.button = !self.prefs.button;
                    self.save_prefs();
                    if let Some(t) = &self.tray {
                        t.set_button(self.prefs.button);
                    }
                }
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && self.tray.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose); // the X hides the window; the tray keeps PC Pilot running
            tray::hide_own();
        }
        #[cfg(windows)]
        self.pill_update(&ctx);
        ui::track_keyboard(&ctx);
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
        ui::end_frame(&ctx);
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
    /// Keeps the floating button in step with the settings. When it is on screen is decided by its own thread.
    #[cfg(windows)]
    fn pill_update(&mut self, ctx: &Context) {
        use std::sync::atomic::Ordering::Relaxed;
        if pill::take_hide() && self.prefs.button {
            // "Hide this button" in the button's own menu: the button has closed itself, now the setting follows
            self.prefs.button = false;
            self.save_prefs();
            if let Some(t) = &self.tray {
                t.set_button(false);
            }
        }
        let want = self.persist && self.prefs.button && self.prefs.first_run_done && !self.quitting;
        if want {
            let sh = self.pill.clone();
            sh.busy.store(self.thinking.is_some() || self.busy > 0, Relaxed);
            sh.dark.store(self.pal.dark, Relaxed);
            sh.still.store(!ui::motion_ok(), Relaxed);
            if !self.pill_on {
                *sh.start.lock().unwrap() = pill::start_pos(ctx.pixels_per_point(), self.prefs.button_pos);
                self.pill_on = true;
            }
            pill::open(&sh);
        } else {
            self.close_pill();
        }
    }

    /// Stops showing the button and remembers where the user left it.
    #[cfg(windows)]
    fn close_pill(&mut self) {
        if !self.pill_on {
            return;
        }
        self.pill_on = false;
        self.pill.open.store(false, std::sync::atomic::Ordering::SeqCst);
        let k = self.ctx.pixels_per_point().max(0.5);
        let at = self.pill.pos.lock().unwrap().map(|p| [p[0] as f32 / k, p[1] as f32 / k]);
        if at.is_some() && at != self.prefs.button_pos {
            self.prefs.button_pos = at;
            self.save_prefs();
        }
    }

    /// The little status light in the sidebar: green ready, amber working, red when something is missing.
    fn status(&self) -> (Color32, &'static str) {
        let p = self.pal;
        if self.too_old {
            (p.danger, "This PC is too old")
        } else if matches!(self.dl, Dl::Running { .. }) {
            (p.warn, "Downloading the model")
        } else if self.model_failed() {
            (p.danger, "Model didn't load")
        } else if !self.model_ok() {
            (p.danger, "Model missing")
        } else if !self.fake && self.llm.as_ref().is_none_or(|l| l.loaded.get().is_none()) {
            (p.warn, "Loading the model")
        } else if self.thinking.is_some() || self.busy > 0 {
            (p.warn, "Working on it")
        } else {
            (p.ok, "Model ready")
        }
    }

    fn sidebar(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = self.pal;
        ui::ambient(ui, ui.max_rect().expand(14.0), &p, 1.3, 6, self.shot.is_some());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui::logo(ui, &p, 30.0, false, false);
            ui.add_space(10.0);
            ui::label(ui, RichText::new("PC ").font(ui::semibold(19.0)).color(p.text));
            ui::label(ui, RichText::new("Pilot").size(19.0).color(p.text2));
        });
        ui.add_space(8.0);
        let w = ui.available_width();
        if ui::button_w(ui, &p, "New chat", ui::Kind::Primary, Some(ui::Icon::Plus), Some(w)).clicked() {
            acts.push(Act::NewChat);
        }
        ui.add_space(12.0);
        ui::label_caps(ui, "Conversations", &p);
        ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 84.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for c in self.state.convs.iter().rev() {
                let active = self.cur == Some(c.id) && self.screen == Screen::Chat;
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text::display_user_text(&c.title)));
                let ctx = ui.ctx().clone();
                // "Is the pointer on this row" must include the bin: egui says the row is not hovered while the bin covers
                // the pointer, so keying the bin on resp.hovered() made it vanish the moment you reached for it.
                let over = ui.rect_contains_pointer(rect);
                let h = ctx.animate_value_with_time(resp.id.with("h"), over as u8 as f32, 0.15);
                let sel = ctx.animate_value_with_time(resp.id.with("sel"), active as u8 as f32, 0.18);
                ui.painter().rect_filled(rect, 10.0, p.active.gamma_multiply((0.55 * h).max(sel)));
                // the accent bar slides in (grows from the middle) when the row is selected
                ui.painter().rect_filled(Rect::from_center_size(pos2(rect.left() + 2.5, rect.center().y), vec2(3.0, 22.0 * sel)), 2.0, p.accent_ink);
                let (font, color) = if active { (ui::semibold(14.0), p.text) } else { (FontId::proportional(14.0), p.text2.lerp_to_gamma(p.text, h)) };
                let mut job = egui::text::LayoutJob::simple(text::display_user_text(&c.title), font, color, rect.width() - if over { 56.0 } else { 30.0 });
                job.wrap.max_rows = 1;
                job.wrap.overflow_character = Some('\u{2026}');
                let g = ui.painter().layout_job(job);
                ui.painter().galley(pos2(rect.left() + 14.0, rect.center().y - g.size().y / 2.0), g, color);
                // always there (so keyboard and screen-reader users reach it too), only drawn while the pointer is on the row
                let tr = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(26.0, 26.0));
                let tresp = ui.interact(tr, resp.id.with("del"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                tresp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Delete conversation"));
                if over || tresp.has_focus() {
                    ui::icon(ui.painter(), ui::Icon::Trash, tr.center(), 16.0, if tresp.hovered() { p.danger } else { p.muted });
                }
                if tresp.clicked() {
                    acts.push(Act::Delete(c.id));
                    continue;
                }
                if resp.clicked() {
                    acts.push(Act::Select(c.id));
                }
            }
        });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Settings"));
            let h = ui.ctx().animate_value_with_time(resp.id.with("h"), resp.hovered() as u8 as f32, 0.15);
            let sel = ui.ctx().animate_value_with_time(resp.id.with("sel"), (self.screen == Screen::Settings) as u8 as f32, 0.18);
            ui.painter().rect_filled(rect, 10.0, p.active.gamma_multiply((0.55 * h).max(sel)));
            ui.painter().rect_filled(Rect::from_center_size(pos2(rect.left() + 2.5, rect.center().y), vec2(3.0, 22.0 * sel)), 2.0, p.accent_ink);
            ui::icon(ui.painter(), ui::Icon::Gear, pos2(rect.left() + 24.0, rect.center().y), 18.0, p.text2.lerp_to_gamma(p.text, h));
            ui.painter().text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, "Settings", FontId::proportional(14.0), p.text2.lerp_to_gamma(p.text, h));
            if resp.clicked() {
                acts.push(Act::OpenSettings);
            }
            ui.add_space(6.0);
            let (led, label) = self.status();
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui::led(ui, led);
                ui::label(ui, ui::caption(label, &p));
            });
        });
    }
    fn chat(&mut self, ui: &mut Ui, narrow: bool, acts: &mut Vec<Act>) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        // Typing always goes to the input box, unless a Tab-focused button has the focus.
        if ctx.memory(|m| m.focused()).is_none() {
            self.focus_input = true;
        }
        let conv = self.cur.and_then(|id| self.state.convs.iter().find(|c| c.id == id)).cloned();
        let area = ui.max_rect(); // the ambient light is drawn over the whole area from both the messages and the composer, so it has no seam
        Panel::top("header").exact_size(56.0).show_separator_line(false).frame(Frame::new().fill(p.header).inner_margin(Margin::symmetric(16, 0)).stroke(Stroke::new(1.0, p.border))).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                if narrow && ui::button(ui, &p, "", ui::Kind::Ghost, Some(ui::Icon::Menu)).clicked() {
                    acts.push(Act::ToggleSidebar);
                }
                let title = conv.as_ref().map_or("New chat".to_string(), |c| text::display_user_text(&c.title));
                ui::label(ui, RichText::new(title).font(ui::semibold(18.0)).color(p.text));
                if dry_run() {
                    ui.add_space(8.0);
                    ui::label(ui, RichText::new("Dry run: nothing is really done").size(12.0).color(p.warn));
                }
            });
        });
        Panel::bottom("input").show_separator_line(false).frame(Frame::new().fill(p.panel).inner_margin(Margin { left: 20, right: 20, top: 6, bottom: 18 })).show(ui, |ui| {
            ui::ambient(ui, area, &p, 4.7, 22, self.shot.is_some());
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
            ui::ambient(ui, area, &p, 4.7, 22, self.shot.is_some());
            let empty = conv.as_ref().is_none_or(|c| c.msgs.is_empty());
            if empty && self.thinking.is_none() {
                self.empty_state(ui, acts);
                return;
            }
            // after sending, after a reply and when coming back from Settings: show the newest message
            let go = self.stick > 0;
            ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 14.0); // keep the bubbles clear of the scroll bar
                ui::centered(ui, 760.0, |ui| {
                    ui.add_space(20.0);
                    ui.spacing_mut().item_spacing.y = 14.0;
                    if let Some(c) = &conv {
                        for m in &c.msgs {
                            self.message(ui, c.id, m, now_t, acts);
                        }
                    }
                    if self.thinking.is_some() || self.busy > 0 {
                        // just the dots: a bordered bubble around them looked like an empty message
                        ui.horizontal(|ui| {
                            ui.add_space(6.0);
                            ui::thinking_dots(ui, &p);
                        });
                    }
                    ui.add_space(8.0);
                    if go {
                        ui.scroll_to_cursor(Some(Align::BOTTOM));
                    }
                });
            });
            if go {
                self.stick -= 1;
                ctx.request_repaint();
            }
        });
    }
    fn empty_state(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = self.pal;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.5 - 150.0).max(8.0));
            ui::logo(ui, &p, 96.0, true, true);
            ui.add_space(8.0);
            ui::label(ui, ui::title(text::greeting(now().hour() as u32), &p));
            ui::label(ui, ui::second("What can I do for you?", &p));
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
        // A new answer is written out left to right, then its bars grow. Old messages (no start time) are shown whole.
        let write_secs = (m.text.chars().count() as f64 / 150.0).clamp(0.25, 1.8);
        let k = m.born.map_or(1.0, |b| ((now_t - b - 0.12) / write_secs).clamp(0.0, 1.0) as f32);
        let grow = m.born.map_or(1.0, |b| ((now_t - b - 0.12 - write_secs) / 0.7).clamp(0.0, 1.0) as f32);
        if t < 1.0 || k < 1.0 || (grow < 1.0 && (!m.rows.is_empty() || m.report.is_some())) {
            ui.ctx().request_repaint();
        }
        ui.scope(|ui| {
            ui.set_opacity(e); // new messages and cards fade in and slide up 8 px
            ui.add_space((1.0 - e) * 8.0);
            match m.who {
                Who::User => {
                    let max_w = ui.available_width() * 0.78;
                    let shown = text::display_user_text(&m.text); // shown tidied; the stored text stays as typed
                    let g = ui.painter().layout(shown.clone(), FontId::proportional(15.0), p.on_accent, max_w - 36.0);
                    let size = g.size() + vec2(36.0, 24.0);
                    let (row, rr) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
                    rr.widget_info(|| WidgetInfo::labeled(Role::Label, true, shown.clone()));
                    // it flies in from the right edge
                    let rect = Rect::from_min_size(pos2(row.right() - size.x + (1.0 - e) * 36.0, row.top()), size);
                    if p.dark {
                        ui.painter().add(Shadow { offset: [0, 4], blur: 14, spread: 0, color: p.accent.gamma_multiply(0.22 * e) }.as_shape(rect, 16.0));
                    }
                    ui.painter().add(ui::gradient(rect, 16.0, p.accent, p.accent2, false, e));
                    ui.painter().galley(rect.min + vec2(18.0, 12.0), g, p.on_accent);
                }
                Who::Bot => {
                    // the PC Pilot mark beside every answer, as the copilot apps put their logo
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let (ar, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                        ui::mark(ui.painter(), Rect::from_min_size(ar.min + vec2(0.0, 4.0), vec2(28.0, 28.0)), &p, 1.0);
                        ui.vertical(|ui| {
                            if let Some(c) = &m.card {
                                self.confirm_card(ui, conv, m.id, c, acts);
                            } else {
                                ui.set_max_width(ui.available_width() * 0.88);
                                ui::bubble(ui, &p, |ui| {
                                    ui::typed(ui, &p, &m.text, k);
                                    if k >= 1.0 && let Some(r) = &m.report {
                                        ui.add_space(10.0);
                                        ui::report_card(ui, &p, r, grow);
                                    }
                                    if k >= 1.0 && !m.rows.is_empty() {
                                        ui.add_space(4.0);
                                        if m.report.is_some() {
                                            ui::label_caps(ui, "Biggest memory users", &p);
                                        }
                                        self.memory_rows(ui, &m.rows, grow);
                                    }
                                    if k >= 1.0 && let Some(o) = &m.ask {
                                        ui.add_space(8.0);
                                        self.offer_ui(ui, conv, m.id, o, acts);
                                    }
                                    if k >= 1.0 && m.open_settings {
                                        ui.add_space(4.0);
                                        if ui::button(ui, &p, "Open Settings", ui::Kind::Outline, Some(ui::Icon::Gear)).clicked() {
                                            acts.push(Act::OpenSettings);
                                        }
                                    }
                                });
                            }
                        });
                    });
                }
            }
        });
    }
    /// The "Ask Claude" button under an answer. Pressing it shows the exact text that would be sent, with Send and Cancel;
    /// nothing leaves this PC before Send.
    fn offer_ui(&self, ui: &mut Ui, conv: u64, mid: u64, o: &claude::Offer, acts: &mut Vec<Act>) {
        let p = self.pal;
        match o.stage {
            claude::Stage::Offered => {
                let label = if o.kind == claude::Kind::Explain { "Ask Claude to explain" } else { "Ask Claude" };
                if ui::button(ui, &p, label, ui::Kind::Outline, None).clicked() {
                    acts.push(Act::ClaudeOffer(conv, mid));
                }
            }
            claude::Stage::Preview => {
                ui::card(ui, &p, p.card_border, p.card, true, |ui| {
                    ui.set_width(ui.available_width());
                    ui::label(ui, RichText::new("Send this to Claude?").font(ui::semibold(16.0)).color(p.text));
                    ui::label(ui, ui::second("Claude is an online AI service from Anthropic. Only the text below is sent: no files, no paths, no names.", &p));
                    ui::label(ui, RichText::new(&o.text).size(13.5).color(p.text));
                    ui.horizontal(|ui| {
                        if ui::button(ui, &p, "Send", ui::Kind::Primary, None).clicked() {
                            acts.push(Act::ClaudeSend(conv, mid));
                        }
                        if ui::button(ui, &p, "Cancel", ui::Kind::Outline, None).clicked() {
                            acts.push(Act::ClaudeCancel(conv, mid));
                        }
                    });
                });
            }
            claude::Stage::Sending => {
                ui::label(ui, ui::caption("Asking Claude...", &p));
            }
        }
    }

    fn memory_rows(&self, ui: &mut Ui, rows: &[Row], grow: f32) {
        let p = self.pal;
        let max = rows.iter().map(|r| r.bytes).max().unwrap_or(1).max(1) as f32;
        let w = ui.available_width().max(300.0);
        for (i, r) in rows.iter().enumerate() {
            let (rect, rr) = ui.allocate_exact_size(vec2(w, 42.0), Sense::hover());
            rr.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {}, {} process{}", r.name, text::fmt_gb(r.bytes, true), r.processes, if r.processes == 1 { "" } else { "es" })));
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
            // the bars grow in one after another, longest first
            let each = ((grow * (rows.len() as f32 + 1.5) - i as f32) / 1.5).clamp(0.0, 1.0);
            let each = 1.0 - (1.0 - each).powi(3);
            let len = (w * r.bytes as f32 / max).max(7.0) * each;
            if len >= 7.0 {
                pa.add(ui::accent_fill(&p, Rect::from_min_size(bar.min, vec2(len, 7.0)), 3.5, 1.0));
            } else if len > 0.5 {
                pa.add(ui::accent_fill(&p, Rect::from_min_size(bar.min, vec2(7.0, 7.0)), 3.5, (len / 7.0).clamp(0.0, 1.0)));
            }
        }
    }

    fn confirm_card(&self, ui: &mut Ui, conv: u64, mid: u64, c: &Card, acts: &mut Vec<Act>) {
        let p = self.pal;
        let (border, fill) = match &c.state {
            CardState::Done(_) => (p.ok, p.card),
            CardState::Failed(_) => (p.danger, p.card),
            CardState::Cancelled | CardState::Undone => (p.border, p.card.gamma_multiply(0.7)),
            _ => (p.card_border, p.card),
        };
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width().min(560.0));
            ui::card(ui, &p, border, fill, !matches!(c.state, CardState::Cancelled | CardState::Undone), |ui| {
                ui.set_width(ui.available_width());
                match &c.state {
                    CardState::Done(t) => {
                        let (head, rest) = t.split_once(". ").map_or((t.clone(), String::new()), |(a, b)| (format!("{a}."), b.to_string()));
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                            ui::icon(ui.painter(), ui::Icon::Check, r.center(), 22.0, p.ok);
                            ui::label(ui, RichText::new(head).font(ui::semibold(19.0)).color(p.ok));
                        });
                        if !rest.is_empty() {
                            ui::label(ui, ui::second(&rest, &p));
                        }
                    }
                    CardState::Failed(t) => {
                        ui::label(ui, RichText::new(&c.title).font(ui::semibold(19.0)).color(p.text));
                        ui::label(ui, RichText::new(t).size(15.0).color(p.danger));
                    }
                    CardState::Cancelled => {
                        ui::label(ui, RichText::new(&c.title).font(ui::semibold(19.0)).color(p.muted));
                        ui::label(ui, ui::caption("Cancelled. Nothing was done.", &p));
                    }
                    CardState::Undone => {
                        ui::label(ui, RichText::new(&c.title).font(ui::semibold(19.0)).color(p.muted));
                        ui::label(ui, ui::caption("Cancelled. Nothing will happen.", &p));
                    }
                    CardState::Running => {
                        ui::label(ui, RichText::new(&c.title).font(ui::semibold(19.0)).color(p.text));
                        ui::thinking_dots(ui, &p);
                    }
                    CardState::Asking => {
                        ui::label(ui, RichText::new(&c.title).font(ui::semibold(19.0)).color(p.text));
                        for line in c.detail.lines() {
                            ui::label(ui, ui::second(line, &p));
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
                    ui::label(ui, RichText::new(pe.label(now())).size(15.0).color(p.warn));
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

    /// What the input bar becomes while PC Pilot is listening: a light that follows your voice, the words so far, and Stop and Discard.
    fn listening_bar(&mut self, ui: &mut Ui) {
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        let rect = ui::snap(&ctx, rect);
        let level = self.listener.as_ref().map_or(0.0, |l| f32::from_bits(l.level.load(std::sync::atomic::Ordering::Relaxed)));
        let t = ui.input(|i| i.time) as f32;
        let pa = ui.painter();
        pa.add(Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if p.dark { 120 } else { 34 }) }.as_shape(rect, 18.0));
        pa.add(ui::accent_fill(&p, rect.expand(2.0), 20.0, 1.0));
        pa.rect_filled(rect, 18.0, p.input);
        ui::listening_orb(pa, &p, pos2(rect.left() + 34.0, rect.center().y), level, t);
        let area = Rect::from_min_max(pos2(rect.right() - 262.0, rect.top() + 9.0), pos2(rect.right() - 12.0, rect.bottom() - 9.0));
        let (mut stop, mut discard) = (false, ui.input(|i| i.key_pressed(Key::Escape)));
        ui.scope_builder(UiBuilder::new().max_rect(area).layout(Layout::right_to_left(Align::Center)), |ui| {
            stop = ui::button(ui, &p, "Stop listening", ui::Kind::Primary, None).clicked();
            discard |= ui::button(ui, &p, "Discard", ui::Kind::Outline, None).clicked();
        });
        let words = Rect::from_min_max(pos2(rect.left() + 68.0, rect.top()), pos2(area.left() - 10.0, rect.bottom()));
        let shown = if self.heard.is_empty() {
            RichText::new("Listening...").size(16.0).color(p.muted)
        } else {
            let tail: String = self.heard.chars().rev().take(46).collect::<Vec<_>>().into_iter().rev().collect(); // the newest words
            RichText::new(if tail.chars().count() < self.heard.chars().count() { format!("...{}", tail.trim_start()) } else { tail }).size(16.0).color(p.text)
        };
        ui.scope_builder(UiBuilder::new().max_rect(words).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui::label(ui, shown);
        });
        if discard {
            self.listener = None; // dropping it throws the speech away
            self.heard.clear();
        } else if stop {
            if let Some(l) = &self.listener {
                l.finish();
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }

    fn input_bar(&mut self, ui: &mut Ui) {
        if self.listener.is_some() {
            return self.listening_bar(ui);
        }
        let p = self.pal;
        let ctx = ui.ctx().clone();
        let id = Id::new("pcpilot_input");
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        let rect = ui::snap(&ctx, rect);
        let focused = ui.memory(|m| m.has_focus(id));
        let ring = ctx.animate_bool_with_time(id.with("ring"), focused, 0.15);
        let pa = ui.painter();
        pa.add(Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if p.dark { 120 } else { 34 }) }.as_shape(rect, 18.0));
        if ring > 0.0 {
            pa.add(ui::accent_fill(&p, rect.expand(2.0 * ring), 18.0 + 2.0 * ring, ring));
        }
        pa.rect_filled(rect, 18.0, p.input);
        pa.rect_stroke(rect, 18.0, Stroke::new(ui::px(&ctx), p.card_border.gamma_multiply(1.0 - ring)), StrokeKind::Inside);
        let mic = self.voice_ready();
        let te = Rect::from_min_max(rect.min + vec2(20.0, 6.0), rect.max - vec2(if mic { 120.0 } else { 70.0 }, 6.0));
        let mut input = std::mem::take(&mut self.input);
        let edit = TextEdit::singleline(&mut input)
            .id(id)
            .frame(Frame::NONE)
            .font(FontId::proportional(16.0))
            .text_color(p.text)
            .hint_text(RichText::new("Ask PC Pilot to do something...").size(16.0).color(p.muted))
            .align(Align2::LEFT_CENTER)
            .desired_width(te.width());
        let resp = ui.put(te, edit).accessible_name("Message");
        if self.focus_input {
            resp.request_focus();
            self.focus_input = false;
        }
        let btn = Rect::from_center_size(pos2(rect.right() - 32.0, rect.center().y), vec2(40.0, 40.0));
        let bresp = ui.interact(btn, id.with("send"), Sense::click());
        let can = !input.trim().is_empty() && self.thinking.is_none();
        let bresp = if can { bresp.on_hover_cursor(CursorIcon::PointingHand) } else { bresp };
        bresp.widget_info(|| WidgetInfo::labeled(Role::Button, can, "Send"));
        let ease = |t: f32| 1.0 - (1.0 - t) * (1.0 - t);
        let h = ease(ctx.animate_value_with_time(id.with("sendh"), (bresp.hovered() && can) as u8 as f32, 0.15));
        let pr = ctx.animate_value_with_time(id.with("sendp"), (bresp.is_pointer_button_down_on() && can) as u8 as f32, 0.08);
        let r = Rect::from_center_size(btn.center() + vec2(0.0, -h), btn.size() * (1.0 - 0.06 * pr));
        let pa = ui.painter();
        let a = if can { 1.0 } else { 0.35 };
        if can {
            pa.add(Shadow { offset: [0, 3], blur: (8.0 + 10.0 * h) as u8, spread: 0, color: p.accent.gamma_multiply(0.12 + 0.38 * h) }.as_shape(r, 20.0));
        }
        let tune = |c: Color32| c.lerp_to_gamma(Color32::WHITE, 0.12 * h).lerp_to_gamma(Color32::BLACK, 0.16 * pr);
        pa.add(ui::gradient(r, 20.0, tune(p.accent), tune(p.accent2), false, a));
        ui::icon(pa, ui::Icon::Send, r.center(), 20.0, p.on_accent.gamma_multiply(a.max(0.6)));
        if mic {
            // the microphone button, left of Send
            let mb = Rect::from_center_size(pos2(rect.right() - 80.0, rect.center().y), vec2(40.0, 40.0));
            let can_talk = self.thinking.is_none() && (self.fake || self.model_ok());
            let mresp = ui.interact(mb, id.with("mic"), Sense::click());
            let mresp = if can_talk { mresp.on_hover_cursor(CursorIcon::PointingHand) } else { mresp };
            mresp.widget_info(|| WidgetInfo::labeled(Role::Button, can_talk, "Speak"));
            let mh = ease(ctx.animate_value_with_time(id.with("mich"), (mresp.hovered() && can_talk) as u8 as f32, 0.15));
            let pa = ui.painter();
            pa.circle_filled(mb.center(), 20.0, p.active.gamma_multiply(0.4 + 0.6 * mh));
            pa.circle_stroke(mb.center(), 19.5, Stroke::new(ui::px(&ctx), p.card_border.lerp_to_gamma(p.focus, mh)));
            ui::icon(pa, ui::Icon::Mic, mb.center(), 20.0, p.text2.lerp_to_gamma(p.accent2, mh).gamma_multiply(if can_talk { 1.0 } else { 0.4 }));
            if mresp.clicked() && can_talk {
                self.start_listening();
            }
        }
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if can && (enter || bresp.clicked()) {
            self.submit(&input);
            self.focus_input = true;
        } else {
            self.input = input;
        }
    }
    /// Settings, Ask Claude: the switch and the key. Off by default; nothing is sent without Send on a card that shows the text.
    fn claude_card(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = self.pal;
        ui::card(ui, &p, p.card_border, p.card, true, |ui| {
            ui.set_width(ui.available_width());
            ui::label(ui, RichText::new("Ask Claude").font(ui::semibold(16.0)).color(p.text));
            ui::label(ui, RichText::new("Claude is an online AI service from Anthropic. When this is on, a button under an answer lets you ask Claude to explain it, or for a second opinion when PC Pilot cannot do something. Nothing is sent until you press Send, and you see the exact text first: what you typed, or the numbers from a check. Never files, paths or your name. It uses your own Anthropic key and is billed to you.").size(14.0).color(p.text2));
            let mut on = self.prefs.claude;
            if ui::toggle(ui, &p, &mut on, "Ask Claude").changed() {
                self.prefs.claude = on;
                self.save_prefs();
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut self.claude_key_input).password(true).hint_text("Paste your Anthropic API key").desired_width(300.0));
                if ui::button(ui, &p, "Save key", ui::Kind::Outline, None).clicked() {
                    acts.push(Act::ClaudeKey(true));
                }
                if self.claude_has_key && ui::button(ui, &p, "Remove key", ui::Kind::Outline, None).clicked() {
                    acts.push(Act::ClaudeKey(false));
                }
            });
            let note = match (&self.claude_note, self.claude_has_key) {
                (Some(n), _) => n.clone(),
                (None, true) => "A key is ready to use.".to_string(),
                (None, false) => "There is no key yet. You can also set the ANTHROPIC_API_KEY variable.".to_string(),
            };
            ui::label(ui, ui::caption(&note, &p));
        });
    }

    /// Settings, Voice: the one-time download of the speech files, then the switch.
    fn voice_card(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = self.pal;
        if voicepack::installed() {
            let mut on = self.prefs.voice;
            if ui::voice_row(ui, &p, &mut on) {
                self.prefs.voice = on;
                self.save_prefs();
            }
            if ui::button(ui, &p, "Remove voice files", ui::Kind::Outline, None).clicked() {
                acts.push(Act::RemoveVoice);
            }
            return;
        }
        ui::card(ui, &p, p.card_border, p.card, true, |ui| {
            ui.set_width(ui.available_width());
            let wide = ui.available_width() > 460.0;
            let button = |ui: &mut Ui, label: &str, acts: &mut Vec<Act>| {
                if ui::button(ui, &p, label, ui::Kind::Primary, None).clicked() {
                    acts.push(Act::DownloadVoice);
                }
            };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_max_width(if wide { ui.available_width() - 200.0 } else { ui.available_width() });
                    ui::label(ui, RichText::new("Talk to PC Pilot").font(ui::semibold(16.0)).color(p.text));
                    ui::label(ui, RichText::new("Say what you want instead of typing it. This needs a one-time download of about 240 MB (the speech files, from GitHub). What you say is turned into text on this PC and never sent anywhere.").size(13.0).color(p.text2));
                });
                if wide {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match &self.vdl {
                        Dl::Idle => button(ui, "Download voice pack", acts),
                        Dl::Failed(_) => button(ui, "Retry", acts),
                        Dl::Running { .. } => {}
                    });
                }
            });
            match &self.vdl {
                Dl::Idle if !wide => button(ui, "Download voice pack", acts),
                Dl::Idle => {}
                Dl::Running { done, total, verifying } => {
                    ui::progress(ui, &p, *done as f32 / (*total).max(1) as f32, true);
                    let line = if *verifying { "Checking the download...".to_string() } else { format!("{} of {} MB", done / 1_048_576, total / 1_048_576) };
                    ui::label(ui, ui::caption(&line, &p));
                }
                Dl::Failed(f) => {
                    ui::label(ui, RichText::new(f.voice_message()).size(14.0).color(p.danger));
                    if !wide {
                        button(ui, "Retry", acts);
                    }
                }
            }
        });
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
                    ui::label(ui, RichText::new("The model is ready.").font(ui::semibold(16.0)).color(p.ok));
                });
                return;
            }
            let (wide, failed) = (ui.available_width() > 460.0, self.model_failed());
            let button = |ui: &mut Ui, label: &str, acts: &mut Vec<Act>| {
                if ui::button(ui, &p, label, ui::Kind::Primary, None).clicked() {
                    acts.push(Act::Download);
                }
            };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_max_width(if wide { ui.available_width() - 180.0 } else { ui.available_width() });
                    ui::label(ui, RichText::new(if failed { "PC Pilot couldn't load its model" } else if compact { "PC Pilot needs its model" } else { "Download the model" }).font(ui::semibold(16.0)).color(p.text));
                    ui::label(ui, RichText::new(if failed { "Close some apps and start PC Pilot again, or download the model again (about 1.1 GB)." } else { "About 1.1 GB, kept on this PC. Internet is used once, to download the model." }).size(13.0).color(p.text2));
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
                    ui::label(ui, ui::caption(&line, &p));
                }
                Dl::Failed(f) => {
                    ui::label(ui, RichText::new(f.message()).size(14.0).color(p.danger));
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
                // PC Pilot has nothing to answer with until it has its model, so Start waits for it
                let ready = self.fake || self.model_ok();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_max_width((ui.available_width() - 110.0).max(200.0));
                        if !ready {
                            ui::label(ui, RichText::new("Download the model first, then press Start.").size(12.5).color(p.warn));
                        }
                        let promise = if cfg!(windows) { "PC Pilot never asks for administrator rights. If Windows shows an admin prompt, it is not from PC Pilot." } else { "PC Pilot never asks for your password. If you are asked for one, it is not from PC Pilot." };
                        ui::label(ui, RichText::new(promise).size(12.0).color(p.muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(ready, |ui| {
                            if ui::button(ui, &p, "Start", ui::Kind::Primary, None).on_disabled_hover_text("Download the model first").clicked() {
                                acts.push(Act::Start);
                            }
                        });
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
                        ui::label(ui, ui::title("Welcome to PC Pilot", &p));
                        ui::label(ui, ui::second("Tell your PC what to do, in your own words.", &p));
                    });
                });
                ui.add_space(6.0);
                ui::label(ui, ui::section("What may PC Pilot do?", &p));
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
                ui::label(ui, RichText::new("Settings").font(ui::semibold(18.0)).color(p.text));
            });
        });
        Panel::top("stabs").show_separator_line(false).frame(Frame::new().fill(p.header).inner_margin(Margin::symmetric(16, 10)).stroke(Stroke::new(1.0, p.border))).show(ui, |ui| {
            ui::centered(ui, 680.0, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (t, name) in [
                        (SettingsTab::Permissions, "Permissions"),
                        (SettingsTab::Appearance, "Appearance"),
                        (SettingsTab::Startup, "Startup"),
                        (SettingsTab::ModelData, "Model & data"),
                    ] {
                        let kind = if self.settings_tab == t { ui::Kind::Primary } else { ui::Kind::Outline };
                        if ui::button(ui, &p, name, kind, None).clicked() {
                            acts.push(Act::SettingsTab(t));
                        }
                    }
                });
            });
        });
        CentralPanel::default().frame(Frame::new().fill(p.panel).inner_margin(Margin::symmetric(20, 0))).show(ui, |ui| {
            ui::scroll_with_fade(ui, &p, false, |ui| {
                ui::centered(ui, 680.0, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    ui.add_space(14.0);
                    match self.settings_tab {
                        SettingsTab::Permissions => {
                            ui::label(ui, ui::section("What PC Pilot may do", &p));
                            if ui::tools_ui(ui, &p, &mut self.prefs) {
                                cancel_disabled(&mut self.state, &self.prefs);
                                self.save_prefs();
                                self.save();
                            }
                        }
                        SettingsTab::Appearance => {
                            ui::label(ui, ui::section("Appearance", &p));
                            ui.horizontal(|ui| {
                                for (t, name) in [(ThemePref::System, "System"), (ThemePref::Dark, "Dark"), (ThemePref::Light, "Light")] {
                                    let kind = if self.prefs.theme == t { ui::Kind::Primary } else { ui::Kind::Outline };
                                    if ui::button(ui, &p, name, kind, None).clicked() {
                                        acts.push(Act::Theme(t));
                                    }
                                }
                            });
                        }
                        SettingsTab::Startup => {
                            ui::label(ui, ui::section("Startup", &p));
                            #[cfg(windows)]
                            {
                                let mut on = self.prefs.button;
                                if ui::switch_row(ui, &p, &mut on, "Floating button", "A small button over your other windows. Click it to open PC Pilot, drag it to move it.") {
                                    self.prefs.button = on;
                                    self.save_prefs();
                                    if let Some(t) = &self.tray {
                                        t.set_button(on);
                                    }
                                }
                                ui.add_space(6.0);
                            }
                            let mut on = self.autostart;
                            if ui::switch_row(ui, &p, &mut on, "Start PC Pilot when I sign in", "It starts out of the way in the tray, ready when you want it.") {
                                match autostart::set(on) {
                                    Ok(()) => self.autostart = on,
                                    Err(e) => log(&format!("start at sign-in: {e}")),
                                }
                            }
                        }
                        SettingsTab::ModelData => {
                            ui::label(ui, ui::section("Model", &p));
                            self.model_card(ui, acts, false);
                            ui.add_space(10.0);
                            #[cfg(windows)]
                            {
                                ui::label(ui, ui::section("Voice", &p));
                                self.voice_card(ui, acts);
                                ui.add_space(10.0);
                            }
                            ui::label(ui, ui::section("Claude (optional)", &p));
                            self.claude_card(ui, acts);
                            ui.add_space(10.0);
                            ui::label(ui, ui::section("Your data", &p));
                            ui::label(ui, ui::caption("Neither button deletes the model.", &p));
                            ui.horizontal(|ui| {
                                if ui::button(ui, &p, "Clear history", ui::Kind::Outline, Some(ui::Icon::Trash)).clicked() {
                                    acts.push(Act::ClearHistory);
                                }
                                if ui::button(ui, &p, "Reset PC Pilot", ui::Kind::Danger, None).clicked() {
                                    acts.push(Act::AskReset);
                                }
                            });
                            if self.confirm_reset {
                                ui::card(ui, &p, p.danger, p.card, true, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui::label(ui, RichText::new("Reset PC Pilot?").font(ui::semibold(17.0)).color(p.text));
                                    ui::label(ui, ui::second("This cancels everything pending and shows the first-run screen again. Your conversations stay.", &p));
                                    ui.horizontal(|ui| {
                                        if ui::button(ui, &p, "Reset PC Pilot", ui::Kind::Danger, None).clicked() {
                                            acts.push(Act::Reset(true));
                                        }
                                        if ui::button(ui, &p, "Cancel", ui::Kind::Outline, None).clicked() {
                                            acts.push(Act::Reset(false));
                                        }
                                    });
                                });
                            }
                        }
                    }
                    ui.add_space(28.0);
                });
            });
        });
    }
}
