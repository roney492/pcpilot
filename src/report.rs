//! The coloured answer card for troubleshooting questions: "why is my PC slow", "why is my internet slow", "what crashed".
//! `build` turns the JSON a check already produced into a verdict, a few measured facts that each carry a status colour,
//! and what to try. It reads numbers and nothing else; no function here touches the PC.
use crate::actions::What;
use crate::text::{fmt_gb, list_words, when_words};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How a measured fact reads. Declared best to worst, so `max` finds the worst.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Good,
    Watch,
    Bad,
}

impl Level {
    /// Words for the card header and for screen readers, so the colour is never the only signal.
    pub fn word(self) -> &'static str {
        match self {
            Level::Good => "All good",
            Level::Watch => "Worth a look",
            Level::Bad => "Needs attention",
        }
    }
}

impl Level {
    /// How a single row reads to a screen reader.
    pub fn word_for_row(self) -> &'static str {
        match self {
            Level::Good => "Fine",
            Level::Watch => "Worth a look",
            Level::Bad => "Needs attention",
        }
    }
}

/// One measured fact: "CPU", "12% busy", how it reads, how full a bar should be (0 to 1), and a plain-words note.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Finding {
    pub label: String,
    pub value: String,
    pub level: Level,
    pub fraction: Option<f32>,
    pub note: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Report {
    pub title: String,
    /// The sentence shown above the card. None keeps the check's own text (the crash answers, whose details matter).
    pub headline: Option<String>,
    pub level: Level,
    pub findings: Vec<Finding>,
    pub tips: Vec<String>,
}

fn finding(label: &str, value: impl Into<String>, level: Level, fraction: Option<f64>, note: impl Into<String>) -> Finding {
    Finding { label: label.into(), value: value.into(), level, fraction: fraction.map(|f| f.clamp(0.0, 1.0) as f32), note: note.into() }
}

/// Higher is worse (CPU load, latency, days since a restart).
fn high(x: f64, watch: f64, bad: f64) -> Level {
    if x >= bad { Level::Bad } else if x >= watch { Level::Watch } else { Level::Good }
}

/// Lower is worse (Wi-Fi signal, free disk space).
fn low(x: f64, watch: f64, bad: f64) -> Level {
    if x <= bad { Level::Bad } else if x <= watch { Level::Watch } else { Level::Good }
}

fn num(d: &Value, k: &str) -> Option<f64> {
    d.get(k)?.as_f64()
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The report for a check's data, or None for a question that has no card (disk, battery, a plain list).
pub fn build(what: What, d: &Value) -> Option<Report> {
    match what {
        What::Slow => Some(slow(d)),
        What::Network => network(d),
        What::AppCrashes | What::SystemCrashes => crashes(d),
        _ => None,
    }
}

/// The card as plain text, for `--run` and the JSON output.
pub fn plain(r: &Report) -> String {
    let mut s = r.headline.clone().unwrap_or_default();
    for f in &r.findings {
        s += &format!("\n- {}: {}{}", f.label, f.value, if f.note.is_empty() { String::new() } else { format!(" ({})", f.note) });
    }
    if !r.tips.is_empty() {
        s += &format!("\nWhat to try: {}", r.tips.join(" "));
    }
    s.trim().to_string()
}

// ---------- why is my PC slow ----------

/// What Windows and sync programs do in the background, by program file name (lower case, no .exe). Said instead of "close it":
/// it is routine, it passes, and closing it is not the fix.
fn background_work(process: &str) -> Option<&'static str> {
    Some(match process {
        "msmpeng" | "mpcmdrun" => "Microsoft Defender is scanning files",
        "tiworker" | "trustedinstaller" => "Windows is installing updates",
        "musnotification" | "mousocoreworker" | "usoclient" | "wuauclt" => "Windows is checking for updates",
        "searchindexer" | "searchprotocolhost" | "searchfilterhost" => "Windows Search is indexing files",
        "compattelrunner" | "devicecensus" => "Windows is gathering usage data",
        "onedrive" => "OneDrive is syncing files",
        "dropbox" | "googledrivefs" => "files are syncing",
        "mscorsvw" | "ngen" => ".NET is optimizing programs",
        _ => return None,
    })
}

/// The power plan GUID Windows calls "Power saver", which holds the CPU back to save battery.
const POWER_SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
const MB: f64 = 1_048_576.0;

