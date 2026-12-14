//! Times the sentence spells out. The small model misreads clocks ("17:45" came back as 19:45), so a time that is written
//! down is read here and the model's is only used for wording this does not know.
//! ponytail: English only and one time per sentence; anything else returns None and the model's answer stands.
use crate::actions::{When, resolve_when};
use chrono::{Datelike, Duration, NaiveDateTime};

const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// Lower-case words with number words as digits ("half past nine" is "half past 9"); clocks keep their ':' or '.'.
pub fn words(text: &str) -> Vec<String> {
    crate::speech::normalize_spoken(text).split(' ').filter(|w| !w.is_empty()).map(String::from).collect()
}

/// "10pm" is ("10", "pm"), "17:45" is ("17:45", ""), "pm" is ("", "pm").
fn split(w: &str) -> (&str, &str) {
    w.split_at(w.find(|c: char| !(c.is_ascii_digit() || c == ':' || c == '.')).unwrap_or(w.len()))
}

/// Minutes in one unit.
fn unit(w: &str) -> Option<f64> {
    Some(match w {
        "s" | "sec" | "secs" | "second" | "seconds" => 1.0 / 60.0,
        "m" | "min" | "mins" | "minute" | "minutes" => 1.0,
        "h" | "hr" | "hrs" | "hour" | "hours" => 60.0,
        "day" | "days" => 1440.0,
        "week" | "weeks" => 10_080.0,
        "month" | "months" => 43_200.0,
        "year" | "years" => 525_600.0,
        _ => return None,
    })
}

/// "in half an hour", "after 10 mins", "2 hours from now", "in an hour and a half", in minutes. `power`: the request is to power
/// the PC off, so "restart 10 min" is a delay without an "in"; in "open 60 minutes" it is a name.
fn delay(w: &[String], power: bool) -> Option<u32> {
    let at = |i: usize, back: usize| i.checked_sub(back).map_or("", |j| w[j].as_str());
    let next = |i: usize| w.get(i + 1).map_or("", String::as_str);
    let (mut total, mut marked) = (0.0, false);
    for i in 0..w.len() {
        let (num, suffix) = split(&w[i]);
        let (n, u, start) = if let (Ok(n), Some(u)) = (num.parse::<f64>(), unit(suffix)) {
            (n, u, i) // "30min"
        } else if let Some(u) = unit(&w[i]) {
            match (at(i, 2), at(i, 1)) {
                ("half", "a" | "an") => (0.5, u, i - 2),
                ("of", "a" | "an") if at(i, 3) == "quarter" => (0.25, u, i - 3),
                ("a", "half") if at(i, 3) == "and" => (at(i, 4).parse::<f64>().ok()? + 0.5, u, i - 4), // "2 and a half hours"
                ("of", _) => return None, // "a couple of hours"
                (_, "a" | "an" | "one") => (1.0, u, i - 1),
                (_, "half") => (0.5, u, i - 1),
                (_, n) => (n.parse::<f64>().ok()?, u, i - 1), // "a few hours", "every day": not a number, not ours to guess
            }
        } else {
            continue;
        };
        if matches!(at(start, 1), "for" | "at" | "last" | "past") || matches!(next(i), "past" | "to" | "before" | "after" | "ago") {
            return None; // "sleep for 2 hours", "5 minutes past 6"
        }
        let half = next(i) == "and" && w.get(i + 2).is_some_and(|x| x == "a") && w.get(i + 3).is_some_and(|x| x == "half");
        total += (n + if half { 0.5 } else { 0.0 }) * u;
        marked |= power || matches!(next(i), "from" | "later") || (1..=4).any(|b| matches!(at(start, b), "in" | "after" | "within"));
    }
    (marked && total > 0.0).then(|| total.ceil().max(1.0) as u32)
}

