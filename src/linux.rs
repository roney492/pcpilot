//! What Linux needs in place of the Win32 calls: the installed-apps list, GNOME settings, disk, memory and battery,
//! logind power and systemd user timers. Commands run here or in `actions` get fixed words, numbers and paths, never a shell.
use crate::actions::{Row, data_dir, dry_run, friendly_name, log, run, write_atomic};
use chrono::NaiveDateTime;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

// ---------- apps ----------

/// What people say on Windows, to what Ubuntu calls it. A match through here is never "exact", so it asks first.
const APP_ALIASES: &[(&str, &str)] = &[
    ("notepad", "text editor"), ("file explorer", "files"), ("windows explorer", "files"), ("explorer", "files"),
    ("task manager", "system monitor"), ("command prompt", "terminal"), ("word", "libreoffice writer"),
    ("excel", "libreoffice calc"), ("powerpoint", "libreoffice impress"),
];

pub fn alias(query: &str) -> Option<&'static str> {
    APP_ALIASES.iter().find(|(k, _)| *k == query).map(|(_, v)| *v)
}

/// The name a .desktop file shows in the app grid, or None when it shows nothing there.
fn entry_name(txt: &str) -> Option<String> {
    let mut main = false;
    let (mut name, mut app) = (None, false);
    for line in txt.lines().map(str::trim) {
        if line.starts_with('[') {
            main = line == "[Desktop Entry]";
        } else if let Some((k, v)) = line.split_once('=').filter(|_| main) {
            match (k.trim(), v.trim()) {
                ("Name", v) => name = Some(v.to_string()),
                ("Type", v) => app = v == "Application",
                ("NoDisplay" | "Hidden", "true") => return None,
                _ => {}
            }
        }
    }
    name.filter(|n| app && !n.is_empty())
}

/// (name, .desktop path) for each app. An earlier folder wins, so a user's file hides the system's one of the same name.
fn apps_in(folders: &[PathBuf]) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    let mut out = vec![];
    for dir in folders {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "desktop") || !seen.insert(e.file_name()) {
                continue;
            }
            if let Some(name) = fs::read_to_string(&path).ok().and_then(|t| entry_name(&t)) {
                out.push((name, path.to_string_lossy().into_owned()));
            }
        }
    }
    out
}

pub fn installed_apps() -> Vec<(String, String)> {
    let shared = env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut folders: Vec<PathBuf> = dirs::data_dir().into_iter().collect();
    folders.extend(env::split_paths(&shared));
    folders.push("/var/lib/snapd/desktop".into()); // not on the path when started by a systemd timer
    folders.push("/var/lib/flatpak/exports/share".into());
    apps_in(&folders.iter().map(|d| d.join("applications")).collect::<Vec<_>>())
}

/// Runs a program that starts another one. The started program would keep any pipe it inherits open and leave us
/// waiting until it quits, so there are none.
pub fn hand_over(exe: &str, args: &[&str]) -> Result<(), String> {
    if dry_run() {
        log(&format!("DRY RUN: {exe} {}", args.join(" ")));
        return Ok(());
    }
    detached(exe, args)
}

fn detached(exe: &str, args: &[&str]) -> Result<(), String> {
    let status = Command::new(exe).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map_err(|e| e.to_string())?;
    if status.success() { Ok(()) } else { Err(format!("{exe} {}: {status}", args.join(" "))) }
}

/// One GNOME interface setting, such as "color-scheme". None without GNOME.
pub fn gsetting(key: &str) -> Option<String> {
    let out = Command::new("gsettings").args(["get", "org.gnome.desktop.interface", key]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_string())
}

// ---------- power ----------

/// Asks logind to power off or restart at a moment, so the seconds are exact and one call takes it back.
pub fn schedule_power(restart: bool, secs: i64) -> Result<(), String> {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())? + std::time::Duration::from_secs(secs.max(0) as u64);
    logind(&["ScheduleShutdown", "st", if restart { "reboot" } else { "poweroff" }, &at.as_micros().to_string()])
}

pub fn abort_power() -> Result<(), String> {
    logind(&["CancelScheduledShutdown"])
}

fn logind(method: &[&str]) -> Result<(), String> {
    let mut args = vec!["call", "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager"];
    args.extend_from_slice(method);
    run("busctl", &args)
}

// ---------- timed jobs: systemd user timers, which survive a restart as Task Scheduler's tasks do ----------