/// `d` is what `system_info(What::Slow)` measured: cpu_percent, top_cpu, memory_percent, top, disk_*, uptime_days, fast_startup,
/// and what Autoruns and Process Explorer would show: top_io, disk_busy_percent, startup, power_plan, cpu_limit_percent.
fn slow(d: &Value) -> Report {
    let mut f = Vec::new();
    let mut tips: Vec<String> = Vec::new();
    let named = |key: &str, field: &str| -> Vec<(String, f64)> {
        d[key].as_array().map(|a| a.iter().filter_map(|x| Some((x["name"].as_str()?.to_string(), x[field].as_f64()?))).collect()).unwrap_or_default()
    };
    // (name, program file name, number)
    let programs = |key: &str, field: &str| -> Vec<(String, String, f64)> {
        d[key].as_array().map(|a| a.iter().filter_map(|x| Some((x["name"].as_str()?.to_string(), x["process"].as_str().unwrap_or("").to_string(), x[field].as_f64()?))).collect()).unwrap_or_default()
    };

    if let Some(cpu) = num(d, "cpu_percent") {
        let busy: Vec<(String, String, f64)> = programs("top_cpu", "percent").into_iter().filter(|x| x.2 >= 5.0).take(3).collect();
        let level = high(cpu, 60.0, 85.0);
        let routine = busy.first().and_then(|b| background_work(&b.1));
        let mut note = if busy.is_empty() { String::new() } else { format!("Mostly {}", list_words(&busy.iter().map(|(n, _, p)| format!("{n} {p:.0}%")).collect::<Vec<_>>())) };
        if let Some(why) = routine {
            note += &format!(". {why}, which is routine");
        }
        if level != Level::Good {
            tips.push(match (busy.first(), routine) {
                (Some((n, ..)), Some(why)) => format!("{n} is Windows' own routine work ({why}). Leave the PC on and plugged in and it settles down once it finishes."),
                (Some((n, ..)), None) => format!("Close or restart {n}: it is the busiest program right now."),
                _ => "Open Task Manager (Ctrl+Shift+Esc) and sort by CPU to see what is busy.".into(),
            });
        }
        f.push(finding("CPU", format!("{cpu:.0}% busy"), level, Some(cpu / 100.0), note));
    }

    if let Some(pct) = num(d, "memory_percent") {
        let top = named("top", "bytes");
        let note = top.first().map_or(String::new(), |(n, b)| format!("{n} is using {}", fmt_gb(*b as u64, true)));
        let level = high(pct, 75.0, 90.0);
        if level != Level::Good {
            tips.push(match top.first() {
                Some((n, _)) => format!("Close tabs and programs you are not using; {n} is the biggest. Restarting it gives back memory it has built up."),
                None => "Close programs you are not using.".into(),
            });
        }
        f.push(finding("Memory", format!("{pct:.0}% used"), level, Some(pct / 100.0), note));
    }

    // how hard the drive is working, and who is working it (Process Explorer's I/O columns)
    let io = programs("top_io", "bytes_per_second");
    let busy = num(d, "disk_busy_percent");
    if busy.is_some() || io.first().is_some_and(|t| t.2 >= 50.0 * MB) {
        let (value, level, fraction) = match (busy, io.first()) {
            (Some(b), _) => (format!("{b:.0}% busy"), high(b, 70.0, 90.0), b / 100.0),
            (None, top) => {
                let mb = top.map_or(0.0, |t| t.2) / MB;
                (format!("{mb:.0} MB/s"), high(mb, 50.0, 150.0), mb / 200.0)
            }
        };
        // a program is named only when the drive is really working hard, and only when it moves enough to matter
        let blame = io.first().filter(|t| level != Level::Good && t.2 >= 5.0 * MB);
        let note = blame.map_or(String::new(), |(n, p, b)| match background_work(p) {
            Some(why) => format!("Mostly {n} ({:.0} MB/s): {why}", b / MB),
            None => format!("Mostly {n}, reading and writing {:.0} MB/s", b / MB),
        });
        if level != Level::Good {
            tips.push(match blame {
                Some((n, p, _)) if background_work(p).is_some() => format!("{n} is Windows' own routine work. Leave the PC on and it speeds up once it finishes."),
                Some((n, ..)) => format!("{n} is working the drive hardest: let it finish, or close it."),
                None => "Close programs that are copying, downloading or scanning files, and let them finish.".into(),
            });
        }
        f.push(finding("Disk activity", value, level, Some(fraction), note));
    }

    if let (Some(free), Some(total)) = (num(d, "disk_free_bytes"), num(d, "disk_total_bytes"))
        && total > 0.0
    {
        let drive = d["disk_drive"].as_str().unwrap_or("C");
        let free_gb = free / (1u64 << 30) as f64;
        let mut level = low(free / total * 100.0, 15.0, 7.0);
        if free_gb < 3.0 {
            level = Level::Bad;
        } else if free_gb < 10.0 {
            level = level.max(Level::Watch);
        }
        if level != Level::Good {
            tips.push("Free up space: empty the Recycle Bin and run Storage Sense (Windows Settings, System, Storage). Windows slows down when its drive is nearly full.".into());
        }
        let used = 100.0 - free / total * 100.0;
        f.push(finding(&format!("Disk space ({drive}:)"), format!("{} free", fmt_gb(free as u64, false)), level, Some(used / 100.0), format!("{used:.0}% full")));
    }

    // what starts with Windows (Autoruns): many programs that are not Windows' own slow the start and keep using memory
    if let Some(items) = d["startup"].as_array() {
        let on: Vec<&Value> = items.iter().filter(|x| x["enabled"].as_bool() != Some(false)).collect();
        let others: Vec<&str> = on.iter().filter(|x| x["microsoft"].as_bool() != Some(true)).filter_map(|x| x["name"].as_str()).collect();
        let level = high(others.len() as f64, 10.0, 20.0);
        let note = match others.len() {
            0 if on.is_empty() => "Nothing starts with Windows".to_string(),
            0 => "Only Windows' own programs".to_string(),
            n if n <= 3 => format!("Not from Microsoft: {}", list_words(&others.iter().map(|s| s.to_string()).collect::<Vec<_>>())),
            n => format!("Not from Microsoft: {} and {} more", others[..3].join(", "), n - 3),
        };
        if level != Level::Good {
            tips.push("Turn off the startup programs you do not need: Windows Settings, Apps, Startup (or the Startup tab in Task Manager). Fewer of them means a quicker start and more free memory.".into());
        }
        f.push(finding("Starts with Windows", plural(on.len() as u64, "program", "programs"), level, Some(others.len() as f64 / 25.0), note));
    }

    // a power plan, or heat, that holds the CPU back makes everything slow however little is running
    if let Some(plan) = d["power_plan"].as_str() {
        let limit = num(d, "cpu_limit_percent").filter(|l| *l < 90.0);
        let saver = d["power_plan_guid"].as_str().is_some_and(|g| g.eq_ignore_ascii_case(POWER_SAVER));
        let level = match limit {
            Some(l) if l < 60.0 => Level::Bad,
            Some(_) => Level::Watch,
            None if saver => Level::Watch,
            None => Level::Good,
        };
        let note = match (limit, saver) {
            (Some(l), _) => format!("The CPU is held to {l:.0}% of its top speed"),
            (None, true) => "Power saver slows the CPU to save battery".to_string(),
            _ => String::new(),
        };
        if level != Level::Good {
            tips.push(if saver {
                "Switch the power plan to Balanced or High performance (Windows Settings, System, Power). Power saver slows the CPU on purpose.".into()
            } else {
                "The CPU is being held back. If it stays that way on Balanced or High performance, the PC may be too hot: clear dust from the vents and make sure it can breathe.".into()
            });
        }
        f.push(finding("Power plan", plan, level, None, note));
    }

    if let Some(days) = num(d, "uptime_days") {
        let level = high(days, 7.0, 21.0);
        let whole = days.floor() as u64;
        let value = if days < 1.0 { "Today".to_string() } else { format!("{} ago", plural(whole, "day", "days")) };
        let note = if level == Level::Good {
            String::new()
        } else if d["fast_startup"].as_bool() == Some(true) {
            "Fast Startup is on, so Shut down does not count: use Restart".into()
        } else {
            "A restart clears what builds up over days".into()
        };
        if level != Level::Good {
            tips.push("Restart this PC (choose Restart, not Shut down) to clear slowdowns that build up over days.".into());
        }
        f.push(finding("Last restart", value, level, Some(days / 30.0), note));
    }

    let level = f.iter().map(|x| x.level).max().unwrap_or(Level::Good);
    let headline = match f.iter().find(|x| x.level == level).filter(|_| level != Level::Good) {
        None => "Your PC looks healthy right now: everything I checked is in a good range.".to_string(),
        Some(w) => {
            let lead = if level == Level::Bad { "Your PC is under strain." } else { "Nothing is badly overloaded, but one thing stands out." };
            let others: Vec<String> = f.iter().filter(|x| x.level != Level::Good && x.label != w.label).map(|x| x.label.clone()).collect();
            let more = if others.is_empty() { String::new() } else { format!(" Also worth a look: {}.", list_words(&others)) };
            format!("{lead} {}: {}.{}{more}", w.label, w.value, if w.note.is_empty() { String::new() } else { format!(" {}.", w.note) })
        }
    };
    if tips.is_empty() {
        tips.push("If one program is slow, tell me which. If it is the internet, ask why your internet is slow.".into());
    }
    Report { title: "PC health check".into(), headline: Some(headline), level, findings: f, tips }
}

