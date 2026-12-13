//! Crash and reliability history: "why did my app crash", "why did my PC restart", "when did it last blue screen".
//! It reads Windows' own event logs (Application and System), the same records the Reliability Monitor is built from: app
//! crashes and hangs, blue screens, unexpected shutdowns, planned restarts, and disk and hardware errors. Read only, and it
//! needs no administrator rights. Only names, codes and times leave the logs: no file paths, no user names.
use crate::text;
use chrono::{DateTime, Local};
use serde_json::{Value, json};
use std::collections::HashMap;

/// How far back it looks.
const DAYS: i64 = 30;
/// The most events it reads from one log.
const MAX: usize = 400;

/// One event: when, its number, who wrote it, and its data fields (name if it has one, value).
struct Ev {
    when: DateTime<Local>,
    id: u32,
    data: Vec<(String, String)>,
}

impl Ev {
    fn d(&self, i: usize) -> &str {
        self.data.get(i).map_or("", |(_, v)| v.as_str())
    }
    fn named(&self, n: &str) -> Option<&str> {
        self.data.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str())
    }
}

// ---- reading the logs ----

/// The text between `<tag ...>` and `</tag>`, first occurrence.
fn inner<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let start = xml.find(&format!("<{tag}"))?;
    let open_end = xml[start..].find('>')? + start;
    if xml[..open_end].ends_with('/') {
        return Some("");
    }
    let end = xml[open_end..].find(&format!("</{tag}>"))? + open_end;
    Some(&xml[open_end + 1..end])
}

/// The value of attribute `name` in the first `<tag ...>`.
fn attr<'a>(xml: &'a str, tag: &str, name: &str) -> Option<&'a str> {
    let start = xml.find(&format!("<{tag}"))?;
    let head = &xml[start..xml[start..].find('>')? + start];
    let at = head.find(&format!("{name}="))? + name.len() + 1;
    let q = head[at..].chars().next()?;
    let rest = &head[at + 1..];
    Some(&rest[..rest.find(q)?])
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn parse(xml: &str) -> Option<Ev> {
    let when = DateTime::parse_from_rfc3339(attr(xml, "TimeCreated", "SystemTime")?).ok()?.with_timezone(&Local);
    let id = inner(xml, "EventID")?.trim().parse().ok()?;
    let mut data = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find("<Data") {
        let after = &rest[at + 5..];
        if !after.starts_with([' ', '>', '/']) {
            rest = after;
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        let head = &after[..gt];
        let name = head.find("Name=").and_then(|i| {
            let q = head[i + 5..].chars().next()?;
            let r = &head[i + 6..];
            Some(r[..r.find(q)?].to_string())
        });
        if head.ends_with('/') {
            data.push((name.unwrap_or_default(), String::new()));
            rest = &after[gt..];
        } else {
            let end = after[gt..].find("</Data>").map_or(after.len(), |e| e + gt);
            data.push((name.unwrap_or_default(), unescape(&after[gt + 1..end])));
            rest = &after[end.min(after.len())..];
        }
    }
    Some(Ev { when, id, data })
}

/// Events of `channel` from the last `DAYS` days that match `filter` (an XPath test on `System`), newest first.
fn query(channel: &str, filter: &str) -> Vec<Ev> {
    use windows::Win32::System::EventLog::{EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender, EvtRenderEventXml};
    use windows::core::HSTRING;
    let ms = DAYS * 86_400_000;
    let xpath = format!("*[System[({filter}) and TimeCreated[timediff(@SystemTime) <= {ms}]]]");
    let mut out = Vec::new();
    unsafe {
        let Ok(q) = EvtQuery(None, &HSTRING::from(channel), &HSTRING::from(xpath), EvtQueryChannelPath.0 | EvtQueryReverseDirection.0) else { return out };
        let mut handles = [0isize; 32];
        while out.len() < MAX {
            let mut got = 0u32;
            if EvtNext(q, &mut handles, 2000, 0, &mut got).is_err() || got == 0 {
                break;
            }
            for &raw in &handles[..got as usize] {
                let ev = EVT_HANDLE(raw);
                let (mut used, mut props) = (0u32, 0u32);
                let _ = EvtRender(None, ev, EvtRenderEventXml.0, 0, None, &mut used, &mut props); // asks how big the text is
                if used > 0 {
                    let mut buf = vec![0u16; used as usize / 2 + 1];
                    if EvtRender(None, ev, EvtRenderEventXml.0, (buf.len() * 2) as u32, Some(buf.as_mut_ptr() as *mut _), &mut used, &mut props).is_ok() {
                        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                        if let Some(e) = parse(&String::from_utf16_lossy(&buf[..n])) {
                            out.push(e);
                        }
                    }
                }
                let _ = EvtClose(ev);
            }
        }
        let _ = EvtClose(q);
    }
    out
}

// ---- what the codes mean ----

/// A crash code, in words a person can use.
fn exception_words(code: &str) -> Option<&'static str> {
    Some(match code.to_lowercase().as_str() {
        "0xc0000005" => "a memory access violation (the app touched memory it should not)",
        "0xc0000409" => "a stack buffer overrun (Windows stopped the app on purpose, often because of a bug or a damaged install)",
        "0xc00000fd" => "a stack overflow",
        "0xc0000374" => "heap corruption (the app damaged its own memory)",
        "0xc0000135" => "a missing DLL (a file the app needs was not found)",
        "0xc000007b" => "a 32-bit and 64-bit mix-up between the app and one of its libraries",
        "0xc0000142" => "a library that would not start",
        "0xc000001d" => "an illegal instruction (often a bad build or a CPU that is too old for the app)",
        "0xc0000094" => "a division by zero",
        "0xc0000017" | "0xc00000f2" => "running out of memory",
        "0xc0000006" => "a disk read error while the app was running",
        "0xe0434352" => ".NET code that threw an error the app did not handle",
        "0xe06d7363" => "C++ code that threw an error the app did not handle",
        "0x80000003" => "a deliberate stop (a breakpoint)",
        _ => return None,
    })
}

