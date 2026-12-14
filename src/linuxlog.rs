//! Ubuntu and Linux crashes. Three entry points over one set of plain rules:
//!  * `report`: the crash history on Linux ("why did chrome crash", "why did my PC restart by itself"), read from the system
//!    journal and Ubuntu's /var/crash reports. Read only, no administrator rights.
//!  * `answer`: a Linux log pasted into the chat (dmesg, journalctl, syslog, a /var/crash report) and "where do I find the
//!    crash log on Ubuntu" questions, on any system.
//! The model never reads a log (a 1.5B model with a 3072-token prompt cannot); it only picks the question. Nothing here runs
//! model text and nothing leaves the PC. Only names, codes and numbers come out of a log: no paths, user names or host names.
//! The chat box is single-line, so a pasted log arrives with its line breaks turned into spaces: no rule relies on lines.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))] // `report_from` is only called on Linux; the tests run it everywhere
use crate::text::{list_words, times, when_words};
use chrono::{DateTime, Local};
use serde_json::{Value, json};

/// The text, and a lower-case copy with the same byte offsets (ASCII only), so a hit in one indexes the other.
struct Log<'a> {
    t: &'a str,
    l: String,
}

impl<'a> Log<'a> {
    fn new(t: &'a str) -> Self {
        Log { t, l: t.to_ascii_lowercase() }
    }
    fn has(&self, n: &str) -> bool {
        self.l.contains(n)
    }
    fn any(&self, n: &[&str]) -> bool {
        n.iter().any(|x| self.has(x))
    }
    /// The text after each occurrence of `n` (lower case), in the original case.
    fn after(&self, n: &str) -> Vec<&'a str> {
        self.l.match_indices(n).map(|(i, _)| &self.t[i + n.len()..]).collect()
    }
}

/// The first `n` characters.
fn head(s: &str, n: usize) -> &str {
    &s[..s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)]
}

/// The first word of `s`: it ends at a space or at one of , ; ( ) [ ] : " '
fn tok(s: &str) -> &str {
    s.trim_start().split(|c: char| c.is_whitespace() || ",;()[]:\"'".contains(c)).next().unwrap_or("")
}

/// Only plain name characters, 40 at most, so odd text in a log never reaches the answer.
fn clean(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || "._+-@".contains(*c)).take(40).collect()
}

/// A program or service name from a word that may be a path: "/usr/bin/foo" is "foo".
fn name(s: &str) -> String {
    clean(tok(s).rsplit('/').next().unwrap_or(""))
}

/// The word after " in " within the next 200 characters: where a crash happened ("in libc.so.6[7f...]").
fn lib_in(s: &str) -> String {
    let s = head(s, 200);
    s.find(" in ").map_or(String::new(), |k| clean(tok(&s[k + 4..])))
}