// ---------- why is my internet slow ----------

/// `d` is the JSON of `netdiag::diagnose`: `verdict`, `headline`, and the numbers it measured.
fn network(d: &Value) -> Option<Report> {
    let verdict = d["verdict"].as_str()?;
    let headline = d["headline"].as_str().map(String::from);
    let mut f = Vec::new();
    if d["connected"].as_bool() != Some(true) {
        let (state, level) = match verdict {
            "wifi_off" => ("Switched off", Level::Bad),
            "wifi_connecting" => ("Connecting", Level::Watch),
            "no_adapter" => ("No adapter found", Level::Bad),
            "no_address" => ("No address from the router", Level::Bad),
            _ => ("Not connected", Level::Bad),
        };
        f.push(finding("Connection", state, level, None, ""));
        if d["wifi_present"].as_bool() == Some(true) {
            let near = d["wifi_nearby"].as_u64().unwrap_or(0);
            f.push(finding("Networks nearby", near.to_string(), if near == 0 { Level::Watch } else { Level::Good }, None, if near == 0 { "The router may be off or out of range" } else { "" }));
            f.push(finding("Saved networks", d["wifi_saved"].as_u64().unwrap_or(0).to_string(), Level::Good, None, ""));
        }
        let level = f.iter().map(|x| x.level).max().unwrap_or(Level::Bad);
        return Some(Report { title: "Internet check".into(), headline, level, findings: f, tips: vec![] });
    }

    let wifi = d["type"].as_str() == Some("wifi");
    let link = num(d, "link_mbps").filter(|m| *m > 0.0).map(|m| if m >= 1000.0 { format!("{:.1} Gbps", m / 1000.0) } else { format!("{m:.0} Mbps") });
    let on = [d["ssid"].as_str().map(String::from), link].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    f.push(finding("Connection", if wifi { "Wi-Fi" } else { "Cable" }, Level::Good, None, on));
    if let Some(s) = num(d, "signal_percent") {
        f.push(finding("Wi-Fi signal", format!("{s:.0}%"), low(s, 59.0, 39.0), Some(s / 100.0), ""));
    }
    let lost = |k: &str| num(d, k).filter(|l| *l > 0.0).map(|l| format!("{l:.0}% of test packets lost"));
    if let Some(ms) = num(d, "router_ms") {
        f.push(finding("Router", format!("{ms:.0} ms"), high(ms, 20.0, 40.0), Some(ms / 100.0), lost("router_loss_percent").unwrap_or_default()));
    }
    match num(d, "internet_ms") {
        Some(ms) => f.push(finding("Internet", format!("{ms:.0} ms"), high(ms, 80.0, 150.0).max(high(num(d, "internet_loss_percent").unwrap_or(0.0), 2.0, 30.0)), Some(ms / 200.0), lost("internet_loss_percent").unwrap_or_default())),
        None => f.push(finding("Internet", "No answer", Level::Bad, Some(1.0), "")),
    }
    let dns = d["dns_ok"].as_bool().unwrap_or(false);
    f.push(finding("Web addresses", if dns { "Working" } else { "Not working" }, if dns { Level::Good } else { Level::Bad }, None, if dns { "" } else { "Sites will not open by name" }));
    let (down, up) = (num(d, "down_mbps").unwrap_or(0.0), num(d, "up_mbps").unwrap_or(0.0));
    f.push(finding("In use right now", format!("{down:.1} down · {up:.1} up"), if verdict == "busy" { Level::Watch } else { Level::Good }, None, "Mbps"));

    // the header follows the diagnosis, so it never disagrees with the sentence above it
    let level = match verdict {
        "ok" => Level::Good,
        "busy" | "no_ping" => Level::Watch,
        _ => Level::Bad,
    };
    Some(Report { title: "Internet check".into(), headline, level, findings: f, tips: vec![] })
}