/// A blue screen code: its name and what it usually means.
fn bugcheck_words(code: u32) -> (&'static str, &'static str) {
    match code {
        0x0A => ("IRQL_NOT_LESS_OR_EQUAL", "a driver touched memory it should not have, often a faulty driver or faulty memory"),
        0x1A => ("MEMORY_MANAGEMENT", "a memory problem, often faulty RAM or a driver"),
        0x1E => ("KMODE_EXCEPTION_NOT_HANDLED", "a driver or Windows component failed, often a faulty driver"),
        0x24 => ("NTFS_FILE_SYSTEM", "a problem with the file system, often a failing drive"),
        0x3B => ("SYSTEM_SERVICE_EXCEPTION", "a driver failed while Windows was running its code, often a graphics or antivirus driver"),
        0x50 => ("PAGE_FAULT_IN_NONPAGED_AREA", "Windows read memory that did not exist, often faulty RAM or a driver"),
        0x7A => ("KERNEL_DATA_INPAGE_ERROR", "Windows could not read data from the drive, often a failing drive or a loose cable"),
        0x7B => ("INACCESSIBLE_BOOT_DEVICE", "Windows could not reach the drive it starts from"),
        0x7E => ("SYSTEM_THREAD_EXCEPTION_NOT_HANDLED", "a driver failed, often a graphics or network driver"),
        0x7F => ("UNEXPECTED_KERNEL_MODE_TRAP", "the processor raised an error Windows could not handle, often hardware, faulty RAM or overheating"),
        0x9F => ("DRIVER_POWER_STATE_FAILURE", "a driver did not handle sleep or a power change"),
        0xA0 => ("INTERNAL_POWER_ERROR", "a power management failure"),
        0xC2 => ("BAD_POOL_CALLER", "a driver misused memory"),
        0xC4 => ("DRIVER_VERIFIER_DETECTED_VIOLATION", "a driver broke a rule while being checked"),
        0xD1 => ("DRIVER_IRQL_NOT_LESS_OR_EQUAL", "a driver touched memory it should not have, often a network or graphics driver"),
        0xEA => ("THREAD_STUCK_IN_DEVICE_DRIVER", "the graphics driver got stuck"),
        0xEF => ("CRITICAL_PROCESS_DIED", "a core Windows process stopped, from damaged system files or a bad driver or update"),
        0xF4 => ("CRITICAL_OBJECT_TERMINATION", "a core Windows process or the drive it lives on stopped, often a failing drive"),
        0x101 => ("CLOCK_WATCHDOG_TIMEOUT", "a processor core stopped responding, often hardware, overclocking or a BIOS issue"),
        0x116 => ("VIDEO_TDR_FAILURE", "the graphics driver stopped responding and could not recover"),
        0x117 => ("VIDEO_TDR_TIMEOUT_DETECTED", "the graphics driver stopped responding"),
        0x119 => ("VIDEO_SCHEDULER_INTERNAL_ERROR", "the graphics driver or card failed"),
        0x124 => ("WHEA_UNCORRECTABLE_ERROR", "a hardware error reported by the processor or memory, often overheating, overclocking or failing hardware"),
        0x133 => ("DPC_WATCHDOG_VIOLATION", "a driver took too long to respond, often a storage or network driver or SSD firmware"),
        0x139 => ("KERNEL_SECURITY_CHECK_FAILURE", "a driver or Windows component corrupted memory"),
        0x13A => ("KERNEL_MODE_HEAP_CORRUPTION", "a driver corrupted memory"),
        0x154 => ("UNEXPECTED_STORE_EXCEPTION", "the drive stopped responding, often an SSD or its cable"),
        _ => ("", "a Windows stop error"),
    }
}

