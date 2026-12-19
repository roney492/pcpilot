//! Every user-visible string is shaped here: sentence case, natural times, durations in words.
use jiff::civil::{DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};

pub fn capitalise_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn strip_trailing_punct(s: &str) -> &str {
    s.trim_end_matches(|c: char| ".,!?;:…".contains(c) || c.is_whitespace())
}

/// Sidebar title from a first message: capitalised, no trailing punctuation, about 28 characters.
pub fn title_from_message(msg: &str) -> String {
    let flat = msg.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = capitalise_first(strip_trailing_punct(&flat));
    const MAX: usize = 28;
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= MAX {
        return if t.is_empty() { "New chat".into() } else { t };
    }
    let head: String = chars[..MAX].iter().collect();
    let cut = if chars[MAX] == ' ' {
        head
    } else {
        match head.rfind(' ') {
            Some(i) if i > 8 => head[..i].to_string(),
            _ => head,
        }
    };
    format!("{}…", strip_trailing_punct(&cut))
}

fn plural(n: i64, one: &str) -> String {
    if n == 1 { format!("{n} {one}") } else { format!("{n} {one}s") }
}

/// "30 minutes", "1 hour 30 minutes", "2 days 3 hours": the words without "in" or "ago".
pub fn span_words(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 60 {
        return "a few seconds".into();
    }
    let mins = (secs + 30) / 60;
    let (d, h, m) = (mins / 1440, (mins % 1440) / 60, mins % 60);
    let join = |a: i64, au: &str, b: i64, bu: &str| {
        if b == 0 { plural(a, au) } else { format!("{} {}", plural(a, au), plural(b, bu)) }
    };
    if d > 0 {
        join(d, "day", h, "hour")
    } else if h > 0 {
        join(h, "hour", m, "minute")
    } else {
        plural(m, "minute")
    }
}

/// "in 30 minutes", "in 6 hours 20 minutes", "in about a day".
pub fn humanize_duration(secs: i64) -> String {
    if secs < 60 {
        return "in a few seconds".into();
    }
    let days = (secs + 30) / 86_400;
    if days >= 1 {
        return if days == 1 { "in about a day".into() } else { format!("in about {days} days") };
    }
    format!("in {}", span_words(secs))
}

pub fn ago_words(secs: i64) -> String {
    if secs < 60 { "a few seconds ago".into() } else { format!("{} ago", span_words(secs)) }
}

/// Plain 12-hour clock, also the fallback when Windows cannot format.
pub fn plain_time(t: Time) -> String {
    let (h, m) = (t.hour(), t.minute());
    format!("{}:{:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, m, if h < 12 { "am" } else { "pm" })
}

/// The clock as GNOME shows it: 24-hour when the desktop says so.
#[cfg(target_os = "linux")]
pub fn fmt_time(t: Time) -> String {
    static H24: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *H24.get_or_init(|| crate::linux::gsetting("clock-format").is_some_and(|v| v == "24h")) { t.strftime("%H:%M").to_string() } else { plain_time(t) }
}

/// The clock in the user's Windows regional format ("4:00 am" or "04:00").
#[cfg(windows)]
pub fn fmt_time(t: Time) -> String {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
    use windows::core::PCWSTR;
    let st = SYSTEMTIME { wYear: 2000, wMonth: 1, wDay: 1, wHour: t.hour() as u16, wMinute: t.minute() as u16, ..Default::default() };
    let mut buf = [0u16; 64];
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&st), PCWSTR::null(), Some(&mut buf)) };
    if n > 1 { String::from_utf16_lossy(&buf[..n as usize - 1]) } else { plain_time(t) }
}

/// "Today at 9:30 pm", "Tomorrow at 4:00 am", "Monday 14 Dec at 4:00 am".
pub fn when_phrase_with(now: DateTime, at: DateTime, clock: impl Fn(Time) -> String) -> String {
    let days = (at.date() - now.date()).get_days();
    let day = match days {
        0 => "Today".to_string(),
        1 => "Tomorrow".to_string(),
        _ => at.strftime("%A %-d %b").to_string(),
    };
    format!("{day} at {}", clock(at.time()))
}

pub fn when_phrase(now: DateTime, at: DateTime) -> String {
    when_phrase_with(now, at, fmt_time)
}

/// Mid-sentence form: "today at 4:00 am" or "on Saturday 12 Dec at 8:45 am".
pub fn inline_when(s: &str) -> String {
    let m = mid_sentence(s);
    if m == s { format!("on {s}") } else { m }
}

