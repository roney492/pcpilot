//! What pcpilot can do: the action whitelist, prefs, grammar, scheduling, execution and saved state.
//! `execute()` is the only code that starts a process or changes the PC.
use crate::text;
use jiff::civil::{DateTime, Time};
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[cfg(windows)]
use std::collections::HashMap;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::{fs, io};

// ---------- paths and small helpers ----------

pub fn data_dir() -> PathBuf {
    std::env::var_os("PCPILOT_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("pcpilot"))
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

pub fn dry_run() -> bool {
    std::env::var("PCPILOT_DRY_RUN").is_ok_and(|v| v == "1")
}

/// What a dry run would have done, kept so `--run --json` can report it on stdout.
static DRY_LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub fn take_dry_log() -> Vec<String> {
    std::mem::take(&mut *DRY_LOG.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Technical detail goes here (stderr and a log file), never to the screen.
pub fn log(line: &str) {
    eprintln!("{line}");
    if line.starts_with("DRY RUN") {
        DRY_LOG.lock().unwrap_or_else(|e| e.into_inner()).push(line.lines().next().unwrap_or("").to_string());
    }
    use io::Write;
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(data_dir().join("pcpilot.log")) {
        let _ = writeln!(f, "{} {line}", ZonedDateTime::now().strftime("%Y-%m-%d %H:%M:%S"));
    }
}

pub fn now() -> DateTime {
    ZonedDateTime::now().datetime().with().subsec_nanosecond(0).build().unwrap_or_default()
}

/// Runs a program without a shell, a console window or model text on a command line.
pub(crate) fn run(exe: &str, args: &[&str]) -> Result<(), String> {
    if dry_run() {
        log(&format!("DRY RUN: {exe} {}", args.join(" ")));
        return Ok(());
    }
    let mut cmd = Command::new(exe);
    cmd.args(args);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let out = cmd.output().map_err(|e| e.to_string())?;
    // explorer.exe reports exit code 1 even when it did what it was asked
    if out.status.success() || exe == "explorer.exe" {
        Ok(())
    } else {
        Err(format!("{} {}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_string())
    }
}

// ---------- the actions ----------

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct When {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_minutes: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Disk,
    Memory,
    Battery,
    BootTime,
    TopMemory,
    /// Why the internet is slow or down, or why Wi-Fi will not connect.
    Network,
    /// Which apps are using the network.
    TopNetwork,
    /// Which apps crashed or froze, and why: from the Windows event log.
    AppCrashes,
    /// Whether the PC blue screened or shut down unexpectedly, when and why.
    SystemCrashes,
    /// Why the PC feels slow: CPU, memory, disk space and the last restart, each judged in plain words.
    Slow,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Shutdown { #[serde(flatten)] when: When },
    Restart { #[serde(flatten)] when: When },
    Sleep { #[serde(flatten)] when: When },
    LaunchApp { app: String, #[serde(flatten)] when: When },
    /// Stops a running program by name. Always asks first.
    CloseApp { app: String, #[serde(flatten)] when: When },
    OpenUrl { url: String, #[serde(flatten)] when: When },
    SetVolume { level: u8, #[serde(flatten)] when: When },
    SystemInfo {
        what: What,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        drive: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<u32>,
        /// The program a crash question is about ("why did chrome crash").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    Cancel,
    #[serde(rename = "none")]
    Nothing { #[serde(default)] say: String },
}

impl Action {
    fn when(&self) -> Option<&When> {
        match self {
            Action::Shutdown { when } | Action::Restart { when } | Action::Sleep { when } => Some(when),
            Action::LaunchApp { when, .. } | Action::CloseApp { when, .. } | Action::OpenUrl { when, .. } | Action::SetVolume { when, .. } => Some(when),
            _ => None,
        }
    }
    pub fn when_mut(&mut self) -> Option<&mut When> {
        match self {
            Action::Shutdown { when } | Action::Restart { when } | Action::Sleep { when } => Some(when),
            Action::LaunchApp { when, .. } | Action::CloseApp { when, .. } | Action::OpenUrl { when, .. } | Action::SetVolume { when, .. } => Some(when),
            _ => None,
        }
    }
}

/// An action with its resolved time. This is what a confirm card or a pending item holds.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Job {
    pub action: Action,
    pub fire_at: Option<DateTime>,
    /// A shutdown is already pending: abort it first.
    #[serde(default)]
    pub replace: bool,
}

// ---------- prefs ----------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Confirm {
    #[default]
    Ask,
    Allow,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ToolPref {
    pub enabled: bool,
    #[serde(default)]
    pub confirm: Confirm,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ThemePref {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Tools {
    pub power: ToolPref,
    pub launch_app: ToolPref,
    pub open_url: ToolPref,
    pub volume: ToolPref,
    pub schedule: ToolPref,
    #[serde(default = "info_default")]
    pub system_info: ToolPref,
    /// Added in 0.2.0: older prefs files get it switched on. It always asks, whatever `confirm` says.
    #[serde(default = "close_default")]
    pub close_app: ToolPref,
}

fn close_default() -> ToolPref {
    ToolPref { enabled: true, confirm: Confirm::Ask }
}

fn info_default() -> ToolPref {
    ToolPref { enabled: true, confirm: Confirm::Allow } // read-only, so no card by default
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Prefs {
    pub schema: u32,
    pub first_run_done: bool,
    pub model_path: Option<PathBuf>,
    pub tools: Tools,
    #[serde(default)]
    pub theme: ThemePref,
    /// Added in 0.3.0: the small floating button over other windows. On for older files too.
    #[serde(default = "yes")]
    pub button: bool,
    /// Where the user left the floating button (screen points); none until it has been moved.
    #[serde(default)]
    pub button_pos: Option<[f32; 2]>,
    /// Added in 0.5.0: talk to PC Pilot. Off until the user switches it on (it needs the voice pack too).
    #[serde(default)]
    pub voice: bool,
    /// Added in 0.7.0: the optional second opinion from Claude (claude.rs). Off until the user switches it on and gives a key.
    #[serde(default)]
    pub claude: bool,
}

fn yes() -> bool {
    true
}

impl Default for Prefs {
    fn default() -> Self {
        let on = ToolPref { enabled: true, confirm: Confirm::Ask };
        Prefs {
            schema: 1,
            first_run_done: false,
            model_path: None,
            tools: Tools { power: on, launch_app: on, open_url: on, volume: on, schedule: on, system_info: info_default(), close_app: close_default() },
            theme: ThemePref::System,
            button: true,
            button_pos: None,
            voice: false,
            claude: false,
        }
    }
}

impl Prefs {
    /// Missing, unparseable or unknown-schema files give the defaults (and so the first-run screen).
    pub fn load(dir: &Path) -> Prefs {
        let p = dir.join("prefs.json");
        let Ok(txt) = fs::read_to_string(&p) else { return Prefs::default() };
        // Notepad and PowerShell's -Encoding utf8 write a byte order mark; that is still a valid file
        match serde_json::from_str::<Prefs>(txt.trim_start_matches('\u{feff}')) {
            Ok(x) if x.schema == 1 => x,
            _ => {
                let _ = fs::rename(&p, dir.join("prefs.json.bad"));
                Prefs::default()
            }
        }
    }

    pub fn save(&self, dir: &Path) {
        if let Err(e) = write_atomic(&dir.join("prefs.json"), &serde_json::to_vec_pretty(self).unwrap_or_default()) {
            log(&format!("could not save prefs: {e}"));
        }
    }

    pub fn model_file(&self) -> PathBuf {
        let from_env = std::env::var_os("PCPILOT_MODEL").map(PathBuf::from); // test hook: a model kept elsewhere
        from_env.or_else(|| self.model_path.clone()).unwrap_or_else(|| data_dir().join("model.gguf"))
    }

    pub fn tool(&self, a: &Action) -> Option<&ToolPref> {
        let t = &self.tools;
        match a {
            Action::Shutdown { .. } | Action::Restart { .. } | Action::Sleep { .. } => Some(&t.power),
            Action::LaunchApp { .. } => Some(&t.launch_app),
            Action::CloseApp { .. } => Some(&t.close_app),
            Action::OpenUrl { .. } => Some(&t.open_url),
            Action::SetVolume { .. } => Some(&t.volume),
            Action::SystemInfo { .. } => Some(&t.system_info),
            Action::Cancel | Action::Nothing { .. } => None,
        }
    }

    /// Why this action may not run, in words the user can read; None when it is allowed.
    pub fn why_off(&self, a: &Action) -> Option<&'static str> {
        let t = &self.tools;
        let tool = match a {
            Action::Shutdown { .. } | Action::Restart { .. } | Action::Sleep { .. } => (!t.power.enabled).then_some("Power actions are turned off in Settings."),
            Action::LaunchApp { .. } => (!t.launch_app.enabled).then_some("Opening apps is turned off in Settings."),
            Action::CloseApp { .. } => (!t.close_app.enabled).then_some("Closing apps is turned off in Settings."),
            Action::OpenUrl { .. } => (!t.open_url.enabled).then_some("Opening websites is turned off in Settings."),
            Action::SetVolume { .. } => (!t.volume.enabled).then_some("Changing the volume is turned off in Settings."),
            Action::SystemInfo { .. } => (!t.system_info.enabled).then_some("System info is turned off in Settings."),
            Action::Cancel | Action::Nothing { .. } => None,
        };
        let timed = a.when().is_some_and(|w| w.at.is_some() || w.in_minutes.is_some());
        tool.or_else(|| not_here(a)).or_else(|| (timed && !t.schedule.enabled).then_some("Scheduling is turned off in Settings."))
    }

    pub fn allows(&self, a: &Action) -> bool {
        self.why_off(a).is_none()
    }

    pub fn confirm_for(&self, a: &Action) -> Confirm {
        self.tool(a).map_or(Confirm::Allow, |t| t.confirm)
    }
}

/// What this system cannot do yet, in words the user can read. The model and grammar are the same everywhere.
fn not_here(a: &Action) -> Option<&'static str> {
    if cfg!(windows) {
        return None;
    }
    match a {
        Action::CloseApp { .. } => Some("Closing apps isn't available on Linux yet."),
        Action::SystemInfo { what: What::Network | What::TopNetwork, .. } => Some("Network questions aren't available on Linux yet."),
        Action::SystemInfo { what: What::Slow, .. } => Some("The slow-PC check isn't available on Linux yet."),
        _ => None,
    }
}

// ---------- grammar ----------

const G_POWER: &str = r#"shutdown ::= "{\"action\":\"shutdown\"" when "}"
restart ::= "{\"action\":\"restart\"" when "}"
sleep ::= "{\"action\":\"sleep\"" when "}"
"#;
const G_LAUNCH: &str = r#"launch ::= "{\"action\":\"launch_app\",\"app\":\"" [a-zA-Z0-9 .'+&-]{1,40} "\"" when "}"
"#;
const G_CLOSE: &str = r#"close ::= "{\"action\":\"close_app\",\"app\":\"" [a-zA-Z0-9 .'+&-]{1,40} "\"" when "}"
"#;
const G_URL: &str = r#"url ::= "{\"action\":\"open_url\",\"url\":\"https://" [a-zA-Z0-9./?=&_%-]{1,80} "\"" when "}"
"#;
const G_VOLUME: &str = r#"volume ::= "{\"action\":\"set_volume\",\"level\":" level when "}"
level ::= "100" | [1-9]?[0-9]
"#;
const G_INFO: &str = r#"info ::= "{\"action\":\"system_info\",\"what\":\"" ("disk\"" (",\"drive\":\"" [A-Z] "\"")? | "memory\"" | "battery\"" | "boot_time\"" | "top_memory\"" (",\"count\":" ("10" | [1-9]))? | "network\"" | "top_network\"" (",\"count\":" ("10" | [1-9]))? | "app_crashes\"" (",\"app\":\"" [A-Za-z0-9 ._+-]{1,30} "\"")? | "system_crashes\"" | "slow\"") "}"
"#;
const G_WHEN_ON: &str = r#"when ::= ("," "\"at\":\"" hh ":" mm "\"" | "," "\"in_minutes\":" int)?
hh ::= [01][0-9] | "2" [0-3]
mm ::= [0-5][0-9]
int ::= [1-9][0-9]{0,3}
"#;
const G_WHEN_OFF: &str = "when ::= \"\"\n";
const G_ALWAYS: &str = r#"cancel ::= "{\"action\":\"cancel\"}"
none ::= "{\"action\":\"none\",\"say\":\"" [a-zA-Z0-9 ,.'!?-]{1,80} "\"}"
"#;

/// Only enabled tools get a rule, so a disabled tool cannot be produced at all.
pub fn build_grammar(p: &Prefs) -> String {
    let t = &p.tools;
    let mut alts: Vec<&str> = vec![];
    let mut rules = String::new();
    let mut add = |on: bool, names: &[&'static str], body: &str| {
        if on {
            alts.extend_from_slice(names);
            rules.push_str(body);
        }
    };
    add(t.power.enabled, &["shutdown", "restart", "sleep"], G_POWER);
    add(t.launch_app.enabled, &["launch"], G_LAUNCH);
    add(t.close_app.enabled, &["close"], G_CLOSE);
    add(t.open_url.enabled, &["url"], G_URL);
    add(t.volume.enabled, &["volume"], G_VOLUME);
    add(t.system_info.enabled, &["info"], G_INFO);
    alts.extend(["cancel", "none"]);
    let when = if t.schedule.enabled { G_WHEN_ON } else { G_WHEN_OFF };
    format!("root ::= {}\n{rules}{when}{G_ALWAYS}", alts.join(" | "))
}

// ---------- times ----------

/// The model gives HH:MM or minutes; this picks the actual moment. None means "now".
pub fn resolve_when(now: DateTime, w: &When) -> Option<DateTime> {
    if let Some(at) = &w.at {
        let (h, m) = at.split_once(':')?;
        let t = Time::new(h.parse().ok()?, m.parse().ok()?, 0, 0).ok()?;
        let today = now.date().to_datetime(t);
        return Some(if today > now { today } else { today + 1.days() });
    }
    let n = w.in_minutes.filter(|n| *n > 0)?.min(1440);
    // To the nearest minute (not truncated), so "in 30 minutes" is never shown as "in 29 minutes".
    let t = (now + (n as i64).minutes()).with().subsec_nanosecond(0).build().ok()?;
    let t = if t.second() > 30 { t + (60 - t.second() as i64).seconds() } else { t.with().second(0).build().ok()? };
    Some(if t > now { t } else { t + 1.minutes() })
}

// ---------- installed apps ----------

static APPS: OnceLock<Vec<(String, String)>> = OnceLock::new();

/// (name, .desktop file) from the desktop's app folders, cached.
#[cfg(target_os = "linux")]
pub fn start_apps() -> &'static Vec<(String, String)> {
    APPS.get_or_init(crate::linux::installed_apps)
}

/// (name, AppID) from Get-StartApps, cached. A fixed command with no model text in it.
#[cfg(windows)]
pub fn start_apps() -> &'static Vec<(String, String)> {
    APPS.get_or_init(|| {
        let out = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-StartApps | ForEach-Object { $_.Name + '|' + $_.AppID }",
            ])
            .creation_flags(0x0800_0000)
            .output();
        let Ok(out) = out else { return vec![] };
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.trim().split_once('|'))
            .map(|(n, id)| (n.trim().to_string(), id.trim().to_string()))
            .collect()
    })
}

/// (real name, AppID, exact match?) for the best fuzzy match.
pub fn find_app(query: &str) -> Option<(String, String, bool)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let apps = start_apps();
    // "notepad" is Text Editor on Ubuntu, unless something really is called notepad
    #[cfg(target_os = "linux")]
    if let Some(other) = crate::linux::alias(&q).filter(|_| !apps.iter().any(|(n, _)| n.to_lowercase() == q)) {
        if let Some((n, id)) = apps.iter().find(|(n, _)| n.to_lowercase() == other) {
            return Some((n.clone(), id.clone(), false));
        }
    }
    best_app(apps, &q)
}

/// A Start menu entry that is not the program: its help file or its uninstaller.
fn is_extra(name: &str) -> bool {
    let n = name.to_lowercase();
    n.ends_with(" help") || n.starts_with("uninstall") || n.contains("readme") || n.ends_with(" manual") || n.ends_with(" documentation")
}

/// The best match for what the person typed: the exact name, then the start of it, then anywhere in it or its initials ("idm" is
/// Internet Download Manager), then the start with one slip in a word ("downlaod"). Help files and uninstallers only when asked for.
pub fn best_app(apps: &[(String, String)], q: &str) -> Option<(String, String, bool)> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let qw: Vec<&str> = q.split_whitespace().collect();
    let extra = is_extra(&q) || q.contains("help") || q.contains("uninstall");
    let score = |name: &str| {
        let n = name.to_lowercase();
        let nw: Vec<&str> = n.split_whitespace().collect();
        let initials: String = nw.iter().filter_map(|w| w.chars().next()).collect();
        let slip = |a: &&str, b: &&str| a == b || (a.len() >= 5 && crate::text::edit_distance(a.as_bytes(), b.as_bytes()) == 1);
        if n == q {
            Some(0)
        } else if n.starts_with(&q) {
            Some(1)
        } else if n.contains(&q) || (q.len() >= 3 && nw.len() >= 2 && initials == q) {
            Some(2)
        } else if !qw.is_empty() && qw.len() <= nw.len() && qw.iter().zip(&nw).all(|(a, b)| slip(a, b)) {
            Some(3)
        } else {
            None
        }
    };
    apps.iter()
        .filter(|(n, _)| extra || !is_extra(n))
        .filter_map(|(n, id)| score(n).map(|s| (s, n.len(), n, id)))
        .min()
        .map(|(s, _, n, id)| (n.clone(), id.clone(), s == 0))
}

// ---------- describing ----------

fn url_host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let ok = !host.is_empty() && url.chars().all(|c| c.is_ascii_alphanumeric() || "./?=&_%-:#:+~@!,;'".contains(c));
    ok.then_some(host)
}

/// "shut down", "open Spotify": for the pending strip.
fn short(a: &Action) -> String {
    match a {
        Action::Shutdown { .. } => "shut down".into(),
        Action::Restart { .. } => "restart".into(),
        Action::Sleep { .. } => "put this PC to sleep".into(),
        Action::LaunchApp { app, .. } => format!("open {app}"),
        Action::CloseApp { app, .. } => format!("close {}", friendly_name(app)),
        Action::OpenUrl { url, .. } => format!("open {}", url_host(url).unwrap_or("a website")),
        Action::SetVolume { level, .. } => format!("set the volume to {level}%"),
        _ => String::new(),
    }
}

/// (title, detail) for the confirm card. Built from resolved values, never from model prose.
pub fn describe(job: &Job, now: DateTime) -> (String, String) {
    let title = match &job.action {
        Action::Shutdown { .. } => "Shut down this PC?".into(),
        Action::Restart { .. } => "Restart this PC?".into(),
        Action::Sleep { .. } => "Put this PC to sleep?".into(),
        Action::LaunchApp { app, .. } => format!("Open {app}?"),
        Action::CloseApp { app, .. } => format!("Close {}?", friendly_name(app)),
        Action::OpenUrl { url, .. } => format!("Open {}?", url_host(url).unwrap_or("this website")),
        Action::SetVolume { level, .. } => format!("Set the volume to {level}%?"),
        Action::SystemInfo { what, drive, .. } => match what {
            What::Disk if cfg!(windows) => format!("Check the {}: drive?", drive.as_deref().unwrap_or("C")),
            What::Disk => "Check the disk?".into(),
            What::Memory | What::TopMemory => "Check the memory?".into(),
            What::Battery => "Check the battery?".into(),
            What::BootTime => "Check when this PC started?".into(),
            What::Network | What::TopNetwork => "Check the network?".into(),
            What::AppCrashes | What::SystemCrashes => "Check the crash history?".into(),
            What::Slow => "Check why this PC is slow?".into(),
        },
        Action::Cancel | Action::Nothing { .. } => String::new(),
    };
    let detail = match job.fire_at {
        Some(t) => format!("{} · {}", text::when_phrase(now, t), text::humanize_duration(t.duration_since(now).as_secs())),
        None => match &job.action {
            Action::Shutdown { .. } | Action::Restart { .. } => "It starts in 30 seconds, and you can cancel before then.".into(),
            Action::Sleep { .. } => "Your open work stays as it is.".into(),
            Action::LaunchApp { .. } => "This opens an app that is already installed.".into(),
            Action::CloseApp { .. } => "This stops it right away. Unsaved work in it will be lost.".into(),
            Action::OpenUrl { .. } => "This opens in your browser.".into(),
            Action::SetVolume { .. } => "This changes the speaker volume.".into(),
            _ => "This only reads information. Nothing is changed.".into(),
        },
    };
    (title, detail)
}

fn none_message(say: &str, p: &Prefs) -> String {
    let say = text::sanitize_say(say);
    if [crate::llm::TOO_FAR, crate::llm::NO_LEVEL].contains(&say.as_str()) {
        return say; // these already say what to type instead
    }
    let mut can: Vec<&str> = vec![];
    if p.tools.power.enabled { can.push("turn off, restart or sleep your PC"); }
    match (p.tools.launch_app.enabled, p.tools.open_url.enabled) {
        (true, true) => can.push("open apps and websites"),
        (true, false) => can.push("open apps"),
        (false, true) => can.push("open websites"),
        _ => {}
    }
    if p.tools.volume.enabled { can.push("change the volume"); }
    if p.tools.close_app.enabled && cfg!(windows) { can.push("close running apps"); }
    if p.tools.system_info.enabled { can.push("check things like disk space and memory"); }
    let can = match can.len() {
        0 => String::new(),
        1 => format!(" I can {}.", can[0]),
        n => format!(" I can {}, and {}.", can[..n - 1].join(", "), can[n - 1]),
    };
    let first = if say.is_empty() { "Sorry, I can't do that yet.".to_string() } else { say };
    format!("{first}{can}")
}

// ---------- saved state ----------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Shutdown,
    Task,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Pending {
    pub id: u64,
    pub job: Job,
    pub kind: Kind,
    pub fire_at: DateTime,
}

impl Pending {
    pub fn label(&self, now: DateTime) -> String {
        let what = short(&self.job.action);
        let secs = self.fire_at.duration_since(now).as_secs();
        if self.kind == Kind::Shutdown && secs < 60 {
            return format!("Pending: {what} in {} seconds", secs.max(0));
        }
        format!("Pending: {what} {}", text::inline_when(&text::when_phrase(now, self.fire_at)))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum CardState {
    Asking,
    Running,
    Done(String),
    /// Declined at the card: nothing was done.
    Cancelled,
    /// Was scheduled, then cancelled from the pending strip or by saying "cancel": nothing will happen.
    Undone,
    Failed(String),
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Card {
    pub job: Job,
    pub title: String,
    pub detail: String,
    pub state: CardState,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub process: String,
    pub processes: u32,
    pub bytes: u64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Who {
    User,
    Bot,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Msg {
    pub id: u64,
    pub who: Who,
    pub text: String,
    #[serde(default)]
    pub card: Option<Card>,
    #[serde(default)]
    pub rows: Vec<Row>,
    /// The coloured card for a troubleshooting answer (see report.rs).
    #[serde(default)]
    pub report: Option<crate::report::Report>,
    /// An offer to ask Claude about this answer (claude.rs). Not saved.
    #[serde(skip)]
    pub ask: Option<crate::claude::Offer>,
    #[serde(default)]
    pub open_settings: bool,
    /// Animation start (egui time). Not saved: old messages are fully shown.
    #[serde(skip)]
    pub born: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Conv {
    pub id: u64,
    pub title: String,
    pub msgs: Vec<Msg>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct State {
    pub convs: Vec<Conv>,
    pub pending: Vec<Pending>,
    pub next_id: u64,
}

impl State {
    pub fn load(dir: &Path) -> State {
        let p = dir.join("state.json");
        let Ok(txt) = fs::read_to_string(&p) else { return State::default() };
        let mut s = serde_json::from_str::<State>(txt.trim_start_matches('\u{feff}')).unwrap_or_else(|_| {
            let _ = fs::rename(&p, dir.join("state.json.bad"));
            State::default()
        });
        let t = now();
        // Cards nobody answered are stale after a restart, and finished schedules are gone.
        for m in s.convs.iter_mut().flat_map(|c| c.msgs.iter_mut()) {
            if let Some(c) = &mut m.card {
                if matches!(c.state, CardState::Asking | CardState::Running) {
                    c.state = CardState::Cancelled;
                }
            }
        }
        s.pending.retain(|p| p.fire_at > t - 1.minutes());
        s
    }

    pub fn save(&self, dir: &Path) {
        if let Err(e) = write_atomic(&dir.join("state.json"), &serde_json::to_vec(self).unwrap_or_default()) {
            log(&format!("could not save state: {e}"));
        }
    }

    pub fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

// ---------- planning: model action -> what the app does next ----------

pub enum Plan {
    Reply(String),
    /// The tool (or its scheduling) is off in Settings: say so, do nothing.
    Disabled(String),
    Cancel,
    Card { job: Job, title: String, detail: String, ask: bool },
}

pub fn plan(a: Action, prefs: &Prefs, state: &State, now: DateTime) -> Plan {
    plan_with(a, prefs, state, now, false)
}

/// `from_voice`: a word the recogniser got wrong must never act by itself, so everything that changes something asks,
/// whatever the tool's "do it without asking" setting says. Read-only questions are answered at once.
pub fn plan_with(a: Action, prefs: &Prefs, state: &State, now: DateTime, from_voice: bool) -> Plan {
    if let Some(why) = prefs.why_off(&a) {
        // nothing in Settings would change what this system cannot do, so that is a plain answer
        return if not_here(&a) == Some(why) { Plan::Reply(why.to_string()) } else { Plan::Disabled(why.to_string()) };
    }
    let mut exact = true;
    let mut action = a.clone();
    match &mut action {
        Action::Nothing { say } => return Plan::Reply(none_message(say, prefs)),
        Action::Cancel => return Plan::Cancel,
        Action::LaunchApp { app, .. } => match find_app(app) {
            None => return Plan::Reply(format!("I couldn't find an app called {} on this PC.", app.trim())),
            Some((name, _, ex)) => {
                *app = name;
                exact = ex;
            }
        },
        #[cfg(windows)]
        Action::CloseApp { app, .. } => match find_running(app) {
            Err(why) => return Plan::Reply(why),
            Ok(r) => *app = r.base, // the real program name, so the card says what will stop
        },
        Action::OpenUrl { url, .. } => {
            if url_host(url).is_none() {
                return Plan::Reply("I can only open web addresses that start with https://.".into());
            }
        }
        Action::SystemInfo { drive, count, app, .. } => {
            *drive = drive.take().map(|d| d.trim().trim_end_matches(':').to_uppercase());
            *count = count.map(|c| c.clamp(1, 10));
            *app = app.take().map(|a| a.trim().to_string()).filter(|a| !a.is_empty());
        }
        _ => {}
    }
    let fire_at = action.when().and_then(|w| resolve_when(now, w));
    let replaced = matches!(action, Action::Shutdown { .. } | Action::Restart { .. })
        .then(|| state.pending.iter().find(|p| p.kind == Kind::Shutdown))
        .flatten();
    let job = Job { action, fire_at, replace: replaced.is_some() };
    let (title, mut detail) = describe(&job, now);
    if let Some(p) = replaced {
        let noun = if matches!(p.job.action, Action::Restart { .. }) { "restart" } else { "shutdown" };
        detail += &format!("\nThis replaces the {noun} planned for {}.", text::mid_sentence(&text::when_phrase(now, p.fire_at)));
    }
    let ask = prefs.confirm_for(&a) == Confirm::Ask || !exact || matches!(a, Action::CloseApp { .. }) || (from_voice && !matches!(a, Action::SystemInfo { .. })); // stopping a program is never silent
    Plan::Card { job, title, detail, ask }
}

// ---------- executing ----------

pub struct ExecErr {
    pub code: &'static str,
    pub text: String,
}

impl ExecErr {
    fn failed(detail: &str) -> ExecErr {
        log(&format!("action failed: {detail}"));
        let (os, from) = if cfg!(windows) { ("Windows", "Windows") } else { ("Linux", "the system menu") };
        ExecErr { code: "action_failed", text: format!("{os} didn't allow that. It may be blocked by a setting on this PC, so try it from {from} or ask whoever manages this PC.") }
    }
    fn say(text: impl Into<String>) -> ExecErr {
        ExecErr { code: "action_failed", text: text.into() }
    }
}

#[derive(Default)]
pub struct Outcome {
    pub text: String,
    pub data: Value,
    pub rows: Vec<Row>,
    pub report: Option<crate::report::Report>,
    pub pending: Option<Pending>,
    /// Read-only answers show as a plain message, not as a card.
    pub is_answer: bool,
}

/// The one door to the PC. Refuses anything the user has turned off.
pub fn execute(job: &Job, prefs: &Prefs) -> Result<Outcome, ExecErr> {
    if let Some(why) = prefs.why_off(&job.action) {
        return Err(ExecErr { code: "tool_disabled", text: why.into() });
    }
    let t = now();
    let id = Timestamp::now().as_millisecond() as u64;
    let scheduled = |text_when: DateTime| {
        format!("Done. Scheduled for {}. You can cancel it any time.", text::mid_sentence(&text::when_phrase(t, text_when)))
    };
    match (&job.action, job.fire_at) {
        (Action::SystemInfo { what, drive, count, app }, _) => {
            let (text, data, rows) = system_info(*what, drive.as_deref(), *count, app.as_deref())?;
            let report = crate::report::build(*what, &data);
            Ok(Outcome { text, data, rows, report, is_answer: true, ..Default::default() })
        }
        (Action::Shutdown { .. } | Action::Restart { .. }, when) => {
            let restart = matches!(job.action, Action::Restart { .. });
            let secs = when.map_or(30, |w| w.duration_since(t).as_secs().clamp(1, 86_400));
            if job.replace {
                let _ = abort_power();
            }
            schedule_power(restart, secs).map_err(|e| ExecErr::failed(&e))?;
            let fire_at = when.unwrap_or(t + secs.seconds());
            let text = match when {
                Some(w) => scheduled(w),
                None => "Done. It starts in 30 seconds. You can cancel it below.".into(),
            };
            let pending = Pending { id, job: job.clone(), kind: Kind::Shutdown, fire_at };
            Ok(Outcome { text, pending: Some(pending), ..Default::default() })
        }
        (_, Some(w)) => {
            schedule_task(id, w, &short(&job.action)).map_err(|e| ExecErr::failed(&e))?;
            let pending = Pending { id, job: job.clone(), kind: Kind::Task, fire_at: w };
            Ok(Outcome { text: scheduled(w), pending: Some(pending), ..Default::default() })
        }
        (a, None) => Ok(Outcome { text: run_now(a)?, ..Default::default() }),
    }
}

/// Does an immediate action. Also what a scheduled task runs through `--do`.
fn run_now(a: &Action) -> Result<String, ExecErr> {
    match a {
        Action::Sleep { .. } => {
            sleep().map_err(|e| ExecErr::failed(&e))?;
            Ok("Done. Putting this PC to sleep.".into())
        }
        Action::LaunchApp { app, .. } => {
            let (name, id, _) = find_app(app).ok_or_else(|| ExecErr::say(format!("I couldn't find an app called {} on this PC.", app.trim())))?;
            open_app(&id).map_err(|e| ExecErr::failed(&e))?;
            Ok(format!("Done. Opening {name}."))
        }
        #[cfg(windows)]
        Action::CloseApp { app, .. } => close_app(app, dry_run()),
        Action::OpenUrl { url, .. } => {
            let host = url_host(url).ok_or_else(|| ExecErr::say("I can only open web addresses that start with https://."))?;
            open_link(url).map_err(|e| ExecErr::failed(&e))?;
            Ok(format!("Done. Opening {host}."))
        }
        Action::SetVolume { level, .. } => {
            let level = (*level).min(100);
            set_volume(level).map_err(|e| ExecErr::failed(&e))?;
            Ok(format!("Done. The volume is now {level}%."))
        }
        _ => Err(ExecErr::say("Sorry, I can't do that yet.")),
    }
}

// ---------- the verbs each system does its own way ----------

#[cfg(windows)]
fn schedule_power(restart: bool, secs: i64) -> Result<(), String> {
    run("shutdown", &[if restart { "/r" } else { "/s" }, "/t", &secs.to_string()])
}

#[cfg(windows)]
fn abort_power() -> Result<(), String> {
    run("shutdown", &["/a"])
}

#[cfg(windows)]
fn sleep() -> Result<(), String> {
    if dry_run() {
        log("DRY RUN: SetSuspendState(sleep)");
    } else {
        // Not rundll32: that hibernates when hibernation is on.
        unsafe { windows::Win32::System::Power::SetSuspendState(0, 0, 0) };
    }
    Ok(())
}

#[cfg(windows)]
fn open_app(id: &str) -> Result<(), String> {
    run("explorer.exe", &[&format!("shell:AppsFolder\\{id}")])
}

#[cfg(windows)]
fn open_link(url: &str) -> Result<(), String> {
    run("explorer.exe", &[url])
}

#[cfg(windows)]
fn set_volume(level: u8) -> Result<(), String> {
    if dry_run() {
        log(&format!("DRY RUN: set volume {level}"));
        return Ok(());
    }
    volume(Some(level)).map(|_| ())
}

#[cfg(windows)]
fn unschedule(id: u64) -> Result<(), String> {
    run("schtasks", &["/delete", "/tn", &format!("pcpilot_{id}"), "/f"])
}

#[cfg(target_os = "linux")]
use crate::linux::{abort_power, schedule_power, schedule_task, unschedule};

#[cfg(target_os = "linux")]
fn sleep() -> Result<(), String> {
    run("systemctl", &["suspend"])
}

#[cfg(target_os = "linux")]
fn open_app(desktop_file: &str) -> Result<(), String> {
    crate::linux::hand_over("gio", &["launch", desktop_file])
}

// Not xdg-open: that is a shell script.
#[cfg(target_os = "linux")]
fn open_link(url: &str) -> Result<(), String> {
    crate::linux::hand_over("gio", &["open", url])
}

#[cfg(target_os = "linux")]
fn set_volume(level: u8) -> Result<(), String> {
    run("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &format!("{level}%")])
}

/// A one-time Task Scheduler task that runs `pcpilot --do <id>` at `at`. Built from XML, not `/sc once`:
/// that form cannot name a date without a locale-specific `/sd`, so "tomorrow" never fired. The XML also
/// lifts the "only on AC power" default and deletes the task once it has expired. The user's own account, no elevation.
#[cfg(windows)]
fn schedule_task(id: u64, at: DateTime, what: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut args = format!("--do {id}");
    if let Some(d) = std::env::var_os("PCPILOT_DATA_DIR") {
        args += &format!(" --data-dir \"{}\"", d.to_string_lossy()); // test hook: keep the task on the test folder
    }
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let fmt = |t: DateTime| t.strftime("%Y-%m-%dT%H:%M:%S").to_string();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Author>PC Pilot</Author><Description>{}</Description></RegistrationInfo>
  <Triggers><TimeTrigger><StartBoundary>{}</StartBoundary><EndBoundary>{}</EndBoundary><Enabled>true</Enabled></TimeTrigger></Triggers>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <DeleteExpiredTaskAfter>PT0S</DeleteExpiredTaskAfter>
    <ExecutionTimeLimit>PT5M</ExecutionTimeLimit>
  </Settings>
  <Actions><Exec><Command>{}</Command><Arguments>{}</Arguments></Exec></Actions>
</Task>"#,
        esc(&format!("PC Pilot will {what} at {}. Open PC Pilot to cancel it.", at.strftime("%H:%M"))),
        fmt(at),
        fmt(at + 10.minutes()),
        esc(&exe.to_string_lossy()),
        esc(&args)
    );
    let path = data_dir().join(format!("task_{id}.xml"));
    if dry_run() {
        log(&format!("DRY RUN: task XML\n{xml}"));
    } else {
        let mut bytes = vec![0xFF, 0xFE]; // UTF-16 LE with a byte order mark
        bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
        write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
    }
    let r = run("schtasks", &["/create", "/tn", &format!("pcpilot_{id}"), "/xml", &path.to_string_lossy(), "/f"]);
    let _ = fs::remove_file(&path);
    r
}

/// Stops one pending item (a shutdown countdown or a scheduled task).
pub fn cancel_one(p: &Pending) {
    let r = match p.kind {
        Kind::Shutdown => abort_power(),
        Kind::Task => unschedule(p.id),
    };
    if let Err(e) = r {
        log(&format!("cancel: {e}"));
    }
}

/// A card that said "Done. Scheduled ..." must stop saying so once its item is cancelled.
fn undo_cards(state: &mut State, jobs: &[Job]) {
    for c in state.convs.iter_mut().flat_map(|c| c.msgs.iter_mut()).filter_map(|m| m.card.as_mut()) {
        if matches!(c.state, CardState::Done(_)) && jobs.contains(&c.job) {
            c.state = CardState::Undone;
        }
    }
}

pub fn cancel_all(state: &mut State) -> usize {
    let n = state.pending.len();
    state.pending.iter().for_each(cancel_one);
    let jobs: Vec<Job> = state.pending.drain(..).map(|p| p.job).collect();
    undo_cards(state, &jobs);
    n
}

/// The Cancel pill in the pending strip.
pub fn cancel_pending(state: &mut State, id: u64) {
    if let Some(i) = state.pending.iter().position(|p| p.id == id) {
        let p = state.pending.remove(i);
        cancel_one(&p);
        undo_cards(state, &[p.job]);
    }
}

/// After Settings change: stop pending items whose tool is now off.
pub fn cancel_disabled(state: &mut State, prefs: &Prefs) {
    let mut gone = vec![];
    state.pending.retain(|p| {
        let keep = prefs.allows(&p.job.action);
        if !keep {
            cancel_one(p);
            gone.push(p.job.clone());
        }
        keep
    });
    undo_cards(state, &gone);
}

/// Only one shutdown can be pending: a new one replaces (and so cancels) the old one.
pub fn add_pending(state: &mut State, p: Pending) {
    if p.kind == Kind::Shutdown {
        let old: Vec<Job> = state.pending.iter().filter(|q| q.kind == Kind::Shutdown).map(|q| q.job.clone()).collect();
        state.pending.retain(|q| q.kind != Kind::Shutdown);
        undo_cards(state, &old);
    }
    state.pending.push(p);
}
/// `pcpilot.exe --do <id>`: what Task Scheduler (or the systemd timer) runs. Re-checks prefs, so a tool turned off later does nothing.
pub fn do_pending(id: u64) -> Result<(), ExecErr> {
    let dir = data_dir();
    let prefs = Prefs::load(&dir);
    let mut st = State::load(&dir);
    let _ = unschedule(id); // the task is spent, whatever happens next
    let i = st.pending.iter().position(|p| p.id == id).ok_or_else(|| ExecErr::say("That task is no longer pending."))?;
    let p = st.pending.remove(i);
    st.save(&dir);
    if let Some(why) = prefs.why_off(&p.job.action) {
        return Err(ExecErr { code: "tool_disabled", text: why.into() });
    }
    run_now(&p.job.action).map(|_| ())
}

// ---------- Windows: volume ----------

/// Sets the master volume (0-100) and/or returns the current one.
#[cfg(windows)]
pub fn volume(set: Option<u8>) -> Result<u8, String> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let r = (|| -> windows::core::Result<u8> {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let vol: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
            if let Some(l) = set {
                vol.SetMasterVolumeLevelScalar(l as f32 / 100.0, std::ptr::null())?;
            }
            Ok((vol.GetMasterVolumeLevelScalar()? * 100.0).round() as u8)
        })();
        CoUninitialize();
        r.map_err(|e| e.to_string())
    }
}

// ---------- Windows: stopping a program ----------

/// Programs Windows needs, and this app itself. Never stopped, whatever the model or a schedule says.
#[cfg(windows)]
const PROTECTED: &[&str] = &[
    "system", "system idle process", "registry", "memory compression", "memcompression", "smss", "csrss", "wininit", "winlogon", "services", "lsass", "lsaiso",
    "svchost", "fontdrvhost", "dwm", "explorer", "sihost", "ctfmon", "taskhostw", "runtimebroker", "searchhost", "searchindexer", "startmenuexperiencehost",
    "shellexperiencehost", "textinputhost", "spoolsv", "audiodg", "conhost", "wudfhost", "dllhost", "dashost", "msmpeng", "nissrv", "securityhealthservice",
    "securityhealthsystray", "logonui", "lockapp", "pcpilot",
];

/// What people say, to the program's real name.
#[cfg(windows)]
const ALIASES: &[(&str, &str)] = &[
    ("google chrome", "chrome"), ("microsoft edge", "msedge"), ("edge", "msedge"), ("vs code", "code"), ("vscode", "code"), ("visual studio code", "code"),
    ("word", "winword"), ("microsoft word", "winword"), ("powerpoint", "powerpnt"), ("microsoft powerpoint", "powerpnt"), ("microsoft excel", "excel"),
    ("paint", "mspaint"), ("calculator", "calculatorapp"), ("terminal", "windowsterminal"), ("windows terminal", "windowsterminal"),
    ("command prompt", "cmd"), ("task manager", "taskmgr"), ("windows explorer", "explorer"), ("file explorer", "explorer"), ("teams", "ms-teams"), ("microsoft teams", "ms-teams"),
];

#[cfg(windows)]
pub struct Running {
    /// The real program name, lower case, without ".exe".
    pub base: String,
    pub pids: Vec<u32>,
}

/// (process id, lower-case name without ".exe") for every process we can list.
#[cfg(windows)]
pub fn running_programs() -> Vec<(u32, String)> {
    processes()
}

#[cfg(windows)]
fn processes() -> Vec<(u32, String)> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    let mut out = vec![];
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut pe).is_ok();
        while ok {
            let n = pe.szExeFile.iter().position(|c| *c == 0).unwrap_or(pe.szExeFile.len());
            let exe = String::from_utf16_lossy(&pe.szExeFile[..n]).to_lowercase();
            out.push((pe.th32ProcessID, exe.strip_suffix(".exe").unwrap_or(&exe).to_string()));
            ok = Process32NextW(snap, &mut pe).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Which running program the user means. Err is a sentence to show. It runs when planning and again when stopping,
/// so a scheduled close checks again, and a protected program is refused on both paths.
#[cfg(windows)]
pub fn find_running(query: &str) -> Result<Running, String> {
    resolve_running(query, &processes(), std::process::id())
}

#[cfg(windows)]
fn resolve_running(query: &str, procs: &[(u32, String)], own_pid: u32) -> Result<Running, String> {
    let q = query.trim().to_lowercase();
    let q = q.strip_suffix(".exe").unwrap_or(&q).trim();
    let q = q.strip_prefix("the ").unwrap_or(q);
    let q = ALIASES.iter().find(|(k, _)| *k == q).map_or(q, |(_, real)| real);
    if q.is_empty() {
        return Err("Tell me which app to close.".into());
    }
    let mut names: Vec<&str> = procs.iter().map(|p| p.1.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let exact = names.contains(&q);
    let base = if exact {
        q.to_string()
    } else {
        // A partial name only ever picks one unprotected program ("spot" is Spotify), never a guess between several.
        let fuzzy: Vec<&str> = names.iter().copied().filter(|n| !PROTECTED.contains(n) && ((q.len() >= 3 && n.starts_with(q)) || (q.len() >= 4 && n.contains(q)))).collect();
        match fuzzy[..] {
            [one] => one.to_string(),
            [] => return Err(format!("{} isn't running.", friendly_name(q))),
            _ => {
                let list: Vec<String> = fuzzy.iter().take(4).map(|n| friendly_name(n)).collect();
                return Err(format!("More than one program matches. Did you mean {}?", list.join(", ")));
            }
        }
    };
    if base == "pcpilot" {
        return Err("I can't close PC Pilot, because that would close me.".into());
    }
    if PROTECTED.contains(&base.as_str()) {
        return Err(format!("I won't close {}. This PC needs it to keep working.", friendly_name(&base)));
    }
    let pids: Vec<u32> = procs.iter().filter(|p| p.1 == base && p.0 != own_pid).map(|p| p.0).collect();
    if pids.is_empty() { Err(format!("{} isn't running.", friendly_name(&base))) } else { Ok(Running { base, pids }) }
}

/// Stops every process of one program. TerminateProcess on ids we listed ourselves: no shell and no model text on a command line.
#[cfg(windows)]
fn close_app(app: &str, dry: bool) -> Result<String, ExecErr> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    let r = find_running(app).map_err(ExecErr::say)?;
    let name = friendly_name(&r.base);
    if dry {
        log(&format!("DRY RUN: stop {} ({} processes)", r.base, r.pids.len()));
        return Ok(format!("Done. Closed {name}."));
    }
    let mut stopped = 0;
    for pid in &r.pids {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, *pid) {
                if TerminateProcess(h, 1).is_ok() {
                    stopped += 1;
                }
                let _ = CloseHandle(h);
            }
        }
    }
    match stopped {
        0 => Err(ExecErr::failed(&format!("could not stop {}", r.base))),
        n if n < r.pids.len() => Ok(format!("Done. Closed {name}, though {} of its processes wouldn't stop.", r.pids.len() - n)),
        _ => Ok(format!("Done. Closed {name}.")),
    }
}

// ---------- read-only system information ----------

const FRIENDLY: &[(&str, &str)] = &[
    ("svchost", "Windows services"),
    ("msmpeng", "Windows Defender"),
    ("msedgewebview2", "Edge WebView2"),
    ("code", "VS Code"),
    ("explorer", "Windows Explorer"),
    ("memory compression", "Windows memory compression"),
    ("memcompression", "Windows memory compression"),
    ("dwm", "Desktop Window Manager"),
    ("system", "Windows System"),
    ("msedge", "Microsoft Edge"),
    ("pcpilot", "PC Pilot"),
];

pub fn friendly_name(exe: &str) -> String {
    let base = exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe);
    let key = base.to_lowercase();
    FRIENDLY.iter().find(|(k, _)| *k == key).map_or_else(|| text::capitalise_first(base), |(_, v)| v.to_string())
}

struct Mem {
    total: u64,
    used: u64,
}

#[cfg(target_os = "linux")]
fn memory() -> Result<Mem, ExecErr> {
    let (total, used) = crate::linux::memory().ok_or_else(|| ExecErr::failed("cannot read /proc/meminfo"))?;
    Ok(Mem { total, used })
}

#[cfg(windows)]
fn memory() -> Result<Mem, ExecErr> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.map_err(|e| ExecErr::failed(&e.to_string()))?;
    Ok(Mem { total: m.ullTotalPhys, used: m.ullTotalPhys - m.ullAvailPhys })
}

#[cfg(target_os = "linux")]
pub use crate::linux::memory_by_program;

/// Working set per program name, biggest first. The Windows performance counters list every process
/// (services and Memory Compression included) without admin rights; if they are unavailable, fall back to
/// walking the processes and skipping the ones we cannot open.
#[cfg(windows)]
pub fn memory_by_program() -> Vec<Row> {
    let rows = counters_by_program();
    if rows.is_empty() { toolhelp_by_program() } else { rows }
}

#[cfg(windows)]
fn counters_by_program() -> Vec<Row> {
    use windows::Win32::System::Performance::{PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW};
    use windows::core::w;
    let mut groups: HashMap<String, Row> = HashMap::new();
    unsafe {
        let (mut q, mut c) = (PDH_HQUERY::default(), PDH_HCOUNTER::default());
        if PdhOpenQueryW(None, 0, &mut q) != 0 {
            return vec![];
        }
        let (mut size, mut count) = (0u32, 0u32);
        let ok = PdhAddEnglishCounterW(q, w!("\\Process(*)\\Working Set"), 0, &mut c) == 0
            && PdhCollectQueryData(q) == 0
            && PdhGetFormattedCounterArrayW(c, PDH_FMT_LARGE, &mut size, &mut count, None) != 0; // asks for the buffer size
        if ok && size > 0 {
            let mut buf = vec![0u64; (size as usize).div_ceil(8)]; // 8-byte aligned
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(c, PDH_FMT_LARGE, &mut size, &mut count, Some(items)) == 0 {
                for it in std::slice::from_raw_parts(items, count as usize) {
                    let name = it.szName.to_string().unwrap_or_default();
                    let base = name.split('#').next().unwrap_or("").to_string(); // "chrome#12" is the 13th chrome
                    if base.is_empty() || base == "_Total" || base == "Idle" {
                        continue;
                    }
                    let row = groups.entry(base.to_lowercase()).or_insert_with(|| Row { name: friendly_name(&base), process: base.clone(), processes: 0, bytes: 0 });
                    row.processes += 1;
                    row.bytes += it.FmtValue.Anonymous.largeValue.max(0) as u64;
                }
            }
        }
        PdhCloseQuery(q);
    }
    let mut rows: Vec<Row> = groups.into_values().collect();
    rows.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    rows
}

/// One program (all its processes together) in a short look at what is running.
#[cfg(windows)]
pub struct Hog {
    /// "Chrome": for people.
    pub name: String,
    /// "chrome": the program's file name without .exe and in lower case, for telling known background work apart.
    pub process: String,
    /// Percent of all cores for CPU, bytes a second for I/O.
    pub value: f64,
}

#[cfg(windows)]
pub struct Busy {
    pub cpu: f64,
    pub top_cpu: Vec<Hog>,
    /// Bytes each program read and wrote a second, as Process Explorer's I/O columns count them: files, but also pipes and network.
    pub top_io: Vec<Hog>,
}

/// How busy the whole CPU is over about 0.7 s, and each program's share of it (percent of all cores) and of the I/O, biggest first.
#[cfg(windows)]
fn busy_by_program() -> Busy {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    use windows::Win32::System::Threading::{GetProcessIoCounters, GetProcessTimes, GetSystemTimes, IO_COUNTERS, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let ticks = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    // (idle time, all time, pid -> (exe, CPU time used, bytes read and written)); Windows counts kernel time to include idle time
    let sample = || -> (u64, u64, HashMap<u32, (String, u64, u64)>) {
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
        let mut procs = HashMap::new();
        unsafe {
            if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
                let mut ok = Process32FirstW(snap, &mut pe).is_ok();
                while ok {
                    if pe.th32ProcessID != 0
                        && let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pe.th32ProcessID)
                    {
                        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
                        if GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok() {
                            let n = pe.szExeFile.iter().position(|c| *c == 0).unwrap_or(pe.szExeFile.len());
                            let mut io = IO_COUNTERS::default();
                            let _ = GetProcessIoCounters(h, &mut io);
                            procs.insert(pe.th32ProcessID, (String::from_utf16_lossy(&pe.szExeFile[..n]), ticks(k) + ticks(u), io.ReadTransferCount + io.WriteTransferCount));
                        }
                        let _ = CloseHandle(h);
                    }
                    ok = Process32NextW(snap, &mut pe).is_ok();
                }
                let _ = CloseHandle(snap);
            }
        }
        (ticks(idle), ticks(kernel) + ticks(user), procs)
    };
    let (idle0, all0, before) = sample();
    let started = std::time::Instant::now();
    std::thread::sleep(std::time::Duration::from_millis(700));
    let (idle1, all1, after) = sample();
    let seconds = started.elapsed().as_secs_f64().max(0.1);
    let all = all1.saturating_sub(all0).max(1) as f64;
    let busy = 100.0 * (1.0 - idle1.saturating_sub(idle0) as f64 / all);
    let (mut cpu, mut io): (HashMap<String, Hog>, HashMap<String, Hog>) = (HashMap::new(), HashMap::new());
    let (me, mut mine) = (std::process::id(), 0.0);
    for (pid, (exe, used, bytes)) in &after {
        let Some((was, then, bytes_then)) = before.get(pid) else { continue }; // started during the sample: no fair share to measure
        let share = 100.0 * used.saturating_sub(*then) as f64 / all;
        if *pid == me {
            mine = share; // measuring costs a little CPU: leave it out of the answer
        } else if was == exe {
            let key = exe.to_lowercase();
            let hog = |value| Hog { name: friendly_name(exe), process: key.trim_end_matches(".exe").to_string(), value };
            cpu.entry(key.clone()).or_insert_with(|| hog(0.0)).value += share;
            io.entry(key.clone()).or_insert_with(|| hog(0.0)).value += bytes.saturating_sub(*bytes_then) as f64 / seconds;
        }
    }
    let top = |by: HashMap<String, Hog>, least: f64| {
        let mut v: Vec<Hog> = by.into_values().filter(|h| h.value >= least).collect();
        v.sort_by(|a, b| b.value.total_cmp(&a.value));
        v.truncate(5);
        v
    };
    Busy { cpu: (busy - mine).clamp(0.0, 100.0), top_cpu: top(cpu, 0.5), top_io: top(io, 1_048_576.0) }
}

#[cfg(windows)]
fn toolhelp_by_program() -> Vec<Row> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut groups: HashMap<String, Row> = HashMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return vec![] };
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut pe).is_ok();
        while ok {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pe.th32ProcessID) {
                let mut pmc = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
                if GetProcessMemoryInfo(h, &mut pmc, pmc.cb).is_ok() {
                    let n = pe.szExeFile.iter().position(|c| *c == 0).unwrap_or(pe.szExeFile.len());
                    let exe = String::from_utf16_lossy(&pe.szExeFile[..n]);
                    let key = exe.to_lowercase();
                    let row = groups.entry(key).or_insert_with(|| Row { name: friendly_name(&exe), process: exe.clone(), processes: 0, bytes: 0 });
                    row.processes += 1;
                    row.bytes += pmc.WorkingSetSize as u64;
                }
                let _ = CloseHandle(h);
            }
            ok = Process32NextW(snap, &mut pe).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    let mut rows: Vec<Row> = groups.into_values().collect();
    rows.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    rows
}

#[cfg(target_os = "linux")]
fn fast_startup_on() -> bool {
    false
}

#[cfg(windows)]
fn fast_startup_on() -> bool {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;
    let (mut data, mut size) = (0u32, 4u32);
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Power"),
            w!("HiberbootEnabled"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    r.is_ok() && data == 1
}

/// (what to call it, its key in the JSON, bytes free, total bytes) of the drive asked about.
#[cfg(windows)]
fn disk(drive: Option<&str>) -> Result<(String, String, u64, u64), ExecErr> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;
    let letter = drive.and_then(|d| d.chars().next()).filter(char::is_ascii_alphabetic).map_or('C', |c| c.to_ascii_uppercase());
    let (mut free, mut total) = (0u64, 0u64);
    let r = unsafe { GetDiskFreeSpaceExW(&HSTRING::from(format!("{letter}:\\")), Some(&mut free), Some(&mut total), None) };
    if r.is_err() || total == 0 {
        return Err(ExecErr::say(format!("I couldn't find a {letter}: drive on this PC.")));
    }
    Ok((format!("{letter}: drive"), letter.to_string(), free, total))
}

/// Linux has no drive letters: the answer is about the disk with the user's files on it.
#[cfg(target_os = "linux")]
fn disk(_drive: Option<&str>) -> Result<(String, String, u64, u64), ExecErr> {
    let home = dirs::home_dir().unwrap_or_else(|| "/".into());
    let (free, total) = crate::linux::disk_space(&home).filter(|d| d.1 > 0).ok_or_else(|| ExecErr::say("I couldn't read this PC's disk."))?;
    Ok(("main disk".into(), "/".into(), free, total))
}

/// (percent, charging, plugged in); None without a battery.
#[cfg(windows)]
fn battery() -> Result<Option<(u8, bool, bool)>, ExecErr> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.map_err(|e| ExecErr::failed(&e.to_string()))?;
    let none = s.BatteryFlag == 128 || s.BatteryLifePercent == 255;
    Ok((!none).then(|| (s.BatteryLifePercent, s.BatteryFlag & 8 != 0, s.ACLineStatus == 1)))
}

#[cfg(target_os = "linux")]
fn battery() -> Result<Option<(u8, bool, bool)>, ExecErr> {
    Ok(crate::linux::battery())
}

#[cfg(windows)]
fn uptime_secs() -> i64 {
    (unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000) as i64
}

#[cfg(target_os = "linux")]
use crate::linux::uptime_secs;

fn system_info(what: What, drive: Option<&str>, count: Option<u32>, app: Option<&str>) -> Result<(String, Value, Vec<Row>), ExecErr> {
    let none = Vec::new;
    match what {
        What::Disk => {
            let (name, key, free, total) = disk(drive)?;
            let pct = text::pct(total - free, total);
            let text = format!("Your {name} is {pct}% full. {} free out of {}.", text::fmt_gb(free, false), text::fmt_gb(total, false));
            Ok((text, json!({"drive": key, "total_bytes": total, "free_bytes": free, "used_percent": pct}), none()))
        }
        What::Memory => {
            let m = memory()?;
            let pct = text::pct(m.used, m.total);
            let text = format!("Memory: {} in use out of {} ({pct}%).", text::fmt_gb(m.used, true), text::fmt_gb(m.total, true));
            Ok((text, json!({"total_bytes": m.total, "used_bytes": m.used, "percent": pct}), none()))
        }
        What::Battery => {
            let Some((pct, charging, plugged)) = battery()? else {
                return Ok(("This PC has no battery.".into(), json!({"present": false}), none()));
            };
            let state = if charging { "charging" } else if plugged { "plugged in" } else { "not charging" };
            Ok((format!("Battery is at {pct}% and {state}."), json!({"present": true, "percent": pct, "charging": charging, "plugged_in": plugged}), none()))
        }
        What::BootTime => {
            let up = uptime_secs();
            let t = ZonedDateTime::now();
            let boot = (&t - up.seconds()).datetime();
            let when = text::inline_when(&text::when_phrase(now(), boot));
            let mut text = format!("This PC last started {when}, {}.", text::ago_words(up));
            if fast_startup_on() {
                text += " Fast Startup is on, so Shut down doesn't reset this. Restart does.";
            }
            let iso = (&t - up.seconds()).strftime("%Y-%m-%dT%H:%M:%S%:z").to_string();
            Ok((text, json!({"boot_time": iso, "uptime_seconds": up, "fast_startup": fast_startup_on()}), none()))
        }
        #[cfg(not(windows))]
        What::Network | What::TopNetwork | What::Slow => {
            Err(ExecErr::say("Sorry, I can't do that yet.")) // `execute` has already refused these
        }
        #[cfg(target_os = "linux")]
        What::AppCrashes | What::SystemCrashes => {
            let (text, data) = crate::linuxlog::report(what == What::SystemCrashes, app);
            Ok((text, data, none()))
        }
        #[cfg(windows)]
        What::Network => {
            let (text, data) = crate::netdiag::diagnose();
            Ok((text, data, none()))
        }
        #[cfg(windows)]
        What::Slow => {
            // the two that need a 0.7 s look run side by side; everything else is read meanwhile
            let sampler = std::thread::spawn(busy_by_program);
            let disk_busy = std::thread::spawn(crate::deep::disk_busy);
            let startup = std::thread::spawn(crate::deep::startup_items);
            let m = memory()?;
            let mut top = memory_by_program();
            top.truncate(5);
            let disk = disk(None).ok();
            let busy = sampler.join().unwrap_or(Busy { cpu: 0.0, top_cpu: vec![], top_io: vec![] });
            let (disk_busy, startup) = (disk_busy.join().ok().flatten(), startup.join().unwrap_or_default());
            let plan = crate::deep::power_plan();
            let data = json!({
                "cpu_percent": busy.cpu.round(),
                "top_cpu": busy.top_cpu.iter().map(|h| json!({"name": h.name, "process": h.process, "percent": (h.value * 10.0).round() / 10.0})).collect::<Vec<_>>(),
                "disk_busy_percent": disk_busy.map(f64::round),
                "top_io": busy.top_io.iter().map(|h| json!({"name": h.name, "process": h.process, "bytes_per_second": h.value.round()})).collect::<Vec<_>>(),
                "startup": startup.iter().map(|s| json!({"name": s.name, "company": s.company, "microsoft": s.is_microsoft(), "all_users": s.all_users, "enabled": s.enabled})).collect::<Vec<_>>(),
                "power_plan": plan.as_ref().map(|p| p.1.clone()), "power_plan_guid": plan.as_ref().map(|p| p.0.clone()),
                "cpu_limit_percent": crate::deep::cpu_limit_percent().map(f64::round),
                "memory_percent": text::pct(m.used, m.total), "used_bytes": m.used, "total_bytes": m.total,
                "top": top.iter().map(|r| json!({"name": r.name, "process": r.process, "processes": r.processes, "bytes": r.bytes})).collect::<Vec<_>>(),
                "disk_drive": disk.as_ref().map(|d| d.1.clone()), "disk_free_bytes": disk.as_ref().map(|d| d.2), "disk_total_bytes": disk.as_ref().map(|d| d.3),
                "uptime_days": uptime_secs() as f64 / 86_400.0, "fast_startup": fast_startup_on(),
            });
            let text = crate::report::build(What::Slow, &data).map(|r| crate::report::plain(&r)).unwrap_or_default();
            Ok((text, data, top))
        }
        #[cfg(windows)]
        What::TopNetwork => {
            let (text, data) = crate::netdiag::top_apps(count);
            Ok((text, data, none()))
        }
        #[cfg(windows)]
        What::AppCrashes | What::SystemCrashes => {
            let scope = if what == What::AppCrashes { crate::crashes::Scope::Apps } else { crate::crashes::Scope::Pc };
            let (text, data) = crate::crashes::report(scope, app);
            Ok((text, data, none()))
        }
        What::TopMemory => {
            let m = memory()?;
            let n = count.unwrap_or(5).clamp(1, 10) as usize;
            let mut rows = memory_by_program();
            rows.truncate(n);
            let items: Vec<String> = rows
                .iter()
                .map(|r| {
                    if r.processes > 1 { format!("{} ({}, {} processes)", r.name, text::fmt_gb(r.bytes, true), r.processes) } else { format!("{} ({})", r.name, text::fmt_gb(r.bytes, true)) }
                })
                .collect();
            let list = match items.len() {
                0 => String::new(),
                1 => items[0].clone(),
                k => format!("{} and {}", items[..k - 1].join(", "), items[k - 1]),
            };
            let mut text = format!(
                "Memory is {}% used: {} of {}. The biggest users are {list}.",
                text::pct(m.used, m.total),
                text::fmt_gb(m.used, true),
                text::fmt_gb(m.total, true)
            );
            if rows.iter().map(|r| r.bytes).sum::<u64>() > m.total {
                text += " Programs share some memory, so these numbers can add up to more than the total.";
            }
            let top: Vec<Value> = rows.iter().map(|r| json!({"name": r.name, "process": r.process, "processes": r.processes, "bytes": r.bytes})).collect();
            Ok((text, json!({"total_bytes": m.total, "used_bytes": m.used, "percent": text::pct(m.used, m.total), "top": top}), rows))
        }
    }
}

// ---------- tests ----------

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(d: u32, h: u32, m: u32, s: u32) -> DateTime {
        jiff::civil::date(2026, 12, d as i8).at(h as i8, m as i8, s as i8, 0)
    }
    #[test]
    fn times_in_state_json_keep_the_format_chrono_wrote() {
        // state.json files written before the move from chrono to jiff must still load, and new ones must look the same.
        let t: DateTime = serde_json::from_str("\"2026-12-14T04:00:00\"").unwrap();
        assert_eq!(t, dt(14, 4, 0, 0));
        assert_eq!(serde_json::to_string(&t).unwrap(), "\"2026-12-14T04:00:00\"");
        let fraction: DateTime = serde_json::from_str("\"2026-12-14T04:00:00.123456789\"").unwrap();
        assert_eq!(fraction.date(), t.date());
        assert!(serde_json::from_str::<DateTime>("\"14/12/2026 04:00\"").is_err());
    }

    #[test]
    fn app_names_match_loosely_but_pick_the_program_not_its_help_file() {
        let apps: Vec<(String, String)> = ["IDM Help", "Internet Download Manager", "Uninstall IDM", "TreeSize Free", "TreeSize Free (Administrator)", "TreeSize Free Help", "Notepad", "Microsoft Edge"]
            .iter()
            .map(|n| (n.to_string(), format!("id:{n}")))
            .collect();
        let name = |q: &str| best_app(&apps, q).map(|(n, _, exact)| (n, exact));
        assert_eq!(name("internet download manager"), Some(("Internet Download Manager".into(), true)));
        assert_eq!(name("internet download"), Some(("Internet Download Manager".into(), false)));
        assert_eq!(name("idm"), Some(("Internet Download Manager".into(), false)), "the initials, and not IDM Help");
        assert_eq!(name("internet downlaod manager").map(|x| x.0), Some("Internet Download Manager".into()), "one swapped pair of letters");
        assert_eq!(name("treesize").map(|x| x.0), Some("TreeSize Free".into()), "not the Administrator entry or the help file");
        assert_eq!(name("idm help").map(|x| x.0), Some("IDM Help".into()), "the help file when asked for");
        assert_eq!(name("notpad").map(|x| x.0), Some("Notepad".into()), "a slip in a word of five letters or more");
        assert_eq!(name("edgy"), None, "but not in a short one");
        assert_eq!(name("pod bay doors"), None);
        assert_eq!(name("  "), None);
    }

    fn at(s: &str) -> When {
        When { at: Some(s.into()), in_minutes: None }
    }
    fn mins(n: u32) -> When {
        When { at: None, in_minutes: Some(n) }
    }

    #[test]
    fn resolve_when_picks_next_occurrence() {
        let now = dt(13, 21, 40, 20);
        assert_eq!(resolve_when(now, &at("04:00")), Some(dt(14, 4, 0, 0)));
        assert_eq!(resolve_when(now, &at("22:00")), Some(dt(13, 22, 0, 0)));
        assert_eq!(resolve_when(now, &at("21:40")), Some(dt(14, 21, 40, 0))); // this minute has passed
        assert_eq!(resolve_when(now, &mins(30)), Some(dt(13, 22, 10, 0)));
        assert_eq!(resolve_when(dt(13, 21, 40, 50), &mins(30)), Some(dt(13, 22, 11, 0))); // rounds up, never down to 29 minutes
        assert_eq!(resolve_when(dt(13, 23, 50, 0), &mins(20)), Some(dt(14, 0, 10, 0)));
        assert_eq!(resolve_when(now, &mins(0)), None);
        assert_eq!(resolve_when(now, &When::default()), None);
        assert_eq!(resolve_when(now, &mins(99_999)), Some(dt(14, 21, 40, 0))); // capped at 24 hours
        assert_eq!(resolve_when(now, &at("25:99")), None);
    }

    #[test]
    fn disabled_tool_is_explained_and_refused() {
        // The model now sees every tool, so it can name one that is off. The app then explains instead of acting.
        let all = build_grammar(&Prefs::default());
        assert!(all.contains("close_app") && all.contains("shutdown") && all.contains("launch_app") && all.contains("open_url") && all.contains("set_volume") && all.contains("system_info"));
        let (t, s) = (dt(13, 21, 40, 0), State::default());
        let cases: [(Action, fn(&mut Prefs), &str); 7] = [
            (Action::Shutdown { when: When::default() }, |p| p.tools.power.enabled = false, "Power actions are turned off in Settings."),
            (Action::LaunchApp { app: "Notepad".into(), when: When::default() }, |p| p.tools.launch_app.enabled = false, "Opening apps is turned off in Settings."),
            (Action::OpenUrl { url: "https://bbc.com".into(), when: When::default() }, |p| p.tools.open_url.enabled = false, "Opening websites is turned off in Settings."),
            (Action::SetVolume { level: 40, when: When::default() }, |p| p.tools.volume.enabled = false, "Changing the volume is turned off in Settings."),
            (Action::SystemInfo { what: What::Memory, drive: None, count: None, app: None }, |p| p.tools.system_info.enabled = false, "System info is turned off in Settings."),
            (Action::CloseApp { app: "Notepad".into(), when: When::default() }, |p| p.tools.close_app.enabled = false, "Closing apps is turned off in Settings."),
            (Action::Restart { when: at("04:00") }, |p| p.tools.schedule.enabled = false, "Scheduling is turned off in Settings."),
        ];
        for (action, turn_off, message) in cases {
            let mut p = Prefs::default();
            turn_off(&mut p);
            assert!(!p.allows(&action));
            match plan(action.clone(), &p, &s, t) {
                Plan::Disabled(m) => assert_eq!(m, message),
                _ => panic!("{action:?} should be refused"),
            }
            // defence in depth: execute() refuses on its own
            let job = Job { action, fire_at: None, replace: false };
            let err = execute(&job, &p).err().expect("execute must refuse");
            assert_eq!((err.code, err.text.as_str()), ("tool_disabled", message));
        }
        // with scheduling off only the timed part is refused: "open notepad" is fine
        let mut p = Prefs::default();
        p.tools.schedule.enabled = false;
        assert!(p.allows(&Action::SetVolume { level: 10, when: When::default() }));
        assert!(!p.allows(&Action::SetVolume { level: 10, when: mins(5) }));
        // the grammar can still be built without a tool (not used while the model sees them all)
        p.tools.power.enabled = false;
        assert!(!build_grammar(&p).contains("shutdown"));
    }

    #[test]
    fn cancelling_updates_the_done_card() {
        unsafe { std::env::set_var("PCPILOT_DRY_RUN", "1") };
        let t = now();
        let job = Job { action: Action::Shutdown { when: at("04:00") }, fire_at: Some(t + 1.hours()), replace: false };
        let card = |state| Msg { id: 1, who: Who::Bot, text: String::new(), card: Some(Card { job: job.clone(), title: "Shut down this PC?".into(), detail: String::new(), state }), rows: vec![], report: None, ask: None, open_settings: false, born: None };
        let mk = || {
            let mut st = State::default();
            st.convs.push(Conv { id: 1, title: "x".into(), msgs: vec![card(CardState::Done("Done.".into()))] });
            add_pending(&mut st, Pending { id: 7, job: job.clone(), kind: Kind::Shutdown, fire_at: t + 1.hours() });
            st
        };
        let state_of = |st: &State| st.convs[0].msgs[0].card.as_ref().unwrap().state.clone();
        let mut st = mk();
        cancel_pending(&mut st, 7); // the strip button
        assert_eq!(state_of(&st), CardState::Undone);
        assert!(st.pending.is_empty());
        let mut st = mk();
        assert_eq!(cancel_all(&mut st), 1); // the spoken "cancel"
        assert_eq!(state_of(&st), CardState::Undone);
        let mut st = mk();
        add_pending(&mut st, Pending { id: 8, job: Job { replace: true, ..job.clone() }, kind: Kind::Shutdown, fire_at: t + 2.hours() }); // replaced
        assert_eq!(state_of(&st), CardState::Undone);
    }

    #[test]
    fn every_visible_string_starts_with_a_capital() {
        let (t, st) = (dt(13, 21, 40, 0), State::default());
        let caps = |s: &str| assert!(s.chars().next().is_some_and(|c| !c.is_lowercase()), "starts in lower case: {s:?}"); // a digit ("4am ...") is fine
        let jobs = [
            Action::Shutdown { when: at("04:00") },
            Action::Restart { when: mins(30) },
            Action::Sleep { when: When::default() },
            Action::SetVolume { level: 40, when: When::default() },
            Action::OpenUrl { url: "https://youtube.com/watch".into(), when: When::default() },
            Action::SystemInfo { what: What::Disk, drive: Some("D".into()), count: None, app: None },
            Action::SystemInfo { what: What::TopMemory, drive: None, count: Some(3), app: None },
            Action::SystemInfo { what: What::BootTime, drive: None, count: None, app: None },
            Action::Nothing { say: "i can't do that.".into() },
        ];
        for a in jobs {
            match plan(a, &Prefs::default(), &st, t) {
                Plan::Card { title, detail, .. } => {
                    caps(&title);
                    detail.lines().for_each(caps);
                    caps(&text::confirm_line(&title, &detail));
                }
                Plan::Reply(m) => caps(&m),
                _ => {}
            }
        }
        let mut off = Prefs::default();
        off.tools.power.enabled = false;
        off.tools.launch_app.enabled = false;
        off.tools.open_url.enabled = false;
        off.tools.volume.enabled = false;
        off.tools.system_info.enabled = false;
        off.tools.close_app.enabled = false;
        off.tools.schedule.enabled = false;
        for a in [Action::CloseApp { app: "x".into(), when: When::default() }, Action::Shutdown { when: When::default() }, Action::LaunchApp { app: "x".into(), when: When::default() }, Action::OpenUrl { url: "https://a.b".into(), when: When::default() }, Action::SetVolume { level: 1, when: When::default() }, Action::SystemInfo { what: What::Memory, drive: None, count: None, app: None }, Action::Cancel] {
            if let Plan::Disabled(m) = plan(a, &off, &st, t) {
                caps(&m);
            }
        }
        // pending labels, answers, model-sourced text and the display helpers
        let p = Pending { id: 1, job: Job { action: Action::Shutdown { when: at("04:00") }, fire_at: None, replace: false }, kind: Kind::Shutdown, fire_at: dt(14, 4, 0, 0) };
        caps(&p.label(t));
        caps(&friendly_name("pcpilot.exe"));
        caps(&friendly_name("qbittorrent.exe"));
        for s in ["shut down my pc at 4am!!", "i'm going out", "pc is slow", "open spotify", "4am shutdown please", "  what's the weather"] {
            caps(&text::display_user_text(&text::title_from_message(s)));
            caps(&text::display_user_text(s));
        }
        for s in ["sorry, no", "  i can't", "\u{7}hello"] {
            caps(&text::sanitize_say(s));
        }
        caps(text::greeting(9));
    }
    #[test]
    fn actions_roundtrip_json() {
        let a: Action = serde_json::from_str(r#"{"action":"shutdown","at":"04:00"}"#).unwrap();
        assert_eq!(a, Action::Shutdown { when: at("04:00") });
        let a: Action = serde_json::from_str(r#"{"action":"restart","in_minutes":30}"#).unwrap();
        assert_eq!(a, Action::Restart { when: mins(30) });
        let a: Action = serde_json::from_str(r#"{"action":"sleep"}"#).unwrap();
        assert_eq!(a, Action::Sleep { when: When::default() });
        let a: Action = serde_json::from_str(r#"{"action":"set_volume","level":40}"#).unwrap();
        assert_eq!(a, Action::SetVolume { level: 40, when: When::default() });
        let a: Action = serde_json::from_str(r#"{"action":"system_info","what":"top_memory","count":3}"#).unwrap();
        assert_eq!(a, Action::SystemInfo { what: What::TopMemory, drive: None, count: Some(3), app: None });
        let a: Action = serde_json::from_str(r#"{"action":"none","say":"I can't do that yet."}"#).unwrap();
        assert!(matches!(a, Action::Nothing { .. }));
        assert_eq!(serde_json::to_string(&Action::Cancel).unwrap(), r#"{"action":"cancel"}"#);
        assert!(serde_json::from_str::<Action>(r#"{"action":"format_disk"}"#).is_err());
    }

    #[test]
    fn prefs_with_a_byte_order_mark_are_read() {
        let dir = std::env::temp_dir().join(format!("pcpilot_bom_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut p = Prefs::default();
        p.first_run_done = true;
        p.tools.power.enabled = false;
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend(serde_json::to_vec(&p).unwrap());
        fs::write(dir.join("prefs.json"), bytes).unwrap();
        let q = Prefs::load(&dir);
        assert!(q.first_run_done && !q.tools.power.enabled, "the file must not be treated as corrupt");
        assert!(!dir.join("prefs.json.bad").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_or_unknown_prefs_fall_back_to_first_run() {
        let dir = std::env::temp_dir().join(format!("pcpilot_t_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(!Prefs::load(&dir).first_run_done); // missing
        fs::write(dir.join("prefs.json"), "{ this is not json").unwrap();
        assert!(!Prefs::load(&dir).first_run_done);
        assert!(dir.join("prefs.json.bad").exists() && !dir.join("prefs.json").exists());
        let mut p = Prefs::default();
        p.first_run_done = true;
        p.schema = 7;
        fs::write(dir.join("prefs.json"), serde_json::to_vec(&p).unwrap()).unwrap();
        assert!(!Prefs::load(&dir).first_run_done); // unknown schema
        p.schema = 1;
        p.save(&dir);
        assert!(Prefs::load(&dir).first_run_done);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn friendly_names_and_grouping_names() {
        assert_eq!(friendly_name("svchost.exe"), "Windows services");
        assert_eq!(friendly_name("Memory Compression"), "Windows memory compression");
        assert_eq!(friendly_name("chrome.exe"), "Chrome");
        assert_eq!(friendly_name("rustc.exe"), "Rustc");
        assert_eq!(friendly_name("Code.exe"), "VS Code");
        assert_eq!(friendly_name("System"), "Windows System");
    }

    #[test]
    fn thirty_minutes_reads_as_thirty_minutes() {
        let p = Prefs::default();
        for secs in [0, 10, 29, 30, 31, 50, 59] {
            let t = dt(13, 3, 47, secs);
            match plan(Action::Restart { when: mins(30) }, &p, &State::default(), t) {
                Plan::Card { detail, .. } => assert!(detail.contains("in 30 minutes"), "{secs}s: {detail}"),
                _ => panic!(),
            }
        }
    }

    #[test]
    fn plan_wording() {
        let p = Prefs::default();
        let s = State::default();
        let t = dt(13, 21, 40, 0);
        let a = Action::Shutdown { when: at("04:00") };
        match plan(a, &p, &s, t) {
            Plan::Card { title, detail, ask, .. } => {
                assert_eq!(title, "Shut down this PC?");
                assert!(detail.contains("Tomorrow at") && detail.contains("in 6 hours 20 minutes"), "{detail}");
                assert!(ask);
            }
            _ => panic!("expected a card"),
        }
        let off = Action::Shutdown { when: When::default() };
        let mut p2 = p.clone();
        p2.tools.power.enabled = false;
        assert!(matches!(plan(off, &p2, &s, t), Plan::Disabled(m) if m == "Power actions are turned off in Settings."));
        assert!(matches!(plan(Action::Nothing { say: String::new() }, &p, &s, t), Plan::Reply(m) if m.starts_with("Sorry, I can't do that yet. I can turn off")));
        let url = Action::OpenUrl { url: "https://youtube.com/watch?v=1".into(), when: When::default() };
        match plan(url, &p, &s, t) {
            Plan::Card { title, .. } => assert_eq!(title, "Open youtube.com?"),
            _ => panic!(),
        }
        let bad = Action::OpenUrl { url: "http://x.com".into(), when: When::default() };
        assert!(matches!(plan(bad, &p, &s, t), Plan::Reply(_)));
    }

    #[test]
    fn read_only_answers_are_real() {
        let disk = system_info(What::Disk, Some("C"), None, None).ok().unwrap();
        let start = if cfg!(windows) { "Your C: drive is " } else { "Your main disk is " };
        assert!(disk.0.starts_with(start), "{}", disk.0);
        let err = system_info(What::Disk, Some("Q"), None, None).err();
        if let Some(e) = err {
            assert_eq!(e.text, "I couldn't find a Q: drive on this PC.");
        }
        let mem = system_info(What::Memory, None, None, None).ok().unwrap();
        assert!(mem.0.starts_with("Memory: "), "{}", mem.0);
        let top = system_info(What::TopMemory, None, Some(3), None).ok().unwrap();
        assert!(top.2.len() == 3 && top.2[0].bytes >= top.2[1].bytes);
        assert!(system_info(What::BootTime, None, None, None).ok().unwrap().0.starts_with("This PC last started"));
    }

    #[test]
    fn turning_a_tool_off_cancels_its_pending_items() {
        // dry run: cancel_one only prints
        unsafe { std::env::set_var("PCPILOT_DRY_RUN", "1") };
        let t = now();
        let mk = |id, action| Pending { id, job: Job { action, fire_at: Some(t + 1.hours()), replace: false }, kind: Kind::Task, fire_at: t + 1.hours() };
        let mut st = State::default();
        st.pending.push(mk(1, Action::LaunchApp { app: "Notepad".into(), when: mins(60) }));
        st.pending.push(mk(2, Action::OpenUrl { url: "https://example.com".into(), when: mins(60) }));
        let mut p = Prefs::default();
        p.tools.launch_app.enabled = false;
        cancel_disabled(&mut st, &p);
        assert_eq!(st.pending.len(), 1);
        assert_eq!(st.pending[0].id, 2);
        p.tools.schedule.enabled = false; // scheduling off cancels everything timed
        cancel_disabled(&mut st, &p);
        assert!(st.pending.is_empty());
    }

    /// Run on purpose: `cargo test volume_roundtrip -- --ignored`. Changes the volume through execute(), then puts it back.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn volume_roundtrip() {
        let before = volume(None).unwrap();
        let target = if before == 33 { 34 } else { 33 };
        let job = Job { action: Action::SetVolume { level: target, when: When::default() }, fire_at: None, replace: false };
        let out = execute(&job, &Prefs::default()).ok().expect("volume set");
        assert_eq!(out.text, format!("Done. The volume is now {target}%."));
        assert_eq!(volume(None).unwrap(), target);
        assert_eq!(volume(Some(before)).unwrap(), before); // restored
    }
    #[cfg(windows)]
    /// The one allowed real power check: schedule a shutdown in an hour, then cancel it at once.
    #[test]
    #[ignore]
    fn real_schedule_and_cancel_shutdown() {
        struct Abort; // whatever happens, leave no shutdown pending
        impl Drop for Abort {
            fn drop(&mut self) {
                let _ = Command::new("shutdown").arg("/a").creation_flags(0x0800_0000).output();
            }
        }
        let _guard = Abort;
        let mut p = Prefs::default();
        p.tools.power.confirm = Confirm::Allow;
        let t = now();
        let job = Job { action: Action::Shutdown { when: mins(60) }, fire_at: Some(t + 60.minutes()), replace: false };
        let out = execute(&job, &p).ok().expect("scheduled");
        let pending = out.pending.expect("pending item");
        assert_eq!(pending.kind, Kind::Shutdown);
        let mut st = State::default();
        add_pending(&mut st, pending);
        let n = cancel_all(&mut st);
        assert_eq!(n, 1);
        assert!(run("shutdown", &["/a"]).is_err(), "nothing should be left to abort"); // /a fails when no shutdown is pending
    }

    #[cfg(windows)]
    fn procs(list: &[(u32, &str)]) -> Vec<(u32, String)> {
        list.iter().map(|(p, n)| (*p, n.to_string())).collect()
    }

    #[cfg(windows)]
    #[test]
    fn close_app_finds_the_program_and_refuses_the_ones_windows_needs() {
        let ps = procs(&[(4, "system"), (10, "chrome"), (11, "chrome"), (12, "spotify"), (13, "explorer"), (14, "svchost"), (15, "msedge"), (16, "msedgewebview2"), (17, "pcpilot"), (18, "notepad"), (19, "notepad++")]);
        let ok = |q: &str| resolve_running(q, &ps, 999).map(|r| (r.base, r.pids.len()));
        assert_eq!(ok("Chrome"), Ok(("chrome".into(), 2)));
        assert_eq!(ok("the chrome.exe"), Ok(("chrome".into(), 2)));
        assert_eq!(ok("Google Chrome"), Ok(("chrome".into(), 2)));
        assert_eq!(ok("edge"), Ok(("msedge".into(), 1)));
        assert_eq!(ok("spot"), Ok(("spotify".into(), 1))); // a unique start of a name
        assert_eq!(ok("notepad"), Ok(("notepad".into(), 1))); // exact wins over notepad++
        assert_eq!(ok("zoom"), Err("Zoom isn't running.".into()));
        assert!(ok("msedg").is_err_and(|e| e.starts_with("More than one program matches"))); // never a guess between several
        assert_eq!(ok(""), Err("Tell me which app to close.".into()));
        // Windows' own programs and this app: refused by name, and never reached by a partial name
        for q in ["explorer", "svchost", "system", "Windows Explorer.exe", "csrss"] {
            assert!(ok(q).is_err(), "{q} must not be closable");
        }
        assert!(ok("explorer").is_err_and(|e| e == "I won't close Windows Explorer. This PC needs it to keep working."));
        assert!(ok("sys").is_err_and(|e| e.ends_with("isn't running."))); // "sys" must not reach "system"
        assert!(ok("pcpilot").is_err_and(|e| e.contains("would close me")));
        // this process is never in the list of ids to stop
        assert!(resolve_running("pcpilot2", &procs(&[(5, "pcpilot2")]), 5).is_err());
    }

    #[cfg(windows)]
    /// A real program of our own (a copy of cmd.exe with a made-up name, kept waiting on its input) is stopped, and nothing else is.
    #[test]
    fn close_app_stops_only_the_named_program() {
        use std::process::Stdio;
        let name = format!("pcptest{}", std::process::id());
        let exe = std::env::temp_dir().join(format!("{name}.exe"));
        fs::copy(r"C:\Windows\System32\cmd.exe", &exe).expect("copy cmd");
        // stdin stays open (piped, never closed), so cmd keeps waiting for a command
        let mut child = Command::new(&exe).args(["/q", "/k"]).stdin(Stdio::piped()).stdout(Stdio::null()).creation_flags(0x0800_0000).spawn().expect("start the test program");
        std::thread::sleep(std::time::Duration::from_millis(400));
        let (t, s, p) = (dt(13, 21, 40, 0), State::default(), Prefs::default());
        // a dry run finds it, says it closed it, and leaves it running
        assert!(close_app(&name, true).is_ok_and(|m| m.starts_with("Done. Closed")));
        assert!(child.try_wait().unwrap().is_none(), "a dry run must not stop anything");
        // the card always asks, even when the tool is set to "do it without asking"
        let mut allow = p.clone();
        allow.tools.close_app.confirm = Confirm::Allow;
        match plan(Action::CloseApp { app: name.clone(), when: When::default() }, &allow, &s, t) {
            Plan::Card { ask, title, detail, .. } => {
                assert!(ask);
                assert_eq!(title, format!("Close {}?", text::capitalise_first(&name)));
                assert!(detail.contains("Unsaved work in it will be lost."));
            }
            _ => panic!("expected a card"),
        }
        // the real thing
        assert!(close_app(&name, false).is_ok_and(|m| m.starts_with("Done. Closed")));
        let mut code = None;
        for _ in 0..50 {
            if let Some(c) = child.try_wait().unwrap() {
                code = Some(c);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let _ = child.kill();
        let _ = fs::remove_file(&exe);
        assert!(code.is_some(), "the program should have stopped");
        assert!(close_app(&name, false).is_err_and(|e| e.text.ends_with("isn't running.")));
    }

    #[test]
    fn voice_always_asks_even_when_a_tool_is_set_to_skip_confirmation() {
        let (t, s) = (dt(13, 21, 40, 0), State::default());
        let mut p = Prefs::default();
        p.tools.power.confirm = Confirm::Allow;
        p.tools.volume.confirm = Confirm::Allow;
        let act = || Action::SetVolume { level: 30, when: When::default() };
        let asks = |p: &Prefs, a: Action, voice: bool| match plan_with(a, p, &s, t, voice) {
            Plan::Card { ask, .. } => ask,
            _ => panic!("expected a card"),
        };
        assert!(!asks(&p, act(), false), "typed text keeps the user's setting");
        assert!(asks(&p, act(), true), "voice asks anyway");
        assert!(asks(&p, Action::Shutdown { when: When::default() }, true));
        // a question is read-only: no card to confirm
        assert!(!asks(&p, Action::SystemInfo { what: What::Memory, drive: None, count: None, app: None }, true));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn what_linux_cannot_do_yet_is_said_plainly_and_refused() {
        let (t, s, p) = (dt(13, 21, 40, 0), State::default(), Prefs::default());
        let info = |what| Action::SystemInfo { what, drive: None, count: None, app: None };
        for a in [Action::CloseApp { app: "Files".into(), when: mins(5) }, info(What::Network), info(What::TopNetwork)] {
            let Plan::Reply(m) = plan(a.clone(), &p, &s, t) else { panic!("{a:?} should be answered, not acted on") };
            assert!(m.ends_with("on Linux yet."), "{m}");
            let err = execute(&Job { action: a, fire_at: None, replace: false }, &p).err().expect("execute must refuse");
            assert_eq!(err.text, m);
        }
    }

    #[test]
    fn close_app_prefs_load_from_an_older_file() {
        // a prefs.json from before this tool existed still loads, with the tool on
        let mut v = serde_json::to_value(Prefs::default()).unwrap();
        v["tools"].as_object_mut().unwrap().remove("close_app");
        let p: Prefs = serde_json::from_value(v).unwrap();
        assert!(p.tools.close_app.enabled && p.tools.close_app.confirm == Confirm::Ask);
        let a: Action = serde_json::from_str(r#"{"action":"close_app","app":"Chrome","in_minutes":5}"#).unwrap();
        assert_eq!(a, Action::CloseApp { app: "Chrome".into(), when: mins(5) });
    }

    #[test]
    fn floating_button_settings_load_from_an_older_file() {
        // a prefs.json from before the floating button existed still loads, with the button on and no remembered place
        let mut v = serde_json::to_value(Prefs::default()).unwrap();
        v.as_object_mut().unwrap().remove("button");
        v.as_object_mut().unwrap().remove("button_pos");
        let p: Prefs = serde_json::from_value(v).unwrap();
        assert!(p.button && p.button_pos.is_none());
        // and a saved place survives a round trip
        let mut q = Prefs::default();
        q.button = false;
        q.button_pos = Some([1200.5, 640.0]);
        let back: Prefs = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
        assert!(!back.button && back.button_pos == Some([1200.5, 640.0]));
    }
}