/// "at 17:45", "10pm", "half past nine tonight", "noon": (hour, minute, whether am or pm is known).
fn clock(w: &[String], power: bool) -> Option<(u32, u32, bool)> {
    let has = |l: &[&str]| w.iter().any(|x| l.contains(&x.as_str()));
    let at = |i: usize, back: usize| i.checked_sub(back).map_or("", |j| w[j].as_str());
    let mut found: Option<(u32, u32, bool)> = None;
    for i in 0..w.len() {
        let (num, suffix) = split(&w[i]);
        let next = w.get(i + 1).map_or("", String::as_str);
        let t = match w[i].as_str() {
            "noon" | "midday" => (12, 0, true),
            "midnight" => (0, 0, true),
            _ if num.is_empty() || !matches!(suffix, "" | "am" | "pm") || matches!(next, "noon" | "midnight" | "percent") => continue,
            _ => {
                let half = if suffix.is_empty() { next } else { suffix };
                let half = matches!(half, "am" | "pm").then_some(half == "pm");
                let lead = at(i, 1) == "at" || (at(i, 2) == "at" && matches!(at(i, 1), "around" | "about"));
                let offset = match (at(i, 2), at(i, 1)) {
                    ("half", "past") => Some(30),
                    ("quarter", "past") => Some(15),
                    ("quarter", "to") => Some(-15),
                    (_, "past") => return None, // "10 past 6"
                    _ => None,
                };
                if matches!(next, "to" | "past") {
                    return None; // "at 10 to 6"
                }
                let (h, m): (u32, u32) = match num.split_once([':', '.']) {
                    Some((h, m)) if m.len() == 2 && (half.is_some() || lead || power) => (h.parse().ok()?, m.parse().ok()?),
                    None if num.len() == 4 && lead => (num[..2].parse().ok()?, num[2..].parse().ok()?), // "at 0630"
                    None if num.len() <= 2 && (half.is_some() || lead || offset.is_some() || next == "o'clock") => (num.parse().ok()?, 0),
                    _ => continue,
                };
                if h > 23 || m > 59 {
                    return None;
                }
                let half = half.or_else(|| {
                    Some(if has(&["morning"]) {
                        false
                    } else if has(&["afternoon"]) {
                        true
                    } else if has(&["evening", "tonight", "night"]) {
                        (5..12).contains(&h) // "12 tonight" and "2 at night" are after midnight
                    } else {
                        return None;
                    })
                });
                let h24 = match half {
                    Some(pm) if (1..=12).contains(&h) => h % 12 + if pm { 12 } else { 0 },
                    _ => h,
                };
                let mins = (h24 as i32 * 60 + m as i32 + offset.unwrap_or(0)).rem_euclid(1440) as u32;
                (mins / 60, mins % 60, half.is_some() || h > 12 || num.starts_with('0'))
            }
        };
        if found.is_some_and(|f| f != t) {
            return None; // two times: which one is meant is the model's call
        }
        found = Some(t);
    }
    found
}

/// The time written in the sentence, if it has exactly one. `model` settles a bare "at 9": its am or pm is kept when the hour agrees.
pub fn stated(w: &[String], power: bool, model: &When) -> Option<When> {
    if let Some(n) = delay(w, power) {
        return clock(w, power).is_none().then_some(When { at: None, in_minutes: Some(n) });
    }
    if w.iter().any(|x| unit(x).is_some()) {
        return None; // a length of time this could not read, beside the clock
    }
    let (h, m, sure) = clock(w, power)?;
    let agrees = model.at.as_deref().and_then(|a| a.split_once(':')).is_some_and(|(mh, mm)| mh.parse::<u32>().is_ok_and(|x| x % 12 == h % 12) && mm.parse() == Ok(m));
    if !sure && agrees {
        return Some(model.clone());
    }
    Some(When { at: Some(format!("{h:02}:{m:02}")), in_minutes: None })
}