/// "Tomorrow at 4:00 am" becomes "tomorrow at 4:00 am" inside a sentence; dates keep their capitals.
pub fn mid_sentence(s: &str) -> String {
    if s.starts_with("Today") || s.starts_with("Tomorrow") { s[..1].to_lowercase() + &s[1..] } else { s.to_string() }
}

/// Text the model wrote, made safe to show: no control characters, capitalised, ends with a full stop.
pub fn sanitize_say(s: &str) -> String {
    let clean: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() {
        return String::new();
    }
    const MAX: usize = 200;
    let mut t = clean;
    if t.chars().count() > MAX {
        let head: String = t.chars().take(MAX).collect();
        t = head.rfind(' ').map_or(head.clone(), |i| head[..i].to_string());
        t = strip_trailing_punct(&t).to_string();
    }
    let mut out = capitalise_first(&t);
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

/// How a typed message is shown in its bubble: first letter capitalised, and the obvious standalone words
/// "pc", "i", "i'm" (and "i'd", "i'll", "i've") fixed. Display only; the stored text and the model input stay as typed.
pub fn display_user_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        out.push_str(match word.as_str() {
            "pc" => "PC",
            "i" => "I",
            "i'm" => "I'm",
            "i'd" => "I'd",
            "i'll" => "I'll",
            "i've" => "I've",
            w => w,
        });
        word.clear();
    };
    for c in s.chars() {
        if c.is_alphanumeric() || c == '\'' {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    capitalise_first(&out)
}

/// The confirm card as one line of text (CLI and JSON): every sentence ends with punctuation and they are joined with a space.
pub fn confirm_line(title: &str, detail: &str) -> String {
    let mut parts = vec![title.trim().to_string()];
    for l in detail.lines().map(str::trim).filter(|l| !l.is_empty()) {
        parts.push(if l.ends_with(['.', '?', '!']) { l.to_string() } else { format!("{l}.") });
    }
    parts.join(" ")
}
pub fn greeting(hour: u32) -> &'static str {
    match hour {
        5..=11 => "Good morning.",
        12..=17 => "Good afternoon.",
        _ => "Good evening.",
    }
}

/// Sizes the way Windows shows them: "GB" and "MB" are really GiB and MiB (1024 steps), so the numbers
/// match Explorer, Task Manager and Settings. `always_decimal`: one decimal even at 10 GB or more (memory);
/// disks use whole numbers from 10.
pub fn fmt_gb(bytes: u64, always_decimal: bool) -> String {
    let gb = bytes as f64 / (1u64 << 30) as f64;
    if gb < 0.9995 {
        format!("{} MB", (bytes as f64 / (1u64 << 20) as f64).round() as u64)
    } else if gb < 10.0 || always_decimal {
        format!("{gb:.1} GB")
    } else {
        format!("{} GB", gb.round() as u64)
    }
}
pub fn pct(part: u64, whole: u64) -> u64 {
    if whole == 0 { 0 } else { ((part as f64 / whole as f64) * 100.0).round() as u64 }
}

/// What the user may mean when a command word is garbled: "Retsrat my pc" is "Restart my pc". The small model reads misspelt
/// ordinary words well but not a mangled command word, and a request it cannot read is worse than one read a little too
/// freely (every power request still asks first). Only the first four words are looked at. A word is changed when it is the
/// same letters in another order (at most two swaps), or one letter off and six or more letters long. Real words that sit
/// near a command word are left alone.
pub fn fix_typos(text: &str) -> String {
    text.split(' ').enumerate().map(|(i, tok)| if i < 4 { fix_word(tok) } else { tok.to_string() }).collect::<Vec<_>>().join(" ")
}

fn fix_word(tok: &str) -> String {
    const WORDS: [&str; 8] = ["restart", "reboot", "shutdown", "sleep", "cancel", "volume", "close", "open"];
    const KEEP: [&str; 24] = [
        "restarts", "restarted", "restore", "restored", "restate", "reboots", "rebooted", "shutdowns", "sleeps", "sleepy", "sleeve", "sleeves", "slept", "cancer", "cancels", "cancelled",
        "canceled", "volumes", "closed", "closes", "closer", "closet", "opens", "opened",
    ];
    let start = tok.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(tok.len());
    let end = tok.rfind(|c: char| c.is_ascii_alphabetic()).map_or(start, |i| i + 1);
    let core = &tok[start..end];
    let low = core.to_ascii_lowercase();
    if core.len() < 4 || !core.bytes().all(|b| b.is_ascii_alphabetic()) || WORDS.contains(&low.as_str()) || KEEP.contains(&low.as_str()) {
        return tok.to_string();
    }
    let sorted = |s: &str| {
        let mut v = s.as_bytes().to_vec();
        v.sort_unstable();
        v
    };
    let Some(word) = WORDS.iter().find(|w| {
        let d = edit_distance(low.as_bytes(), w.as_bytes());
        (d <= 2 && sorted(&low) == sorted(w)) || (d == 1 && low.len() >= 6)
    }) else {
        return tok.to_string();
    };
    let fixed = if core.starts_with(|c: char| c.is_uppercase()) { capitalise_first(word) } else { word.to_string() };
    format!("{}{}{}", &tok[..start], fixed, &tok[end..])
}