fn unit_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(env::temp_dir).join("systemd").join("user")
}

/// One word of an ExecStart line: systemd reads `%` and `$` as its own, and quotes like C.
fn unit_word(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%").replace('$', "$$"))
}

/// The .service and .timer for one job. `KillMode=process`: an app the job opens must outlive the job.
fn units(exe: &str, data: Option<&str>, id: u64, at: NaiveDateTime, what: &str) -> (String, String) {
    let mut cmd = format!("{} --do {id}", unit_word(exe));
    if let Some(d) = data {
        cmd += &format!(" --data-dir {}", unit_word(d)); // test hook: keep the timer on the test folder
    }
    let about: String = format!("PC Pilot will {what} at {}. Open PC Pilot to cancel it.", at.format("%H:%M")).chars().filter(|c| !c.is_control()).collect();
    let about = about.replace('%', "%%");
    let service = format!("[Unit]\nDescription={about}\n\n[Service]\nType=oneshot\nExecStart={cmd}\nKillMode=process\n");
    let timer = format!(
        "[Unit]\nDescription={about}\n\n[Timer]\nOnCalendar={}\nAccuracySec=1s\n\n[Install]\nWantedBy=timers.target\n",
        at.format("%Y-%m-%d %H:%M:%S")
    );
    (service, timer)
}

// ponytail: a job missed while signed out leaves its two files behind (they never fire); sweep at start if that matters.
pub fn schedule_task(id: u64, at: NaiveDateTime, what: &str) -> Result<(), String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let data = env::var_os("PCPILOT_DATA_DIR").map(|_| data_dir().to_string_lossy().into_owned());
    let (service, timer) = units(&exe.to_string_lossy(), data.as_deref(), id, at, what);
    let base = unit_dir().join(format!("pcpilot_{id}"));
    if dry_run() {
        log(&format!("DRY RUN: timer units\n{service}\n{timer}"));
    } else {
        write_atomic(&base.with_extension("service"), service.as_bytes()).map_err(|e| e.to_string())?;
        write_atomic(&base.with_extension("timer"), timer.as_bytes()).map_err(|e| e.to_string())?;
    }
    let r = run("systemctl", &["--user", "daemon-reload"]).and_then(|()| run("systemctl", &["--user", "enable", "--now", &format!("pcpilot_{id}.timer")]));
    if r.is_err() {
        let _ = unschedule(id); // leave nothing behind that the app does not list
    }
    r
}

pub fn unschedule(id: u64) -> Result<(), String> {
    let r = run("systemctl", &["--user", "disable", "--now", &format!("pcpilot_{id}.timer")]);
    if !dry_run() {
        let base = unit_dir().join(format!("pcpilot_{id}"));
        let _ = fs::remove_file(base.with_extension("service"));
        let _ = fs::remove_file(base.with_extension("timer"));
    }
    let _ = run("systemctl", &["--user", "daemon-reload"]);
    r
}

// ---------- read-only system information ----------

/// (bytes free to this user, total bytes) of the disk holding `path`.
pub fn disk_space(path: &Path) -> Option<(u64, u64)> {
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| (s.f_bavail as u64 * s.f_frsize as u64, s.f_blocks as u64 * s.f_frsize as u64))
}

/// A "Name:   1234 kB" line of a /proc file, in bytes.
fn kib(txt: &str, key: &str) -> Option<u64> {
    let v = txt.lines().find_map(|l| l.strip_prefix(key))?.split_whitespace().next()?.parse::<u64>().ok()?;
    Some(v * 1024)
}

/// (total, used) memory in bytes.
pub fn memory() -> Option<(u64, u64)> {
    let t = fs::read_to_string("/proc/meminfo").ok()?;
    let (total, free) = (kib(&t, "MemTotal:")?, kib(&t, "MemAvailable:")?);
    Some((total, total.saturating_sub(free)))
}