/// "0x00000133 (0x0000000000000001, ...)" or "307": the stop code in it.
fn bugcheck_code(s: &str) -> Option<u32> {
    let s = s.trim();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h.split(|c: char| !c.is_ascii_hexdigit()).next()?, 16).ok(),
        None => s.split_whitespace().next()?.parse().ok(),
    }
}

/// A graphics driver file: its crashes are a driver question.
fn is_graphics_driver(module: &str) -> bool {
    let m = module.to_lowercase();
    ["nvwgf", "nvd3d", "nvlddm", "nvoglv", "atidxx", "atiumd", "amdxx", "amdvlk", "aticfx", "igd", "ig9icd", "ig75icd", "igc", "d3d", "dxgi", "opengl32", "vulkan"].iter().any(|p| m.starts_with(p))
}

// ---- saying when ----

fn when_words(t: DateTime<Local>) -> String {
    let (now, at) = (Local::now().naive_local(), t.naive_local());
    let clock = text::fmt_time(at.time());
    match (now.date() - at.date()).num_days() {
        0 => format!("today at {clock}"),
        1 => format!("yesterday at {clock}"),
        _ => format!("on {} at {clock}", at.format("%A %-d %b")),
    }
}

fn times(n: usize) -> String {
    match n {
        1 => "once".into(),
        2 => "twice".into(),
        n => format!("{n} times"),
    }
}

fn list_words(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        k => format!("{} and {}", items[..k - 1].join(", "), items[k - 1]),
    }
}

/// "chrome.exe" -> "chrome": the name the person knows it by.
fn app_name(exe: &str) -> String {
    let n = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    n.strip_suffix(".exe").or_else(|| n.strip_suffix(".EXE")).unwrap_or(n).to_string()
}

// ---- apps ----