fn uniq(v: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for x in v.into_iter().filter(|x| !x.is_empty()) {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// "a, b and c" (three at most).
fn who(v: &[String]) -> String {
    let mut s = list_words(&v[..v.len().min(3)]);
    if v.len() > 3 {
        s += " and others";
    }
    s
}

/// How urgent (1 is read first) and what to tell the person.
type Found = (u8, String);

// ---- the rules: whole machine ----

/// "Kernel panic - not syncing: <reason>", up to where the next part of the report begins.
fn panic_reason(s: &str) -> String {
    let s = head(s.trim_start(), 70);
    let end = ["CPU:", "PID:", "Pid:", "Call Trace", "---[", "\n", " kernel:", " ["].iter().filter_map(|m| s.find(m)).min().unwrap_or(s.len());
    s[..end].trim().chars().filter(|c| !c.is_control()).collect()
}

fn kernel_panic(g: &Log) -> Option<Found> {
    if !g.has("kernel panic") {
        return None;
    }
    let why = g.after("kernel panic - not syncing:").first().map(|s| panic_reason(s)).unwrap_or_default();
    let low = why.to_ascii_lowercase();
    let fix = if low.contains("unable to mount root") {
        "It could not find or mount its root disk: a wrong disk in /etc/fstab or the boot loader, a missing or damaged initramfs, or a failing disk. Start an older kernel from GRUB's Advanced options, then run `sudo update-initramfs -u -k all` and `sudo update-grub`."
    } else if low.contains("attempted to kill init") {
        "The very first program (systemd) died, usually because of a damaged root filesystem or a broken library. Check the disk from a live USB with `fsck`."
    } else if low.contains("fatal exception") || low.contains("lockup") || low.contains("hung_task") {
        "A bug in the kernel or one of its drivers: the Call Trace and the \"Modules linked in\" list name the driver. A driver from outside Ubuntu (nvidia, virtualbox, zfs, a wifi card) is the usual suspect. Update the kernel and drivers, and start an older kernel from GRUB's Advanced options if it began after an update."
    } else {
        "The reason is on the line after \"Kernel panic\". Update the kernel and drivers; if it keeps happening, test the memory with memtest86+ and check the temperatures."
    };
    let said = if why.is_empty() { String::new() } else { format!(" (\"{why}\")") };
    Some((1, format!("The Linux kernel stopped itself with a kernel panic{said}, so the machine froze or restarted. {fix}")))
}

fn machine_check(g: &Log) -> Option<Found> {
    if !g.any(&["machine check", "[hardware error]", "hardware error:"]) && !(g.has("edac") && g.any(&["uncorrected", "ue memory"])) {
        return None;
    }
    Some((2, "The processor or the memory reported a hardware error (a machine check). That is a real hardware fault far more often than a software bug. Test the memory with memtest86+ (boot it from the GRUB menu or a USB stick), check the temperatures and the power supply, and keep the error text if you contact the maker.".into()))
}

fn too_hot(g: &Log) -> Option<Found> {
    let off = g.has("critical temperature reached") || (g.has("thermal") && g.has("shutting down"));
    if !off && !g.any(&["above threshold, cpu clock throttled", "temperature above threshold", "cpu clock throttled"]) {
        return None;
    }
    let what = if off { " and the machine switched itself off to protect itself" } else { ", so Linux slowed it down" };
    Some((if off { 2 } else { 5 }, format!("The processor got too hot{what}. Clean the fans and vents, check that the cooler sits well, and run `sensors` (package lm-sensors) to watch the temperatures.")))
}

fn disk_errors(g: &Log) -> Option<Found> {
    if !g.any(&["i/o error, dev ", "buffer i/o error", "ext4-fs error", "remounting filesystem read-only", "failed command: read fpdma", "failed command: write fpdma", "unrecovered read error", "exception emask"])
        && !(g.has("nvme") && g.any(&["i/o error", "controller is down", "i/o cq failure"]))
        && !(g.any(&["xfs (", "btrfs"]) && g.any(&["corruption", "csum failed", "metadata i/o error"]))
    {
        return None;
    }
    let dev = g.after("i/o error, dev ").first().map(|s| name(s)).or_else(|| g.after("(device ").first().map(|s| name(s))).unwrap_or_default();
    let of = if dev.is_empty() { "A disk".to_string() } else { format!("The disk {dev}") };
    let smart = if dev.is_empty() { "/dev/sda".to_string() } else { format!("/dev/{}", dev.trim_end_matches(|c: char| c.is_ascii_digit() && !dev.starts_with("nvme"))) };
    let ro = if g.has("remounting filesystem read-only") { ", and Linux remounted the filesystem read-only to protect it" } else { "" };
    Some((3, format!("{of} reported read or write errors{ro}. That means a failing disk, a loose or bad cable, or a damaged filesystem. Back up your files now, check the disk's own health with `sudo smartctl -a {smart}` (package smartmontools), and repair the filesystem from a live USB with `sudo fsck -f`.")))
}

fn disk_full(g: &Log) -> Option<Found> {
    g.has("no space left on device").then(|| (5, "A disk is full (\"No space left on device\"). Services and the desktop fail in odd ways when that happens. `df -h` shows which disk, `sudo du -xh / --max-depth=2 | sort -h | tail` shows what is big, and `sudo apt clean` and `sudo journalctl --vacuum-size=200M` free some room.".into()))
}

fn kernel_bug(g: &Log) -> Option<Found> {
    if g.has("kernel panic") || !g.any(&["bug: unable to handle", "oops: ", "kernel bug at", "general protection fault, probably", "unable to handle kernel"]) {
        return None;
    }
    let what = if g.has("null pointer dereference") {
        "used an empty (null) pointer"
    } else if g.has("paging request") {
        "touched a bad memory address"
    } else {
        "hit an invalid operation"
    };
    let modules: Vec<String> = g.after("modules linked in:").first().map(|s| head(s, 120).split_whitespace().take(6).map(clean).collect()).unwrap_or_default();
    let comm = g.after("comm: ").first().map(|s| name(s)).unwrap_or_default();
    let mut s = format!("The kernel {what} (a kernel \"Oops\"), which is a bug in the kernel or in one of its drivers.");
    if !comm.is_empty() {
        s += &format!(" The process running at the time was {comm}.");
    }
    if !modules.is_empty() {
        s += &format!(" Drivers loaded then include {}.", list_words(&modules));
    }
    if g.any(&["tainted: p", "tainted: g  o", "tainted: po", "tainted: pe"]) {
        s += " The kernel is marked tainted by a driver from outside the kernel (nvidia, virtualbox and zfs are common), which is the first suspect.";
    }
    s += " Update the kernel and drivers (`sudo apt update && sudo apt full-upgrade`), start an older kernel from GRUB's Advanced options if it began after an update, and keep the Call Trace if you report it.";
    Some((4, s))
}

fn gpu(g: &Log) -> Option<Found> {
    let xid = g.after("nvrm: xid ").first().and_then(|s| s.split_once("): ").map(|(_, r)| r)).and_then(|r| tok(r).parse::<u32>().ok());
    let what = if let Some(x) = xid {
        let w = match x {
            79 => "the NVIDIA card fell off the bus (power, heat, a loose card or the driver)",
            31 => "a program made the NVIDIA GPU touch memory it should not (usually a bug in that program or the driver)",
            13 => "an error in the NVIDIA graphics engine (usually a bug in a program or the driver)",
            43 => "the NVIDIA GPU was reset because a program crashed it",
            48 => "an uncorrectable memory error on the NVIDIA card (failing hardware)",
            62 | 119 | 120 => "the NVIDIA card's own controller stopped answering",
            _ => "an NVIDIA GPU error",
        };
        format!("{w} (Xid {x})")
    } else if g.has("fallen off the bus") {
        "the NVIDIA card fell off the bus (power, heat, a loose card or the driver)".to_string()
    } else if g.has("amdgpu") && g.any(&["ring gfx", "gpu reset"]) {
        "the AMD graphics driver had to reset the GPU after it stopped answering".to_string()
    } else if g.has("i915") && g.any(&["gpu hang", "resetting chip", "gpu crash"]) {
        "the Intel graphics driver reported a GPU hang and reset it".to_string()
    } else if g.has("nouveau") && g.any(&["fifo:", "timeout"]) {
        "the open-source nouveau driver for NVIDIA reported errors".to_string()
    } else {
        return None;
    };
    Some((4, format!("The graphics driver reported a problem: {what}. This can freeze the screen or kill the desktop. Update the graphics driver (`ubuntu-drivers devices`, then `sudo ubuntu-drivers autoinstall`), and check the cooling and the power supply.")))
}

fn lockup(g: &Log) -> Option<Found> {
    if g.has("blocked for more than") {
        let task = g.after("info: task ").first().map(|s| name(s)).unwrap_or_default();
        let secs = g.after("blocked for more than ").first().map(|s| tok(s).to_string()).unwrap_or_default();
        let t = if task.is_empty() { "A task".to_string() } else { format!("The task {task}") };
        return Some((5, format!("{t} was stuck for more than {secs} seconds. That is almost always waiting on a disk or a network share (NFS or CIFS) that stopped answering. Check the disk for errors (`sudo dmesg -T | grep -i error`, `sudo smartctl -a /dev/sda`) and the network storage if there is any.")));
    }
    if let Some(s) = g.after("soft lockup - cpu#").first() {
        let cpu = tok(s);
        let proc = s.find('[').map(|i| name(&s[i + 1..])).filter(|p| !p.is_empty()).map_or(String::new(), |p| format!(" while running {p}"));
        return Some((5, format!("A processor core (number {cpu}) got stuck{proc}. Typical causes are a driver bug, overheating, or a virtual machine that was paused or starved of CPU. On a virtual machine, check the load on the host.")));
    }
    g.any(&["self-detected stall", "detected stalls on cpu"]).then(|| (5, "The kernel reported a stalled processor (an RCU stall): a CPU was stuck or starved. Typical causes are a driver bug, overheating, or a virtual machine starved of CPU. Update the kernel and check the temperatures.".into()))
}

fn unclean_shutdown(g: &Log) -> Option<Found> {
    g.any(&["recovering journal", "was not cleanly unmounted", "uncleanly shut down", "unclean shutdown"]).then(|| (6, "The last shutdown was not clean: the machine lost power, was reset or froze, so Linux had to repair the filesystem when it started. The cause is not in this part of the log. Look at the end of the boot before: `journalctl -b -1 -e`. If it just stops with no error, it was a power cut, a hard reset or a hardware freeze.".into()))
}

fn dpkg_error(g: &Log) -> Option<Found> {
    if !g.any(&["dpkg: error processing package", "sub-process /usr/bin/dpkg returned an error code"]) {
        return None;
    }
    let pkg = g.after("dpkg: error processing package ").first().map(|s| name(s)).unwrap_or_default();
    let p = if pkg.is_empty() { "A package".to_string() } else { format!("The package {pkg}") };
    Some((7, format!("{p} failed to install or upgrade, which can leave programs half installed and block updates. Try `sudo dpkg --configure -a`, then `sudo apt -f install`. The lines just above the error say why it failed.")))
}

fn xorg(g: &Log) -> Option<Found> {
    g.any(&["fatal server error", "(ee) backtrace", "xorg: unexpected signal"]).then(|| (6, "The display server (Xorg) crashed, so the desktop session ended and you landed back at the login screen. Lines starting with (EE) in /var/log/Xorg.0.log (or `journalctl -b -1 | grep -i xorg`) say why. A graphics driver is the most common cause: update it.".into()))
}

// ---- the rules: one program or service ----

fn out_of_memory(g: &Log) -> Option<Found> {
    if !g.any(&["out of memory:", "oom-killer", "oom-kill:", "oom_reaper", "due to memory pressure", "oomkilled"]) {
        return None;
    }
    let mut v: Vec<String> = g.after("killed process ").iter().filter_map(|s| head(s, 40).split_once('(').and_then(|(_, r)| r.split_once(')')).map(|(n, _)| clean(n))).collect();
    v.extend(g.after("task=").iter().map(|s| clean(tok(s))));
    v.extend(g.after("killed /").iter().filter(|s| head(s, 250).contains("memory pressure")).map(|s| clean(tok(s).rsplit('/').next().unwrap_or("").trim_end_matches(".scope"))));
    let v = uniq(v);
    let victim = if v.is_empty() { "one or more programs".to_string() } else { who(&v) };
    Some((3, format!("The machine ran out of memory, so Linux killed {victim} to stay alive (the out-of-memory killer; it picks the biggest program). Close heavy programs, add RAM or swap (`free -h` and `swapon --show` show what there is), or find what keeps growing: a leak, many browser tabs, or a container with no memory limit.")))
}

/// What a program was doing when the kernel stopped it, and where.
struct Hit {
    prog: String,
    lib: String,
    null: bool,
}

fn user_crash(g: &Log) -> Option<Found> {
    let mut hits: Vec<Hit> = vec![];
    for (i, _) in g.l.match_indices("segfault at ") {
        let rest = &g.t[i + 12..];
        let null = u64::from_str_radix(tok(rest).trim_start_matches("0x"), 16).is_ok_and(|a| a < 0x1000);
        hits.push(Hit { prog: name(g.t[..i].trim_end().rsplit(char::is_whitespace).next().unwrap_or("")), lib: lib_in(rest), null });
    }
    // "traps: foo[123] general protection fault ip:... in libbar.so": the same thing for a program, not the kernel
    for s in g.after("traps: ") {
        let h = head(s, 200);
        if h.contains(" general protection") || h.contains(" trap ") {
            hits.push(Hit { prog: name(s), lib: lib_in(s), null: false });
        }
    }
    hits.retain(|h| !h.prog.is_empty());
    let last = hits.last()?;
    let progs = uniq(hits.iter().map(|h| h.prog.clone()));
    let (p, lw) = (last.prog.to_lowercase(), last.lib.to_lowercase());
    let gfx = ["nvidia", "libgl", "libegl", "mesa", "amdgpu", "radeon", "iris", "i965", "nouveau", "vulkan", "gallium", "libdrm"].iter().any(|k| lw.contains(k));
    let libc = lw.starts_with("libc.") || lw.starts_with("ld-");
    let place = if last.lib.is_empty() {
        String::new()
    } else if lw.starts_with(&p) || lw.starts_with(&format!("lib{p}")) {
        " inside its own code".to_string()
    } else if gfx {
        format!(" in {}, a graphics library", last.lib)
    } else if libc {
        format!(" in {}, the C library, which usually means memory was damaged earlier (a bug elsewhere, or faulty RAM)", last.lib)
    } else {
        format!(" in {}", last.lib)
    };
    let how = if last.null { "used an empty (null) pointer" } else { "touched memory it does not own" };
    let first = if progs.len() == 1 { format!("{} crashed {} (a segmentation fault).", last.prog, times(hits.len())) } else { format!("{} programs crashed with a segmentation fault: {}. The most recent was {}.", progs.len(), who(&progs), last.prog) };
    let fix = if gfx {
        "Update the graphics driver (`sudo ubuntu-drivers autoinstall`)."
    } else if libc {
        "If different programs crash like this, test the memory with memtest86+."
    } else {
        "Update the program (`sudo apt update && sudo apt upgrade`). If it keeps happening, `coredumpctl info` or a report in /var/crash shows where."
    };
    Some((6, format!("{first} It {how}{place}. {fix}")))
}

/// What a systemd signal name means.
fn signal_words(sig: &str) -> &'static str {
    match sig.to_ascii_uppercase().as_str() {
        "SEGV" => "crashed (segmentation fault)",
        "ABRT" => "aborted itself (a failed internal check, or memory damage it noticed)",
        "KILL" => "was killed (by the out-of-memory killer, or by someone)",
        "BUS" => "crashed (bus error: bad memory access)",
        "ILL" => "crashed (illegal instruction: a wrong build or a damaged file)",
        "FPE" => "crashed (arithmetic error)",
        "TERM" => "was told to stop",
        _ => "failed",
    }
}

fn service_failure(g: &Log) -> Option<Found> {
    let mut v: Vec<(String, &'static str)> = vec![];
    for (i, _) in g.l.match_indices(".service: ") {
        let rest = &g.l[i + 10..];
        let what = if rest.starts_with("main process exited, code=") {
            let r = &g.t[i + 10 + 26..];
            let (code, sig) = (tok(r).to_ascii_lowercase(), r.split_once("status=").map_or("", |(_, s)| tok(s)).rsplit('/').next().unwrap_or(""));
            if code == "exited" { "stopped with an error" } else { signal_words(sig) }
        } else if let Some(r) = rest.strip_prefix("failed with result '") {
            match tok(r) {
                "core-dump" => "crashed and dumped core",
                "oom-kill" => "was killed because the machine ran out of memory",
                "timeout" => "took too long to start or stop",
                "watchdog" => "stopped answering and was cut off by its watchdog",
                "start-limit-hit" => "failed too many times in a row and was given up on",
                "resources" => "could not get the memory, files or processes it needs",
                "signal" => "was stopped by a signal",
                _ => "failed",
            }
        } else if rest.starts_with("start request repeated too quickly") {
            "failed too many times in a row and was given up on"
        } else {
            continue;
        };
        let svc = clean(g.t[..i].trim_end().rsplit(char::is_whitespace).next().unwrap_or(""));
        if !svc.is_empty() {
            v.push((svc, what));
        }
    }
    // the most serious wording for each service, in the order they first appeared
    let mut items: Vec<(String, &'static str)> = vec![];
    for (s, w) in v {
        match items.iter_mut().find(|(n, _)| *n == s) {
            Some(it) => {
                if it.1 == "failed" || (w != "failed" && w != "stopped with an error") {
                    it.1 = w;
                }
            }
            None => items.push((s, w)),
        }
    }
    let lines: Vec<String> = items.iter().take(3).map(|(s, w)| format!("{s} {w}")).collect();
    (!lines.is_empty()).then(|| (6, format!("{}. `systemctl status NAME` and `journalctl -u NAME -b` show the service's own last messages, which usually name the cause.", list_words(&lines))))
}

/// The field after `key` ("executablepath: ") in one report, in the original case.
fn field<'a>(h: &'a str, key: &str) -> Option<&'a str> {
    h.to_ascii_lowercase().find(key).map(|i| &h[i + key.len()..])
}

fn core_dump(g: &Log) -> Option<Found> {
    let mut v: Vec<String> = vec![];
    // systemd-coredump: "Process 1234 (name) of user 1000 dumped core."
    for s in g.after("process ") {
        let h = head(s, 140);
        if let Some((pid, rest)) = h.split_once(' ') {
            if !pid.is_empty() && pid.chars().all(|c| c.is_ascii_digit()) && rest.starts_with('(') && (h.contains("dumped core") || h.contains("terminated abnormally")) {
                v.push(clean(tok(&rest[1..])));
            }
        }
    }
    // Ubuntu's apport report (/var/crash/*.crash): "ProblemType: Crash", "ExecutablePath: /usr/bin/foo", "SignalName: SIGSEGV"
    let (mut oops, mut sigs) = (0, vec![]);
    for s in g.after("problemtype: ") {
        let h = head(s, 6000);
        let h = &h[..h.to_ascii_lowercase().find("problemtype: ").unwrap_or(h.len())];
        match tok(h).to_ascii_lowercase().as_str() {
            "crash" => {
                v.extend(field(h, "executablepath: ").map(name));
                sigs.extend(field(h, "signalname: ").map(|s| clean(tok(s))));
            }
            "kerneloops" => oops += 1,
            _ => {}
        }
    }
    let v = uniq(v);
    if v.is_empty() && oops == 0 {
        return None;
    }
    let mut s = String::new();
    if !v.is_empty() {
        let sig = uniq(sigs).first().map(|x| format!(" with {x}")).unwrap_or_default();
        s += &format!("{} crashed{sig} and left a report. Ubuntu's crash reporter (apport) keeps them in /var/crash, and `coredumpctl list` and `coredumpctl info NAME` show core dumps. A crash that began after an update is often fixed by a newer package: `sudo apt update && sudo apt upgrade`.", who(&v));
    }
    if oops > 0 {
        s += &format!("{}Ubuntu also saved {} of a kernel crash (an Oops): the kernel or a driver hit a bug. Update the kernel and drivers.", if s.is_empty() { "" } else { " " }, if oops == 1 { "a report" } else { "reports" });
    }
    Some((6, s))
}

/// Rules about one program or service.
const APP_RULES: &[fn(&Log) -> Option<Found>] = &[out_of_memory, user_crash, service_failure, core_dump];
/// Rules about the whole machine.
const PC_RULES: &[fn(&Log) -> Option<Found>] = &[kernel_panic, machine_check, too_hot, disk_errors, kernel_bug, gpu, lockup, disk_full, unclean_shutdown, xorg, dpkg_error];

fn run(rules: &[&[fn(&Log) -> Option<Found>]], g: &Log) -> Vec<Found> {
    let mut f: Vec<Found> = rules.iter().flat_map(|r| r.iter()).filter_map(|r| r(g)).collect();
    f.sort_by_key(|x| x.0); // stable: equal urgency keeps the order above
    f
}

/// One finding as it is, or "I found N problems" with the first four.
fn say(mut f: Vec<Found>) -> String {
    match f.len() {
        1 => f.remove(0).1,
        n => {
            let mut s = format!("I found {n} problems in this log, most serious first:");
            for (_, t) in f.iter().take(4) {
                s += &format!("\n- {t}");
            }
            if n > 4 {
                s += &format!("\n(and {} more)", n - 4);
            }
            s
        }
    }
}

// ---- a log pasted into the chat, and questions about where logs are ----

const NOTHING: &str = "I read it, but found no crash I recognise: no kernel panic, out-of-memory kill, crash with a signal, disk or driver error, or failed service. The cause is often a few lines before the first error, or at the end of the boot before. Paste the lines from just before it, or the output of `journalctl -b -1 -e` (the end of the boot before the restart) and `sudo dmesg -T | tail -100`.";

const WHERE: &str = "Where Ubuntu and Linux keep crash information:\n\
- Crash reports: /var/crash/*.crash (Ubuntu's apport). Open one in a text editor and paste its top part (ProblemType, ExecutablePath, Signal, StacktraceTop).\n\
- Kernel messages (panics, out of memory, disk and driver errors): `sudo dmesg -T | tail -100`, or `journalctl -k -b -1` for the boot before a restart.\n\
- How the last boot ended: `journalctl -b -1 -e`, and `last -x | head` lists reboots and crashes.\n\
- One program: `coredumpctl list`, then `coredumpctl info NAME`.\n\
- One service: `systemctl status NAME` and `journalctl -u NAME -b`.\n\
Paste what you find here and I will read it. It is read on this PC and goes nowhere.";

/// What each Linux crash word means, for a question with no log in it.
const TOPICS: &[(&[&str], &str)] = &[
    (&["kernel panic"], "A kernel panic is Linux stopping itself because it hit an error it cannot recover from: a broken driver, a missing root disk or failing hardware. The message after \"Kernel panic - not syncing\" says why."),
    (&["oops"], "A kernel Oops is the kernel catching itself doing something invalid, usually a bug in a driver. The system may keep running but is not trustworthy until you restart."),
    (&["segfault", "segfaults", "segmentation"], "A segmentation fault means a program touched memory it does not own and the kernel stopped it. Updating the program or its libraries is the first thing to try; faulty RAM can cause it for many programs at once."),
    (&["oom", "out of memory"], "The out-of-memory (OOM) killer is Linux picking the biggest program and killing it when the machine runs out of memory and swap. The kernel log names the victim."),
    (&["coredump", "coredumpctl", "core dump"], "A core dump is a snapshot of a crashed program's memory. On Ubuntu systemd keeps them: `coredumpctl list` shows them."),
    (&["apport", "/var/crash"], "Apport is Ubuntu's crash reporter. It saves a report in /var/crash for each crash, which names the program, the signal and the top of its stack."),
];

const LINUX_WORDS: &[&str] = &["ubuntu", "linux", "debian", "fedora", "centos", "rhel", "dmesg", "journalctl", "syslog", "apport", "coredumpctl", "systemd", "segfault", "segfaults", "oom"];
const LINUX_PHRASES: &[&str] = &["kern.log", "/var/log", "/var/crash", "kernel panic", "oom killer", "oom-killer", "out of memory killer", "core dump", "coredump"];
const CRASH_TALK: &[&str] = &["crash", "crashed", "crashes", "crashing", "log", "logs", "panic", "oops", "dump", "dumps", "froze", "freeze", "frozen", "hang", "hung", "restarted", "rebooted", "died", "killed", "segfault", "segfaults", "oom"];

/// Counts of hh:mm:ss in the text: the sign of a syslog or journalctl line.
fn stamps(l: &str) -> usize {
    l.as_bytes().windows(8).filter(|w| w[0].is_ascii_digit() && w[1].is_ascii_digit() && w[2] == b':' && w[3].is_ascii_digit() && w[4].is_ascii_digit() && w[5] == b':' && w[6].is_ascii_digit() && w[7].is_ascii_digit()).count()
}

/// dmesg's "[  123.456789]".
fn dmesg_stamp(l: &str) -> bool {
    l.match_indices('[').any(|(i, _)| {
        let r = l[i + 1..].trim_start_matches(' ');
        let d = r.bytes().take_while(u8::is_ascii_digit).count();
        d > 0 && r[d..].starts_with('.') && r[d + 1..].bytes().take_while(u8::is_ascii_digit).count() > 0
    })
}

/// A shorter bubble for a long paste, so the chat stays readable (the log itself is not kept).
pub fn shorten(t: &str) -> String {
    let n = t.chars().count();
    if n <= 300 { t.to_string() } else { format!("{} ... ({n} characters pasted)", head(t, 240).trim_end()) }
}

/// The answer to a pasted Linux log or a question about Linux crash logs; `None` for anything else, which goes to the model.
pub fn answer(text: &str) -> Option<String> {
    let g = Log::new(text);
    let linuxy = g.any(&["kernel:", "systemd[", "systemd-", "problemtype:", "call trace:", "apport", "journald"]) || dmesg_stamp(&g.l);
    if text.len() >= 60 && (linuxy || stamps(&g.l) >= 2) {
        let f = run(&[APP_RULES, PC_RULES], &g);
        if !f.is_empty() {
            return Some(say(f));
        }
        if linuxy {
            return Some(NOTHING.to_string());
        }
    }
    let words: Vec<&str> = g.l.split(|c: char| !(c.is_alphanumeric() || "/.-".contains(c))).filter(|w| !w.is_empty()).collect();
    let linux = words.iter().any(|w| LINUX_WORDS.contains(w)) || LINUX_PHRASES.iter().any(|p| g.has(p));
    let crashy = words.iter().enumerate().any(|(i, w)| CRASH_TALK.contains(w) && !(*w == "log" && matches!(words.get(i + 1), Some(&"in" | &"into" | &"on" | &"out" | &"off")))) || g.has("core dump");
    if !(linux && crashy) {
        return None;
    }
    let topic = TOPICS.iter().find(|(keys, _)| keys.iter().any(|k| words.contains(k) || (k.contains(' ') && g.has(k)))).map_or(String::new(), |(_, t)| format!("{t}\n\n"));
    Some(format!("{topic}{WHERE}"))
}

// ---- the crash history on Linux ----

/// What was read from the system. Each part is plain text; an empty one means it could not be read or has nothing.
#[derive(Default)]
pub struct Inputs {
    /// Kernel messages of the last 30 days (`journalctl -k`).
    pub kernel: String,
    /// Warnings and worse from everything else (services, systemd-coredump).
    pub journal: String,
    /// The last lines of the boot before this one, and when its last line was written.
    pub prev_boot: String,
    /// Ubuntu crash reports from /var/crash (the first part of each file).
    pub reports: Vec<String>,
}

/// "2026-12-14T10:22:01+0530 host ..." (journalctl -o short-iso): when that line was written.
pub fn stamp_of(line: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_str(line.split_whitespace().next()?, "%Y-%m-%dT%H:%M:%S%z").ok().map(|t| t.with_timezone(&Local))
}

/// Did the boot end the normal way? Its last lines say so when the machine was shut down or restarted.
fn ended_normally(tail: &str) -> bool {
    let l = tail.to_ascii_lowercase();
    ["journal stopped", "reached target shutdown", "reached target final step", "systemd-shutdown", "shutting down", "system is powering down", "system is rebooting", "powering off", "system is halting"].iter().any(|n| l.contains(n))
}

/// Only the lines (or whole reports) that mention `app`.
fn only_about(text: &str, app: &str) -> String {
    let a = app.to_ascii_lowercase();
    text.lines().filter(|l| l.to_ascii_lowercase().contains(&a)).collect::<Vec<_>>().join("\n")
}

/// The answer and its data. `pc` is the question about the machine ("why did my PC restart"); otherwise about programs, narrowed to
/// `app` when one is named ("why did chrome crash").
pub fn report_from(pc: bool, app: Option<&str>, inp: &Inputs) -> (String, Value) {
    let app = app.map(str::trim).filter(|a| !a.is_empty());
    let everything = format!("{}\n{}\n{}", inp.kernel, inp.journal, inp.reports.join("\n"));
    let machine = Log::new(&everything);
    let pc_found = run(&[PC_RULES], &machine);
    let prev_end = inp.prev_boot.lines().rev().find_map(stamp_of);
    let abrupt = !inp.prev_boot.trim().is_empty() && !ended_normally(&inp.prev_boot);
    let readable = !everything.trim().is_empty() || !inp.prev_boot.trim().is_empty();
    let data = json!({
        "scope": if pc { "pc" } else { "apps" },
        "last_boot_ended_unexpectedly": abrupt,
        "machine_problems": pc_found.len(),
        "crash_reports": inp.reports.len(),
        "journal_readable": readable,
    });
    if !readable {
        return ("I couldn't read the system journal. On Ubuntu your account needs to be in the adm group (`sudo usermod -aG adm $USER`, then sign out and in), and `journalctl` has to be installed.".into(), data);
    }
    let when = prev_end.map_or(String::new(), |t| format!(", {}", when_words(t)));
    let text = if pc {
        let mut parts: Vec<String> = vec![];
        if abrupt {
            parts.push(format!("The last time this PC went down it did not shut down normally{when}: the log just stops, with no shutdown messages. That is a power cut, a forced reset, a freeze or a crash."));
        } else if inp.prev_boot.trim().is_empty() {
            parts.push("There is no log of the boot before this one, so I can't tell how it ended. To keep logs across restarts: `sudo mkdir -p /var/log/journal && sudo systemctl restart systemd-journald`.".into());
        }
        if pc_found.is_empty() {
            if !abrupt {
                parts.push("The journal shows no kernel panic, hardware or disk error, driver reset or stuck processor in the last 30 days.".into());
            }
        } else {
            parts.push(say(pc_found));
        }
        parts.join("\n")
    } else {
        let scoped = match app {
            Some(a) => {
                // journal lines that mention it, and the whole of each crash report that does (its fields are on different lines)
                let mut s = only_about(&format!("{}\n{}", inp.kernel, inp.journal), a);
                for r in inp.reports.iter().filter(|r| r.to_ascii_lowercase().contains(&a.to_ascii_lowercase())) {
                    s += "\n";
                    s += r;
                }
                s
            }
            None => everything.clone(),
        };
        let found = run(&[APP_RULES], &Log::new(&scoped));
        let mut s = if found.is_empty() {
            match app {
                Some(a) => format!("The system journal and /var/crash have no record of {a} crashing in the last 30 days."),
                None => "The system journal and /var/crash have no record of a program crashing in the last 30 days.".to_string(),
            }
        } else {
            say(found)
        };
        if abrupt || !pc_found.is_empty() {
            s += "\nThe PC itself also had a problem: ask \"why did my PC crash\" for that.";
        }
        s
    };
    (text, data)
}

#[cfg(target_os = "linux")]
fn journalctl(args: &[&str]) -> String {
    use std::process::{Command, Stdio};
    // fixed words and numbers only, never text from the model or the user
    let out = Command::new("journalctl").args(["--no-pager", "-q", "-o", "short-iso"]).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// /var/crash/*.crash, newest ten, the first 20 KB of each (the fields come first, the stack trace after).
#[cfg(target_os = "linux")]
fn crash_reports() -> Vec<String> {
    use std::io::Read;
    let mut files: Vec<_> = std::fs::read_dir("/var/crash").into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "crash")).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files
        .into_iter()
        .take(10)
        .filter_map(|(_, p)| {
            let mut buf = vec![];
            std::fs::File::open(p).ok()?.take(20_000).read_to_end(&mut buf).ok()?;
            Some(String::from_utf8_lossy(&buf).into_owned())
        })
        .collect()
}