/// Resident memory per program name, biggest first.
pub fn memory_by_program() -> Vec<Row> {
    let mut groups: HashMap<String, Row> = HashMap::new();
    for e in fs::read_dir("/proc").into_iter().flatten().flatten() {
        if !e.file_name().as_encoded_bytes().iter().all(u8::is_ascii_digit) {
            continue;
        }
        let Ok(status) = fs::read_to_string(e.path().join("status")) else { continue };
        let Some(bytes) = kib(&status, "VmRSS:") else { continue }; // kernel threads have none
        // the full program name when it is ours to read, else the kernel's 15 letters of it
        let exe = fs::read_link(e.path().join("exe")).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().trim_end_matches(" (deleted)").to_string()));
        let Some(base) = exe.or_else(|| status.lines().find_map(|l| l.strip_prefix("Name:")).map(|n| n.trim().to_string())) else { continue };
        let row = groups.entry(base.to_lowercase()).or_insert_with(|| Row { name: friendly_name(&base), process: base.clone(), processes: 0, bytes: 0 });
        row.processes += 1;
        row.bytes += bytes;
    }
    let mut rows: Vec<Row> = groups.into_values().collect();
    rows.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    rows
}

/// (percent, charging, plugged in) of the PC's own battery; None when there is none.
pub fn battery() -> Option<(u8, bool, bool)> {
    for e in fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten() {
        let read = |f: &str| fs::read_to_string(e.path().join(f)).unwrap_or_default().trim().to_string();
        // "Device" scope is a mouse or a headset, not this PC
        if read("type") != "Battery" || read("scope") == "Device" {
            continue;
        }
        let Ok(pct) = read("capacity").parse::<u8>() else { continue };
        let status = read("status");
        return Some((pct.min(100), status == "Charging", status != "Discharging"));
    }
    None
}

pub fn uptime_secs() -> i64 {
    fs::read_to_string("/proc/uptime").ok().and_then(|t| t.split('.').next()?.parse().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_files_become_the_apps_list() {
        let root = env::temp_dir().join(format!("pcpilot_apps_{}", std::process::id()));
        let (user, system) = (root.join("user"), root.join("system"));
        fs::create_dir_all(&user).unwrap();
        fs::create_dir_all(&system).unwrap();
        let entry = |name: &str, more: &str| format!("[Desktop Entry]\nType=Application\nName={name}\nName[de]=Anders\n{more}\n[Desktop Action new]\nName=New window\nNoDisplay=true\n");
        fs::write(system.join("editor.desktop"), entry("Text Editor", "")).unwrap();
        fs::write(system.join("helper.desktop"), entry("Helper", "NoDisplay=true")).unwrap();
        fs::write(system.join("gone.desktop"), entry("Gone", "")).unwrap();
        fs::write(user.join("gone.desktop"), entry("Gone", "Hidden=true")).unwrap(); // the user removed it
        fs::write(system.join("link.desktop"), "[Desktop Entry]\nType=Link\nName=A link\n").unwrap();
        fs::write(system.join("notes.txt"), "not an app").unwrap();
        let names: Vec<String> = apps_in(&[user, system]).into_iter().map(|a| a.0).collect();
        assert_eq!(names, ["Text Editor"]);
        assert_eq!(alias("notepad"), Some("text editor"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn timer_units_quote_paths_and_keep_opened_apps_alive() {
        let at = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap().and_hms_opt(4, 0, 0).unwrap();
        let (service, timer) = units("/opt/my apps/pcpilot", Some("/tmp/50% $HOME"), 7, at, "open 100% Orange\nExecStart=/bin/sh");
        assert!(service.contains("ExecStart=\"/opt/my apps/pcpilot\" --do 7 --data-dir \"/tmp/50%% $$HOME\"\n"), "{service}");
        assert!(service.contains("KillMode=process\n"));
        assert_eq!(service.matches("\nExecStart=").count(), 1, "an app name cannot add a line: {service}");
        assert!(service.contains("100%% Orange"));
        assert!(timer.contains("OnCalendar=2026-12-14 04:00:00\n"), "{timer}");
    }

    #[test]
    fn a_launched_program_that_stays_open_does_not_hold_us() {
        let t = std::time::Instant::now();
        detached("sh", &["-c", "sleep 3 &"]).unwrap();
        assert!(t.elapsed().as_secs() < 2, "waited for the launched program");
        assert!(detached("false", &[]).is_err());
    }

    #[test]
    fn proc_files_are_read() {
        assert_eq!(kib("MemTotal:       16000 kB\nMemAvailable:    4000 kB\n", "MemAvailable:"), Some(4000 * 1024));
        let (total, used) = memory().unwrap();
        assert!(used > 0 && used < total);
        assert!(uptime_secs() > 0);
        let (free, size) = disk_space(Path::new("/")).unwrap();
        assert!(free <= size && size > 0);
    }
}