#[derive(Default)]
struct AppRow {
    name: String,
    crashes: usize,
    hangs: usize,
    last: Option<DateTime<Local>>,
    module: String,
    code: String,
    version: String,
}

/// Application Error (1000) and Application Hang (1002) events, grouped by app, most recently troubled first.
fn app_rows(events: &[Ev]) -> Vec<AppRow> {
    let mut by: HashMap<String, AppRow> = HashMap::new();
    for e in events {
        let name = app_name(e.d(0));
        if name.is_empty() {
            continue;
        }
        let row = by.entry(name.to_lowercase()).or_insert_with(|| AppRow { name: name.clone(), ..Default::default() });
        let newest = row.last.is_none_or(|l| e.when > l);
        if e.id == 1000 {
            row.crashes += 1;
            if newest {
                (row.module, row.code) = (e.d(3).to_string(), format!("0x{}", e.d(6).trim().trim_start_matches("0x").trim_start_matches("0X").to_lowercase()));
            }
        } else {
            row.hangs += 1;
        }
        if newest {
            row.last = Some(e.when);
            row.version = e.d(1).to_string();
        }
    }
    let mut rows: Vec<AppRow> = by.into_values().collect();
    rows.sort_by(|a, b| b.last.cmp(&a.last));
    rows
}

fn app_sentence(r: &AppRow) -> String {
    let mut s = String::new();
    let (c, h) = (r.crashes, r.hangs);
    let what = match (c, h) {
        (0, h) => format!("stopped responding {}", times(h)),
        (c, 0) => format!("crashed {}", times(c)),
        (c, h) => format!("crashed {} and stopped responding {}", times(c), times(h)),
    };
    s += &format!("{} {what} in the last {DAYS} days, most recently {}.", r.name, when_words(r.last.unwrap_or_else(Local::now)));
    if r.crashes > 0 {
        let why = exception_words(&r.code);
        let place = if r.module.is_empty() || r.module.eq_ignore_ascii_case("unknown") {
            String::new()
        } else if r.module.rsplit_once('.').map_or(r.module.as_str(), |(stem, _)| stem).eq_ignore_ascii_case(&r.name) {
            "inside the app itself".to_string()
        } else if is_graphics_driver(&r.module) {
            format!("in {}, a graphics driver file", r.module)
        } else {
            format!("in {}", r.module)
        };
        match (why, place.is_empty()) {
            (Some(w), false) => s += &format!(" The last crash was {w}, {}.", place.trim_start()),
            (Some(w), true) => s += &format!(" The last crash was {w}."),
            (None, false) => s += &format!(" The last crash was a fault {}.", place.trim_start()),
            (None, true) => {}
        }
        let code = r.code.to_lowercase();
        s += if is_graphics_driver(&r.module) {
            " Updating or reinstalling the graphics driver is the first thing to try."
        } else if code == "0xc0000135" || code == "0xc000007b" || code == "0xc0000142" {
            " Reinstalling the app (and the Microsoft Visual C++ runtime it uses) usually fixes this."
        } else if code == "0xc0000017" || code == "0xc00000f2" {
            " Close other programs, or add memory: this PC ran out."
        } else {
            " Updating or reinstalling the app is the first thing to try. If it keeps happening after that, the crash report in Reliability Monitor has more detail."
        };
    } else {
        s += " A program that stops responding is usually busy or waiting on something slow, such as a network drive or a damaged file.";
    }
    s
}

// ---- the PC ----

struct Down {
    when: DateTime<Local>,
    /// the stop code, when it was a blue screen
    stop: Option<u32>,
    /// it went down while going to sleep or waking up
    sleeping: bool,
    /// the power button was held down
    held: bool,
}