/// Letters to insert, delete or change, with two neighbours swapped counting as one.
pub fn edit_distance(a: &[u8], b: &[u8]) -> usize {
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=b.len() {
        d[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + (a[i - 1] != b[j - 1]) as usize);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

/// "today at 9:30 AM", "yesterday at ...", "on Tuesday 10 Dec at ...": when something happened, for crash answers.
pub fn when_words(t: Timestamp) -> String {
    let (now, at) = (ZonedDateTime::now().datetime(), t.to_zoned_datetime(TimeZone::system()).datetime());
    let clock = fmt_time(at.time());
    match (now.date() - at.date()).get_days() {
        0 => format!("today at {clock}"),
        1 => format!("yesterday at {clock}"),
        _ => format!("on {} at {clock}", at.strftime("%A %-d %b")),
    }
}

/// "2026-12-14T10:15:30+05:30": the local time, for the `--json` output.
pub fn local_iso(t: Timestamp) -> String {
    t.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

/// "once", "twice", "5 times".
pub fn times(n: usize) -> String {
    match n {
        1 => "once".into(),
        2 => "twice".into(),
        n => format!("{n} times"),
    }
}

/// "a", "a and b", "a, b and c".
pub fn list_words(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        k => format!("{} and {}", items[..k - 1].join(", "), items[k - 1]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbled_command_words_are_fixed_and_real_words_are_not() {
        for (typed, want) in [
            ("Retsrat my in next 30 min", "Restart my in next 30 min"),
            ("rebbot my pc in 30 minutes", "reboot my pc in 30 minutes"),
            ("Shutdwon my PC in 30 imn", "Shutdown my PC in 30 imn"),
            ("please slepe in an hour", "please sleep in an hour"),
            ("restrat, please", "restart, please"),
            ("canecl that", "cancel that"),
            ("opne notepad", "open notepad"),
        ] {
            assert_eq!(fix_typos(typed), want, "{typed}");
        }
        // already right, other inflections, and ordinary words near a command word: untouched
        for same in ["restart in 30 minutes", "why did my pc restarted by itself", "restore my volume", "restate that", "I am sleepy", "what is cancer", "the shop closed", "open youtube.com", "set volume to 40", "what's using so much memory", "chrome keeps crashing"] {
            assert_eq!(fix_typos(same), same, "{same}");
        }
        // only the first four words are looked at: a word later in the sentence stays as typed
        assert_eq!(fix_typos("my laptop is slow so please retsrat"), "my laptop is slow so please retsrat");
    }


    fn dt(d: u32, h: u32, m: u32) -> DateTime {
        jiff::civil::date(2026, 12, d as i8).at(h as i8, m as i8, 0, 0)
    }

    #[test]
    fn capitalise() {
        assert_eq!(capitalise_first("hello pc"), "Hello pc");
        assert_eq!(capitalise_first(""), "");
        assert_eq!(capitalise_first("Éa"), "Éa");
    }

    #[test]
    fn titles() {
        assert_eq!(title_from_message("shut down my pc at 4am!!"), "Shut down my pc at 4am");
        assert_eq!(title_from_message("  open   spotify. "), "Open spotify");
        assert_eq!(title_from_message("shut down my pc at 4am and also restart later"), "Shut down my pc at 4am and…");
        assert_eq!(title_from_message("!!!"), "New chat");
        assert!(title_from_message(&"x".repeat(80)).chars().count() <= 29);
    }

    #[test]
    fn durations() {
        assert_eq!(humanize_duration(0), "in a few seconds");
        assert_eq!(humanize_duration(45), "in a few seconds");
        assert_eq!(humanize_duration(60), "in 1 minute");
        assert_eq!(humanize_duration(30 * 60), "in 30 minutes");
        assert_eq!(humanize_duration(90 * 60), "in 1 hour 30 minutes");
        assert_eq!(humanize_duration(6 * 3600 + 20 * 60), "in 6 hours 20 minutes");
        assert_eq!(humanize_duration(6 * 3600 + 19 * 60 + 40), "in 6 hours 20 minutes");
        assert_eq!(humanize_duration(2 * 3600), "in 2 hours");
        assert_eq!(humanize_duration(26 * 3600), "in about a day");
        assert_eq!(span_words(2 * 86_400 + 3 * 3600 + 10 * 60), "2 days 3 hours");
        assert_eq!(ago_words(17 * 3600 + 31 * 60), "17 hours 31 minutes ago");
        assert!(!humanize_duration(61).contains("in 0"));
    }

    #[test]
    fn day_words_around_midnight() {
        // 23:50 now, 00:30 target is tomorrow; 00:10 now, 04:00 target is still today.
        assert_eq!(when_phrase_with(dt(13, 23, 50), dt(14, 0, 30), plain_time), "Tomorrow at 12:30 am");
        assert_eq!(when_phrase_with(dt(14, 0, 10), dt(14, 4, 0), plain_time), "Today at 4:00 am");
        assert_eq!(when_phrase_with(dt(13, 21, 40), dt(13, 21, 30), plain_time), "Today at 9:30 pm");
        assert_eq!(when_phrase_with(dt(13, 21, 40), dt(15, 4, 0), plain_time), "Tuesday 15 Dec at 4:00 am");
        assert_eq!(inline_when("Today at 4:00 am"), "today at 4:00 am");
        assert_eq!(inline_when("Saturday 12 Dec at 8:45 am"), "on Saturday 12 Dec at 8:45 am");
    }

    #[test]
    fn say_is_sanitised() {
        assert_eq!(sanitize_say("  sorry\tI can't\ndo that  "), "Sorry I can't do that.");
        assert_eq!(sanitize_say("Done!"), "Done!");
        assert_eq!(sanitize_say("\u{0}\u{7}"), "");
        let long = sanitize_say(&"word ".repeat(100));
        assert!(long.chars().count() <= 201 && long.ends_with('.'));
    }

    #[test]
    fn greetings_and_sizes() {
        assert_eq!(greeting(8), "Good morning.");
        assert_eq!(greeting(13), "Good afternoon.");
        assert_eq!(greeting(23), "Good evening.");
        const GIB: u64 = 1 << 30;
        assert_eq!(fmt_gb(GIB * 9 + GIB * 4 / 10, false), "9.4 GB");
        assert_eq!(fmt_gb(31 * GIB + GIB / 5, false), "31 GB");
        assert_eq!(fmt_gb(476 * GIB, false), "476 GB"); // what Explorer shows for a 511 000 000 000-byte disk
        assert_eq!(fmt_gb(511_000_000_000, false), "476 GB");
        assert_eq!(fmt_gb(16_428_000_000, true), "15.3 GB"); // 15.3 in Task Manager, not 16.4
        assert_eq!(fmt_gb(250 * (1 << 20), false), "250 MB");
        assert_eq!(fmt_gb(1023 * (1 << 20) + (1 << 19), false), "1.0 GB"); // never "1024 MB"
        assert_eq!(pct(61, 100), 61);
    }

    #[test]
    fn user_text_is_tidied_for_display_only() {
        assert_eq!(display_user_text("shut down my pc at 4am"), "Shut down my PC at 4am");
        assert_eq!(display_user_text("i'm going out, i think my pc is fine"), "I'm going out, I think my PC is fine");
        assert_eq!(display_user_text("open pcpilot"), "Open pcpilot"); // whole words only
        assert_eq!(display_user_text("pc"), "PC");
        assert_eq!(display_user_text("set volume to 40"), "Set volume to 40");
        assert_eq!(display_user_text("tell me about pcs and i/o"), "Tell me about pcs and I/o");
        assert_eq!(display_user_text(""), "");
    }

    #[test]
    fn confirm_line_has_full_stops_and_spaces() {
        let l = confirm_line("Restart this PC?", "Today at 04:17 · in 30 minutes\nThis replaces the shutdown planned for today at 04:00.");
        assert_eq!(l, "Restart this PC? Today at 04:17 · in 30 minutes. This replaces the shutdown planned for today at 04:00.");
        assert_eq!(confirm_line("Open Notepad?", "This opens an app that is already installed."), "Open Notepad? This opens an app that is already installed.");
        assert_eq!(confirm_line("Check the memory?", ""), "Check the memory?");
    }

    #[test]
    fn plain_clock() {
        assert_eq!(plain_time(Time::constant(0, 5, 0, 0)), "12:05 am");
        assert_eq!(plain_time(Time::constant(16, 0, 0, 0)), "4:00 pm");
    }
}