/// The sentence asks for more than one go within 24 hours: "every day", "in 3 days", "on friday", "tomorrow" with no hour.
pub fn out_of_reach(w: &[String], power: bool, when: &When, now: NaiveDateTime) -> bool {
    if when.in_minutes.is_some_and(|n| n > 1440) {
        return true;
    }
    let firm = power || *when != When::default(); // "open daily mail" is a name, "shut down daily" is not
    let mut day = None;
    for (i, x) in w.iter().enumerate() {
        let x = x.as_str();
        let prev = i.checked_sub(1).map_or("", |j| w[j].as_str());
        let next = w.get(i + 1).map_or("", String::as_str);
        let weekday = DAYS.iter().position(|d| *d == x);
        let span = weekday.is_some() || unit(x).is_some() || matches!(x, "morning" | "evening" | "night" | "weekday" | "weekend");
        let ordinal = matches!(split(x), (n, "st" | "nd" | "rd" | "th") if !n.is_empty());
        if (span && matches!(prev, "every" | "each"))
            || (matches!(prev, "next") && (weekday.is_some() || matches!(x, "week" | "weekend" | "month" | "year")))
            || (firm && matches!(x, "daily" | "nightly" | "hourly" | "weekly" | "weekdays" | "weekends" | "weekend"))
            || (firm && ordinal && matches!(prev, "on" | "the"))
            || (firm && MONTHS.contains(&x) && matches!(prev, "on" | "in"))
        {
            return true;
        }
        let ahead = match x {
            "tomorrow" | "tmrw" | "tomorow" | "tommorow" | "tommorrow" => 1 + (prev == "after" && w[..i].iter().any(|d| d == "day")) as i64,
            _ if weekday.is_some() && (power || matches!(prev, "on" | "this" | "by") || matches!(next, "at" | "morning" | "afternoon" | "evening" | "night")) => {
                (weekday.unwrap_or(0) as i64 - now.weekday().num_days_from_monday() as i64).rem_euclid(7)
            }
            _ => continue,
        };
        day = Some(now.date() + Duration::days(ahead));
    }
    day.is_some() && resolve_when(now, when).map(|t| t.date()) != day
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn at(s: &str) -> When {
        When { at: Some(s.into()), in_minutes: None }
    }

    #[test]
    fn written_times_are_read_as_written() {
        let none = When::default();
        for (t, want) in [
            ("shut down at 17:45", "17:45"), ("restart at midnight", "00:00"), ("shut down at 12:30am", "00:30"), ("shut down at 12pm", "12:00"), ("shut down at 12am", "00:00"),
            ("shut down at 12 noon", "12:00"), ("shut down at 8.30pm", "20:30"), ("shut down at 0630", "06:30"), ("shut down 10pm", "22:00"), ("shut down at 10 p.m.", "22:00"), ("pls shut down @ 10PM!", "22:00"),
            ("shut down at half past nine tonight", "21:30"), ("shut down at a quarter to six in the evening", "17:45"), ("shut down at quarter past 5 pm", "17:15"), ("shut down at five thirty pm", "17:30"),
            ("tomorrow morning at 8 shut down", "08:00"), ("shut down tonight at 12", "00:00"), ("shut down at 2 at night", "02:00"), ("shut down at 11 at night", "23:00"), ("shut down at 9 o'clock", "09:00"), ("shut down at 4:30", "04:30"),
        ] {
            assert_eq!(stated(&words(t), true, &none), Some(at(want)), "{t}");
        }
        for (t, want) in [
            ("shut down in half an hour", 30), ("restart in an hour and a half", 90), ("shut down in two hours", 120), ("shut down in 1.5 hours", 90), ("shut down in 2 and a half hours", 150), ("restart 10 min", 10),
            ("restart in 45mins", 45), ("shut down in 2h", 120), ("restart an hour from now", 60), ("shut down in 2 hours and 15 minutes", 135), ("shut down in a quarter of an hour", 15), ("shut down in 30 seconds", 1), ("restart my pc in the next 30 min", 30), ("restart in 3 days", 4320),
        ] {
            assert_eq!(stated(&words(t), true, &none), Some(When { at: None, in_minutes: Some(want) }), "{t}");
        }
        // a bare hour: the model's am or pm stands if it is the same hour, and the written hour wins if it is not
        assert_eq!(stated(&words("shut down at 9"), true, &at("21:00")), Some(at("21:00")));
        assert_eq!(stated(&words("shut down at 9"), true, &at("19:00")), Some(at("09:00")));
        // not a time, two times, or wording this does not know: the model's answer stands
        for t in ["shut down", "open 60 minutes", "volume around 20", "sleep for 2 hours", "shut down in a couple of hours", "shut down in a few minutes", "shut down at 10 to 6", "shut down at 5 minutes past 6", "move it from 4am to 5am", "open 7-zip", "reinicia en diez minutos"] {
            assert_eq!(stated(&words(t), false, &none), None, "{t}");
        }
    }

    #[test]
    fn what_24_hours_cannot_reach_is_noticed() {
        let now = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap().and_hms_opt(15, 0, 0).unwrap(); // a Monday
        for (t, when) in [
            ("restart in 48 hours", When { at: None, in_minutes: Some(2880) }), ("shut down on friday at 6pm", at("18:00")), ("shut down friday", When::default()), ("shut down next week", When::default()), ("shut down every day at 11pm", at("23:00")),
            ("restart every night at 2am", at("02:00")), ("shut down the day after tomorrow at 9am", at("09:00")), ("shut down tomorrow at 10pm", at("22:00")), ("shut down tomorrow", When::default()), ("shut down on the 20th at 5pm", at("17:00")), ("shut down daily", When::default()),
        ] {
            assert!(out_of_reach(&words(t), true, &when, now), "{t}");
        }
        for (t, when) in [("shut down tomorrow at 8am", at("08:00")), ("shut down on tuesday at 9am", at("09:00")), ("shut down monday at 6pm", at("18:00")), ("shut down tonight at 10", at("22:00")), ("shut down in 24 hours", When { at: None, in_minutes: Some(1440) })] {
            assert!(!out_of_reach(&words(t), true, &when, now), "{t}");
        }
        for t in ["open daily mail", "open black friday deals", "open monday", "close every chrome window"] {
            assert!(!out_of_reach(&words(t), false, &When::default(), now), "{t}");
        }
    }
}