/// Unexpected shutdowns (power events 41 and 6008) paired with the blue screen record (1001) that goes with them.
fn unexpected_shutdowns(power: &[Ev], bugchecks: &[Ev]) -> Vec<Down> {
    let mut out: Vec<Down> = Vec::new();
    for e in power.iter().filter(|e| e.id == 41) {
        let mut stop = e.named("BugcheckCode").and_then(bugcheck_code).filter(|c| *c != 0);
        if stop.is_none() {
            stop = bugchecks.iter().find(|b| (b.when - e.when).num_seconds().abs() < 600).and_then(|b| bugcheck_code(b.d(0)));
        }
        let sleeping = e.named("SleepInProgress").is_some_and(|s| s != "0" && !s.is_empty());
        let held = e.named("LongPowerButtonPressDetected") == Some("true");
        out.push(Down { when: e.when, stop, sleeping, held });
    }
    // a 6008 with no 41 near it (the power event is not always written)
    for e in power.iter().filter(|e| e.id == 6008) {
        if !out.iter().any(|d| (d.when - e.when).num_seconds().abs() < 600) {
            let stop = bugchecks.iter().find(|b| (b.when - e.when).num_seconds().abs() < 600).and_then(|b| bugcheck_code(b.d(0)));
            out.push(Down { when: e.when, stop, sleeping: false, held: false });
        }
    }
    out.sort_by(|a, b| b.when.cmp(&a.when));
    out
}

fn down_sentence(d: &Down) -> String {
    match d.stop {
        Some(code) => {
            let (name, why) = bugcheck_words(code);
            let name = if name.is_empty() { format!("stop code 0x{code:X}") } else { name.to_string() };
            format!("{}: it restarted after a blue screen ({name}), meaning {why}", when_words(d.when))
        }
        None if d.held => format!("{}: it was shut off by holding the power button down, probably because it had stopped responding", when_words(d.when)),
        None if d.sleeping => format!("{}: it lost power or crashed while going to sleep or waking up, which points at a driver or the power settings", when_words(d.when)),
        None => format!("{}: it lost power or was forced off, with no blue screen recorded (a power cut, a reset, or overheating)", when_words(d.when)),
    }
}

/// The last planned restart or shutdown (event 1074): who asked for it and why.
fn planned_sentence(e: &Ev) -> String {
    let who = app_name(e.d(0).split(" (").next().unwrap_or(""));
    let by = match who.to_lowercase().as_str() {
        "trustedinstaller" | "tiworker" | "musnotification" | "musnotificationux" | "wuauclt" | "usoclient" | "svchost" | "windowsupdateagent" => "Windows (an update)".to_string(),
        "shutdown" => "the shutdown command (a scheduled or typed shutdown)".to_string(),
        "winlogon" | "explorer" | "runtimebroker" | "logonui" => "you, from the Start menu or the power button".to_string(),
        "" => "a program".to_string(),
        other => other.to_string(),
    };
    let kind = match e.d(4).to_lowercase().as_str() {
        "restart" => "restart",
        "power off" | "shutdown" => "shutdown",
        _ => "restart or shutdown",
    };
    let reason = e.d(2).trim();
    if reason.is_empty() || reason.starts_with("No title") {
        format!("The last planned {kind} was {}, asked for by {by}.", when_words(e.when))
    } else {
        format!("The last planned {kind} was {}, asked for by {by} (reason: {}).", when_words(e.when), reason.trim_end_matches('.'))
    }
}

// ---- the questions ----

/// What the person asked about.
#[derive(Clone, Copy, PartialEq)]
pub enum Scope {
    Apps,
    Pc,
}