/// The crash history on Linux. Read only: `journalctl` and /var/crash, no sudo.
#[cfg(target_os = "linux")]
pub fn report(pc: bool, app: Option<&str>) -> (String, Value) {
    let inp = Inputs {
        kernel: journalctl(&["-k", "--since", "30 days ago", "-n", "50000"]),
        journal: journalctl(&["-p", "warning", "--since", "30 days ago", "-n", "20000"]),
        prev_boot: if pc { journalctl(&["-b", "-1", "-n", "40"]) } else { String::new() },
        reports: crash_reports(),
    };
    report_from(pc, app, &inp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(s: &str) -> String {
        s.split_whitespace().collect::<Vec<_>>().join(" ") // what the single-line chat box does to a paste
    }

    const SEGV: &str = "Dec 14 10:22:01 myhost kernel: [ 1234.567] chrome[4821]: segfault at 0 ip 00007f1c2 sp 00007ffd error 4 in libc.so.6[7f1c0000+1c0000]\nDec 14 10:22:02 myhost kernel: [ 1234.568] Code: 48 89";
    const OOM: &str = "Dec 14 03:10:11 myhost kernel: Out of memory: Killed process 5521 (firefox) total-vm:9123456kB, anon-rss:7000000kB\nDec 14 03:10:11 myhost kernel: oom-kill:constraint=CONSTRAINT_NONE,task=firefox,pid=5521,uid=1000";
    const PANIC: &str = "kernel: Kernel panic - not syncing: VFS: Unable to mount root fs on unknown-block(0,0)\nkernel: CPU: 0 PID: 1 Comm: swapper/0 Not tainted 5.15.0-91-generic\nkernel: Call Trace:";
    const SVC: &str = "Dec 14 09:00:01 myhost systemd[1]: nginx.service: Main process exited, code=dumped, status=11/SEGV\nDec 14 09:00:01 myhost systemd[1]: nginx.service: Failed with result 'core-dump'.";
    const APPORT: &str = "ProblemType: Crash\nDate: Tue Dec 14 10:22:01 2026\nExecutablePath: /home/alice/bin/myapp\nSignal: 11\nSignalName: SIGSEGV\nStacktraceTop: foo () at bar.c:12\n";

    #[test]
    fn a_segfault_names_the_program_and_the_library() {
        let a = answer(SEGV).unwrap();
        assert!(a.contains("chrome crashed once") && a.contains("empty (null) pointer") && a.contains("libc.so.6") && a.contains("memory"), "{a}");
    }

    #[test]
    fn the_same_works_when_the_paste_has_lost_its_line_breaks() {
        for log in [SEGV, OOM, PANIC, SVC, APPORT] {
            assert_eq!(answer(&flat(log)).map(|a| a.lines().next().unwrap_or("").to_string()), answer(log).map(|a| a.lines().next().unwrap_or("").to_string()), "{log}");
        }
    }

    #[test]
    fn out_of_memory_names_who_was_killed() {
        let a = answer(OOM).unwrap();
        assert!(a.contains("ran out of memory") && a.contains("killed firefox ") && !a.contains("firefox and firefox"), "{a}");
    }

    #[test]
    fn a_kernel_panic_says_why() {
        let a = answer(PANIC).unwrap();
        assert!(a.contains("kernel panic") && a.contains("root disk") && a.contains("update-initramfs"), "{a}");
    }

    #[test]
    fn a_crashed_service_is_named() {
        let a = answer(SVC).unwrap();
        assert!(a.contains("nginx crashed") || a.contains("nginx crashed and dumped core"), "{a}");
    }

    #[test]
    fn an_apport_report_names_the_program_not_its_path() {
        let a = answer(&format!("{APPORT}ProcEnviron: user=alice kernel: x systemd-y")).unwrap();
        assert!(a.contains("myapp crashed with SIGSEGV") && !a.contains("alice") && !a.contains("/home"), "{a}");
    }

    #[test]
    fn several_problems_come_most_serious_first() {
        let a = answer(&format!("{SEGV}\n{PANIC}\n{OOM}")).unwrap();
        assert!(a.starts_with("I found 3 problems") && a.find("kernel panic").unwrap() < a.find("ran out of memory").unwrap() && a.find("ran out of memory").unwrap() < a.find("chrome crashed").unwrap(), "{a}");
    }

    #[test]
    fn disk_gpu_and_heat_are_recognised() {
        let d = answer("kernel: [ 55.1] blk_update_request: I/O error, dev sda, sector 123 op 0x0\nkernel: EXT4-fs error (device sda2): ext4_find_entry\nkernel: Remounting filesystem read-only").unwrap();
        assert!(d.contains("The disk sda") && d.contains("read-only") && d.contains("smartctl -a /dev/sda"), "{d}");
        let x = answer("kernel: [ 9.9] NVRM: Xid (PCI:0000:01:00): 79, pid=1234, GPU has fallen off the bus.\nkernel: [ 9.9] more text to be long enough here").unwrap();
        assert!(x.contains("Xid 79") && x.contains("ubuntu-drivers"), "{x}");
        let h = answer("kernel: [ 7.7] CPU0: Core temperature above threshold, cpu clock throttled (total events = 1)\nkernel: [ 7.8] CPU1: Package temperature above threshold").unwrap();
        assert!(h.contains("too hot") && h.contains("slowed it down"), "{h}");
    }

    #[test]
    fn a_log_with_nothing_known_says_so_and_what_to_paste() {
        let a = answer("Dec 14 10:00:01 myhost systemd[1]: Started Daily apt download activities.\nDec 14 10:00:02 myhost systemd[1]: Finished Daily apt upgrade and clean activities.").unwrap();
        assert!(a.contains("found no crash I recognise") && a.contains("journalctl -b -1 -e"), "{a}");
    }

    #[test]
    fn nothing_private_comes_out() {
        let a = answer(SEGV).unwrap() + &answer(OOM).unwrap() + &answer(SVC).unwrap();
        assert!(!a.contains("myhost") && !a.contains("alice") && !a.contains("1000") && !a.contains("4821"), "{a}");
    }

    #[test]
    fn questions_about_linux_crash_logs_get_the_places_to_look() {
        for q in ["where is the crash log on ubuntu", "how do I read a kernel panic", "why did my linux server crash", "ubuntu keeps freezing, where are the logs", "what is a segfault", "how do I check dmesg after a crash"] {
            let a = answer(q).unwrap_or_else(|| panic!("no answer for {q}"));
            assert!(a.contains("journalctl") && a.contains("/var/crash"), "{q}: {a}");
        }
        assert!(answer("what is a kernel panic").unwrap().starts_with("A kernel panic is Linux stopping itself"));
    }

    #[test]
    fn everything_else_still_goes_to_the_model() {
        for q in ["why did chrome crash", "open ubuntu", "restart in 30 minutes", "what crashed on my pc today", "why did my pc restart by itself", "kernel power 41 blue screen", "how much memory is free", "open notepad"] {
            assert!(answer(q).is_none(), "{q} must not be answered here");
        }
    }

    #[test]
    fn a_long_paste_is_shown_short() {
        let s = shorten(&"x ".repeat(400));
        assert!(s.chars().count() < 300 && s.contains("800 characters pasted"), "{s}");
        assert_eq!(shorten("hello"), "hello");
    }

    fn inputs(prev_boot: &str) -> Inputs {
        Inputs { kernel: format!("{SEGV}\n{OOM}"), journal: SVC.to_string(), prev_boot: prev_boot.to_string(), reports: vec![APPORT.to_string()] }
    }

    #[test]
    fn app_history_is_narrowed_to_the_program_asked_about() {
        let (t, d) = report_from(false, Some("chrome"), &inputs(""));
        assert!(t.contains("chrome crashed once") && !t.contains("firefox") && !t.contains("nginx"), "{t}");
        assert_eq!(d["scope"], "apps");
        let (t, _) = report_from(false, Some("firefox"), &inputs(""));
        assert!(t.contains("killed firefox"), "{t}");
        let (t, _) = report_from(false, Some("gimp"), &inputs(""));
        assert!(t.contains("no record of gimp crashing"), "{t}");
        let (t, _) = report_from(false, None, &inputs(""));
        assert!(t.contains("I found") && t.contains("chrome") && t.contains("nginx") && t.contains("myapp"), "{t}");
    }

    #[test]
    fn pc_history_says_how_the_last_boot_ended() {
        let abrupt = "2026-12-13T22:40:01+0530 myhost kernel: something\n2026-12-13T22:41:07+0530 myhost systemd[1]: Started Daily apt";
        let (t, d) = report_from(true, None, &Inputs { prev_boot: abrupt.into(), ..Default::default() });
        assert!(t.contains("did not shut down normally") && !t.contains("myhost"), "{t}");
        assert_eq!(d["last_boot_ended_unexpectedly"], true);
        let clean = "2026-12-13T22:40:01+0530 myhost systemd[1]: Reached target Shutdown.\n2026-12-13T22:40:02+0530 myhost systemd-journald[3]: Journal stopped";
        let (t, d) = report_from(true, None, &Inputs { prev_boot: clean.into(), kernel: "kernel: [ 1.0] boot ok line".into(), ..Default::default() });
        assert!(!t.contains("did not shut down") && t.contains("no kernel panic"), "{t}");
        assert_eq!(d["last_boot_ended_unexpectedly"], false);
        let (t, _) = report_from(true, None, &Inputs { kernel: PANIC.into(), prev_boot: abrupt.into(), ..Default::default() });
        assert!(t.contains("did not shut down") && t.contains("kernel panic"), "{t}");
    }

    #[test]
    fn an_unreadable_journal_says_how_to_fix_it() {
        let (t, d) = report_from(true, None, &Inputs::default());
        assert!(t.contains("adm group") && d["journal_readable"] == false, "{t}");
    }

    #[test]
    fn journal_times_are_read() {
        assert!(stamp_of("2026-12-13T22:41:07+0530 host x").is_some());
        assert!(stamp_of("Dec 13 22:41:07 host x").is_none());
    }
}