// ---------- what crashed ----------

/// `d` is the JSON of `crashes::report`.
fn crashes(d: &Value) -> Option<Report> {
    let days = d["window_days"].as_u64().unwrap_or(30);
    let mut f = Vec::new();
    if d["scope"].as_str() == Some("apps") {
        let shown = d["shown"].as_array()?;
        let most = shown.iter().map(|a| a["crashes"].as_u64().unwrap_or(0) + a["hangs"].as_u64().unwrap_or(0)).max().unwrap_or(1).max(1);
        for a in shown.iter().take(5) {
            let (c, h) = (a["crashes"].as_u64().unwrap_or(0), a["hangs"].as_u64().unwrap_or(0));
            let what = match (c, h) {
                (c, 0) => plural(c, "crash", "crashes"),
                (0, h) => plural(h, "freeze", "freezes"),
                (c, h) => format!("{}, {}", plural(c, "crash", "crashes"), plural(h, "freeze", "freezes")),
            };
            let last = a["last"].as_str().and_then(|t| t.parse::<jiff::Timestamp>().ok());
            let recent = last.is_some_and(|t| jiff::Timestamp::now().duration_since(t) < jiff::SignedDuration::from_hours(7 * 24));
            let level = if recent && c + h >= 3 { Level::Bad } else if recent { Level::Watch } else { Level::Good };
            let mut note = last.map_or(String::new(), |t| format!("Last {}", when_words(t)));
            if let Some(m) = a["module"].as_str().filter(|m| !m.is_empty()) {
                note += &format!("{}Fault in {m}", if note.is_empty() { "" } else { " · " });
            }
            f.push(finding(a["name"].as_str().unwrap_or("An app"), what, level, Some((c + h) as f64 / most as f64), note));
        }
        if f.is_empty() {
            f.push(finding("App crashes and freezes", format!("None in {days} days"), Level::Good, None, ""));
        }
    } else {
        let n = |k: &str| d[k].as_u64().unwrap_or(0);
        let (down, blue, disk, hw) = (n("unexpected_shutdowns"), n("blue_screens"), n("disk_errors"), n("hardware_errors"));
        let recent = n("recent_unexpected_shutdowns");
        let when = if recent > 0 { format!("{recent} in the last 7 days") } else { String::new() };
        f.push(finding("Unexpected shutdowns", if down == 0 { format!("None in {days} days") } else { format!("{down} in {days} days") }, if recent > 0 { Level::Bad } else if down > 0 { Level::Watch } else { Level::Good }, Some(down as f64 / 5.0), when));
        f.push(finding("Blue screens", if blue == 0 { "None".to_string() } else { blue.to_string() }, if blue > 0 { Level::Bad } else { Level::Good }, Some(blue as f64 / 5.0), ""));
        f.push(finding("Disk and hardware errors", if disk + hw == 0 { "None".to_string() } else { (disk + hw).to_string() }, if disk > 0 { Level::Bad } else if hw > 0 { Level::Watch } else { Level::Good }, None, if disk > 0 { "Back up your files and check the drive" } else { "" }));
    }
    let level = f.iter().map(|x| x.level).max().unwrap_or(Level::Good);
    Some(Report { title: "Crash history".into(), headline: None, level, findings: f, tips: vec![] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn find<'a>(r: &'a Report, label: &str) -> &'a Finding {
        r.findings.iter().find(|f| f.label.starts_with(label)).unwrap_or_else(|| panic!("no {label}: {:?}", r.findings))
    }

    #[test]
    fn a_full_memory_is_the_headline_and_names_the_program() {
        let d = json!({"cpu_percent": 12.0, "top_cpu": [{"name": "Chrome", "percent": 4.0}], "memory_percent": 92.0, "top": [{"name": "Chrome", "bytes": 6_552_000_000u64, "processes": 64}],
            "disk_free_bytes": 200u64 << 30, "disk_total_bytes": 500u64 << 30, "disk_drive": "C", "uptime_days": 2.0, "fast_startup": false});
        let r = build(What::Slow, &d).unwrap();
        assert_eq!(r.level, Level::Bad);
        assert_eq!((find(&r, "CPU").level, find(&r, "Memory").level, find(&r, "Disk").level, find(&r, "Last").level), (Level::Good, Level::Bad, Level::Good, Level::Good));
        let head = r.headline.clone().unwrap();
        assert!(head.starts_with("Your PC is under strain. Memory: 92% used. Chrome is using 6.1 GB."), "{head}");
        assert!(r.tips[0].contains("Chrome"), "{:?}", r.tips);
        assert!(plain(&r).contains("- Disk space (C:): 200 GB free (60% full)"), "{}", plain(&r));
    }

    #[test]
    fn a_healthy_pc_is_said_to_be_healthy() {
        let d = json!({"cpu_percent": 9.0, "memory_percent": 40.0, "disk_free_bytes": 300u64 << 30, "disk_total_bytes": 500u64 << 30, "uptime_days": 0.4});
        let r = build(What::Slow, &d).unwrap();
        assert_eq!(r.level, Level::Good);
        assert!(r.headline.as_ref().unwrap().starts_with("Your PC looks healthy"));
        assert_eq!(find(&r, "Last restart").value, "Today");
        assert!(r.tips[0].contains("internet"), "a healthy PC points at the other likely cause");
    }

    #[test]
    fn long_uptime_and_a_nearly_full_drive_are_flagged_with_fast_startup_explained() {
        let d = json!({"cpu_percent": 70.0, "top_cpu": [{"name": "Chrome", "percent": 31.0}, {"name": "Teams", "percent": 12.0}, {"name": "Tiny", "percent": 1.0}], "memory_percent": 50.0,
            "disk_free_bytes": 2u64 << 30, "disk_total_bytes": 500u64 << 30, "disk_drive": "C", "uptime_days": 25.0, "fast_startup": true});
        let r = build(What::Slow, &d).unwrap();
        assert_eq!(find(&r, "CPU").level, Level::Watch);
        assert_eq!(find(&r, "CPU").note, "Mostly Chrome 31% and Teams 12%");
        assert_eq!(find(&r, "Disk").level, Level::Bad, "under 3 GB free is a problem whatever the percentage");
        assert_eq!(find(&r, "Last").value, "25 days ago");
        assert!(find(&r, "Last").note.contains("Fast Startup"));
        assert!(r.headline.unwrap().contains("Also worth a look: CPU and Last restart."));
    }

    /// A calm PC with the Autoruns and Process Explorer readings added.
    fn deep(extra: Value) -> Value {
        let mut d = json!({"cpu_percent": 9.0, "memory_percent": 40.0, "disk_free_bytes": 300u64 << 30, "disk_total_bytes": 500u64 << 30, "disk_drive": "C", "uptime_days": 0.4,
            "disk_busy_percent": 4.0, "top_io": [], "startup": [], "power_plan": "Balanced", "power_plan_guid": "381b4222-f694-41f0-9685-ff5bb260df2e", "cpu_limit_percent": 100.0});
        for (k, v) in extra.as_object().unwrap() {
            d[k] = v.clone();
        }
        d
    }

    #[test]
    fn a_busy_drive_names_who_is_working_it_and_calls_windows_routine_work_routine() {
        let calm = build(What::Slow, &deep(json!({}))).unwrap();
        assert_eq!(calm.level, Level::Good);
        assert_eq!(find(&calm, "Disk activity").value, "4% busy");
        assert!(find(&calm, "Disk activity").note.is_empty(), "no one is blamed for a quiet drive");

        let io = |name: &str, process: &str, mb: f64| json!({"name": name, "process": process, "bytes_per_second": mb * MB});
        let r = build(What::Slow, &deep(json!({"disk_busy_percent": 96.0, "top_io": [io("Chrome", "chrome", 40.0), io("Spotify", "spotify", 2.0)]}))).unwrap();
        let row = find(&r, "Disk activity");
        assert_eq!((row.level, row.value.as_str(), row.note.as_str()), (Level::Bad, "96% busy", "Mostly Chrome, reading and writing 40 MB/s"));
        assert!(r.tips.iter().any(|t| t.contains("Chrome is working the drive hardest")), "{:?}", r.tips);

        let scan = build(What::Slow, &deep(json!({"disk_busy_percent": 80.0, "top_io": [io("MsMpEng", "msmpeng", 90.0)]}))).unwrap();
        assert_eq!(find(&scan, "Disk activity").note, "Mostly MsMpEng (90 MB/s): Microsoft Defender is scanning files");
        assert!(scan.tips.iter().any(|t| t.contains("routine work") && !t.contains("close it")), "{:?}", scan.tips);

        // without the counter, a program moving a lot of data is still shown, one moving little is not
        let no_counter = |mb: f64| build(What::Slow, &deep(json!({"disk_busy_percent": null, "top_io": [io("Backup", "backup", mb)]}))).unwrap();
        assert_eq!(find(&no_counter(120.0), "Disk activity").level, Level::Watch);
        assert!(no_counter(8.0).findings.iter().all(|f| f.label != "Disk activity"));
    }

    #[test]
    fn a_busy_cpu_is_not_blamed_on_windows_routine_work() {
        let d = deep(json!({"cpu_percent": 90.0, "top_cpu": [{"name": "MsMpEng", "process": "msmpeng", "percent": 55.0}, {"name": "Chrome", "process": "chrome", "percent": 12.0}]}));
        let r = build(What::Slow, &d).unwrap();
        assert_eq!(find(&r, "CPU").note, "Mostly MsMpEng 55% and Chrome 12%. Microsoft Defender is scanning files, which is routine");
        assert!(r.tips[0].starts_with("MsMpEng is Windows' own routine work"), "{:?}", r.tips);
        assert!(!r.tips[0].contains("Close or restart"), "closing Defender is not the answer");
    }

    #[test]
    fn what_starts_with_windows_is_counted_and_named_without_blaming_microsoft() {
        let item = |name: &str, microsoft: bool, enabled: bool| json!({"name": name, "company": null, "microsoft": microsoft, "all_users": false, "enabled": enabled});
        let none = build(What::Slow, &deep(json!({"startup": []}))).unwrap();
        assert_eq!((find(&none, "Starts with").value.as_str(), find(&none, "Starts with").note.as_str()), ("0 programs", "Nothing starts with Windows"));

        let few = build(What::Slow, &deep(json!({"startup": [item("OneDrive", true, true), item("Spotify", false, true), item("Discord", false, true), item("Steam", false, false)]}))).unwrap();
        let row = find(&few, "Starts with");
        assert_eq!((row.value.as_str(), row.level, row.note.as_str()), ("3 programs", Level::Good, "Not from Microsoft: Spotify and Discord"), "a switched-off entry does not count");

        let names: Vec<Value> = (1..=12).map(|i| item(&format!("App{i}"), false, true)).collect();
        let many = build(What::Slow, &deep(json!({"startup": names}))).unwrap();
        let row = find(&many, "Starts with");
        assert_eq!((row.level, row.value.as_str(), row.note.as_str()), (Level::Watch, "12 programs", "Not from Microsoft: App1, App2, App3 and 9 more"));
        assert!(many.tips.iter().any(|t| t.contains("Startup")), "{:?}", many.tips);
        let heaps: Vec<Value> = (1..=22).map(|i| item(&format!("App{i}"), false, true)).collect();
        assert_eq!(find(&build(What::Slow, &deep(json!({"startup": heaps}))).unwrap(), "Starts with").level, Level::Bad);
    }

    #[test]
    fn a_power_plan_that_holds_the_cpu_back_is_flagged() {
        assert_eq!(find(&build(What::Slow, &deep(json!({}))).unwrap(), "Power plan").level, Level::Good);
        let saver = build(What::Slow, &deep(json!({"power_plan": "Power saver", "power_plan_guid": "A1841308-3541-4FAB-BC81-F71556F20B4A"}))).unwrap();
        assert_eq!((find(&saver, "Power plan").level, find(&saver, "Power plan").note.as_str()), (Level::Watch, "Power saver slows the CPU to save battery"));
        assert!(saver.tips.iter().any(|t| t.contains("Switch the power plan")), "{:?}", saver.tips);
        let hot = build(What::Slow, &deep(json!({"cpu_limit_percent": 45.0}))).unwrap();
        assert_eq!((find(&hot, "Power plan").level, find(&hot, "Power plan").note.as_str()), (Level::Bad, "The CPU is held to 45% of its top speed"));
        assert!(hot.tips.iter().any(|t| t.contains("too hot")), "{:?}", hot.tips);
        // a limit near the top is normal; and with no readings there is no row at all
        assert_eq!(find(&build(What::Slow, &deep(json!({"cpu_limit_percent": 95.0}))).unwrap(), "Power plan").level, Level::Good);
        assert!(build(What::Slow, &json!({"cpu_percent": 9.0})).unwrap().findings.iter().all(|f| !["Power plan", "Starts with Windows", "Disk activity"].contains(&f.label.as_str())));
    }

    #[test]
    fn levels_order_worst_last_and_cut_at_the_edges() {
        assert!(Level::Good < Level::Watch && Level::Watch < Level::Bad);
        assert_eq!((high(59.9, 60.0, 85.0), high(60.0, 60.0, 85.0), high(85.0, 60.0, 85.0)), (Level::Good, Level::Watch, Level::Bad));
        assert_eq!((low(60.0, 59.0, 39.0), low(59.0, 59.0, 39.0), low(39.0, 59.0, 39.0)), (Level::Good, Level::Watch, Level::Bad));
    }

    fn net(verdict: &str) -> Value {
        json!({"connected": true, "verdict": verdict, "headline": "H.", "type": "wifi", "ssid": "Home", "signal_percent": 31, "link_mbps": 866, "router_ms": 52.0, "router_loss_percent": 0.0,
            "internet_ms": 60.0, "internet_loss_percent": 17.0, "dns_ok": true, "down_mbps": 3.2, "up_mbps": 0.4})
    }

    #[test]
    fn a_weak_wifi_report_colours_each_measurement() {
        let r = build(What::Network, &net("weak_wifi")).unwrap();
        assert_eq!(r.level, Level::Bad, "a weak signal is a diagnosis, not a hint");
        assert_eq!(r.headline.as_deref(), Some("H."));
        assert_eq!((find(&r, "Wi-Fi signal").level, find(&r, "Router").level, find(&r, "Internet").level, find(&r, "Web addresses").level), (Level::Bad, Level::Bad, Level::Watch, Level::Good));
        assert_eq!(find(&r, "Connection").note, "Home · 866 Mbps");
        assert_eq!(find(&r, "Internet").note, "17% of test packets lost");
        let ok = build(What::Network, &json!({"connected": true, "verdict": "ok", "type": "ethernet", "router_ms": 3.0, "internet_ms": 18.0, "internet_loss_percent": 0.0, "dns_ok": true, "down_mbps": 0.1, "up_mbps": 0.0})).unwrap();
        assert_eq!(ok.level, Level::Good);
        assert_eq!(build(What::Network, &net("busy")).unwrap().level, Level::Watch);
    }

    #[test]
    fn a_dead_connection_reports_what_wifi_is_doing() {
        let d = json!({"connected": false, "verdict": "wifi_off", "headline": "Wi-Fi is switched off on this PC. Turn it on.", "wifi_present": true, "wifi_nearby": 0, "wifi_saved": 3});
        let r = build(What::Network, &d).unwrap();
        assert_eq!(r.level, Level::Bad);
        assert_eq!(find(&r, "Connection").value, "Switched off");
        assert_eq!(find(&r, "Networks nearby").level, Level::Watch);
        assert_eq!(find(&r, "Saved").value, "3");
    }

    #[test]
    fn crash_cards_show_each_app_and_the_pc_counts() {
        let apps = json!({"scope": "apps", "window_days": 30, "shown": [{"name": "Chrome", "crashes": 3, "hangs": 1, "last": "2026-01-02T10:00:00+00:00", "module": "chrome.dll"}, {"name": "Word", "crashes": 0, "hangs": 1, "last": null, "module": ""}]});
        let r = build(What::AppCrashes, &apps).unwrap();
        assert_eq!(find(&r, "Chrome").value, "3 crashes, 1 freeze");
        assert!(find(&r, "Chrome").note.starts_with("Last ") && find(&r, "Chrome").note.ends_with("Fault in chrome.dll"), "{}", find(&r, "Chrome").note);
        assert_eq!(find(&r, "Word").value, "1 freeze");
        assert!(r.headline.is_none(), "the crash text keeps its own detail");
        let none = build(What::AppCrashes, &json!({"scope": "apps", "window_days": 30, "shown": []})).unwrap();
        assert_eq!((none.level, none.findings[0].value.as_str()), (Level::Good, "None in 30 days"));

        let pc = json!({"scope": "pc", "window_days": 30, "unexpected_shutdowns": 2, "recent_unexpected_shutdowns": 1, "blue_screens": 1, "disk_errors": 0, "hardware_errors": 3});
        let r = build(What::SystemCrashes, &pc).unwrap();
        assert_eq!((r.level, find(&r, "Unexpected").level, find(&r, "Unexpected").note.as_str()), (Level::Bad, Level::Bad, "1 in the last 7 days"));
        assert_eq!((find(&r, "Blue").level, find(&r, "Disk and hardware").level), (Level::Bad, Level::Watch));
    }

    #[test]
    fn other_questions_have_no_card() {
        assert!(build(What::Disk, &json!({})).is_none() && build(What::TopMemory, &json!({})).is_none());
    }
}