/// The answer and its data. `app` narrows an app question to one program ("why did chrome crash").
pub fn report(scope: Scope, app: Option<&str>) -> (String, Value) {
    // the two logs are read side by side
    let apps_log = std::thread::spawn(|| query("Application", "(Provider[@Name='Application Error'] and EventID=1000) or (Provider[@Name='Application Hang'] and EventID=1002)"));
    let power = query("System", "(Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41) or (Provider[@Name='EventLog'] and EventID=6008)");
    let bugchecks = query("System", "Provider[@Name='Microsoft-Windows-WER-SystemErrorReporting'] and EventID=1001");
    let planned = query("System", "Provider[@Name='User32'] and EventID=1074");
    let disk = query("System", "(Provider[@Name='disk'] and (EventID=7 or EventID=11 or EventID=51)) or Provider[@Name='Ntfs'] and EventID=55");
    let whea = query("System", "Provider[@Name='Microsoft-Windows-WHEA-Logger']");
    let events = apps_log.join().unwrap_or_default();

    let mut rows = app_rows(&events);
    let downs = unexpected_shutdowns(&power, &bugchecks);
    let blue = downs.iter().filter(|d| d.stop.is_some()).count();
    let week = chrono::Duration::days(7);
    let recent_down = downs.iter().filter(|d| Local::now() - d.when < week).count();
    let recent_apps: usize = rows.iter().filter(|r| r.last.is_some_and(|l| Local::now() - l < week)).count();
    let hardware = disk.len() + whea.len();

    let data = json!({
        "window_days": DAYS,
        "app_crash_events": events.iter().filter(|e| e.id == 1000).count(),
        "app_hang_events": events.iter().filter(|e| e.id == 1002).count(),
        "apps": rows.iter().take(10).map(|r| json!({"name": r.name, "crashes": r.crashes, "hangs": r.hangs, "last": r.last.map(|t| t.to_rfc3339()), "module": r.module, "exception": r.code})).collect::<Vec<_>>(),
        "unexpected_shutdowns": downs.len(),
        "blue_screens": blue,
        "planned_restarts": planned.len(),
        "disk_errors": disk.len(),
        "hardware_errors": whea.len(),
        "scope": if scope == Scope::Apps { "apps" } else { "pc" },
    });

    let text = match scope {
        Scope::Apps => {
            let filter = app.map(|a| a.trim().trim_end_matches(".exe").to_lowercase()).filter(|a| !a.is_empty());
            if let Some(f) = &filter {
                rows.retain(|r| r.name.to_lowercase().contains(f.as_str()) || f.contains(&r.name.to_lowercase()));
            }
            let mut s = match (rows.len(), &filter) {
                (0, Some(f)) => format!("Windows has no record of {f} crashing or freezing in the last {DAYS} days."),
                (0, None) => format!("Windows has no record of any app crashing or freezing in the last {DAYS} days."),
                (1, _) => app_sentence(&rows[0]),
                _ => {
                    let items: Vec<String> = rows.iter().take(5).map(|r| format!("{} ({}, last {})", r.name, times(r.crashes + r.hangs), when_words(r.last.unwrap_or_else(Local::now)))).collect();
                    format!("{} apps crashed or stopped responding in the last {DAYS} days: {}.\nThe most recent: {}", rows.len(), list_words(&items), app_sentence(&rows[0]))
                }
            };
            if recent_down > 0 && filter.is_none() {
                s += &format!("\nThe PC itself also shut down unexpectedly {} in the last 7 days. Ask \"why did my PC crash\" for that.", times(recent_down));
            }
            if rows.is_empty() && filter.is_some() && recent_apps > 0 {
                s += " Other apps did have problems; ask \"what crashed\" to see them.";
            }
            s
        }
        Scope::Pc => {
            let mut s = if downs.is_empty() {
                format!("Windows has no record of a blue screen or an unexpected shutdown in the last {DAYS} days.")
            } else {
                let lines: Vec<String> = downs.iter().take(4).map(|d| format!("- {}", down_sentence(d))).collect();
                let head = format!("This PC shut down unexpectedly {} in the last {DAYS} days{}.", times(downs.len()), if blue > 0 { format!(", {} of them with a blue screen", times(blue)) } else { String::new() });
                format!("{head}\n{}", lines.join("\n"))
            };
            if hardware > 0 {
                s += &format!("\nWindows also logged {} disk or hardware error{} in that time{}.", hardware, if hardware == 1 { "" } else { "s" }, if !disk.is_empty() { ", which can cause crashes: back up your files and check the drive" } else { "" });
            }
            if let Some(p) = planned.first() {
                s += &format!("\n{}", planned_sentence(p));
            }
            if recent_apps > 0 {
                s += &format!("\n{} app{} also crashed or froze in the last 7 days. Ask \"what crashed\" to see them.", recent_apps, if recent_apps == 1 { "" } else { "s" });
            }
            s
        }
    };
    (text, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "<Event xmlns='x'><System><Provider Name='Application Error'/><EventID Qualifiers='0'>1000</EventID><TimeCreated SystemTime='2026-12-10T09:30:00.1234567Z'/></System><EventData><Data>chrome.exe</Data><Data>131.0.1</Data><Data>5f3a</Data><Data>chrome.dll</Data><Data>131.0.1</Data><Data>5f3b</Data><Data>c0000005</Data><Data>0x0000000000a1b2</Data></EventData></Event>";

    #[test]
    fn reads_an_application_error() {
        let e = parse(APP).unwrap();
        assert_eq!((e.id, e.d(0), e.d(3), e.d(6)), (1000, "chrome.exe", "chrome.dll", "c0000005"));
    }

    #[test]
    fn reads_named_data_and_escapes() {
        let x = "<Event><System><EventID>41</EventID><TimeCreated SystemTime=\"2026-12-10T09:30:00Z\"/></System><EventData><Data Name='BugcheckCode'>307</Data><Data Name='Note'>a &amp; b</Data><Data Name='Empty'/></EventData></Event>";
        let e = parse(x).unwrap();
        assert_eq!((e.named("BugcheckCode"), e.named("Note"), e.named("Empty")), (Some("307"), Some("a & b"), Some("")));
    }

    #[test]
    fn stop_codes_in_both_forms() {
        assert_eq!(bugcheck_code("0x00000133 (0x0000000000000001, 0x2)"), Some(0x133));
        assert_eq!(bugcheck_code("307"), Some(0x133));
        assert_eq!(bugcheck_words(0x133).0, "DPC_WATCHDOG_VIOLATION");
        assert_eq!(bugcheck_code("0"), Some(0));
    }

    #[test]
    fn groups_crashes_by_app_and_says_why() {
        let mk = |id: u32, day: u32, app: &str, module: &str| {
            let xml = format!("<Event><System><EventID>{id}</EventID><TimeCreated SystemTime='2026-12-{day:02}T09:00:00Z'/></System><EventData><Data>{app}</Data><Data>1.0</Data><Data>x</Data><Data>{module}</Data><Data>1</Data><Data>x</Data><Data>c0000005</Data></EventData></Event>");
            parse(&xml).unwrap()
        };
        let rows = app_rows(&[mk(1000, 12, "C:\\Apps\\Chrome.exe", "chrome.dll"), mk(1000, 10, "chrome.exe", "chrome.dll"), mk(1002, 11, "notepad.exe", "")]);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].name.as_str(), rows[0].crashes), ("Chrome", 2));
        let s = app_sentence(&rows[0]);
        assert!(s.contains("crashed twice") && s.contains("memory access violation") && s.contains("inside the app itself"));
        assert!(app_sentence(&rows[1]).contains("stopped responding once"));
    }

    #[test]
    fn a_graphics_driver_crash_points_at_the_driver() {
        assert!(is_graphics_driver("nvwgf2umx.dll") && !is_graphics_driver("chrome.dll"));
    }

    #[test]
    fn the_real_logs_can_be_read() {
        // whatever this PC has: it must come back with text, never panic
        let (t, d) = report(Scope::Pc, None);
        assert!(!t.is_empty() && d["window_days"] == 30);
        let (t, _) = report(Scope::Apps, Some("no-such-app-xyz"));
        assert!(t.contains("no record"));
    }
}
