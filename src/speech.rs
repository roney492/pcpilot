//! Text from a speech recogniser, tidied for the parser. A recogniser writes "restart in ten minutes" or
//! "shut down at four thirty p m"; the parser and its guards expect digits ("restart in 10 minutes", "at 4:30 pm").
//! Voice text is replaced by the tidied text. Typed text is never changed: `when.rs` only reads the time from a tidied copy.

const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: [(&str, u32); 8] = [("twenty", 20), ("thirty", 30), ("forty", 40), ("fifty", 50), ("sixty", 60), ("seventy", 70), ("eighty", 80), ("ninety", 90)];
/// A number only counts as one when one of these sits next to it, so "open one note" and "kill the one" stay words.
const UNITS: [&str; 12] = ["minute", "minutes", "min", "mins", "hour", "hours", "second", "seconds", "percent", "am", "pm", "o'clock"];
const LEADS: [&str; 8] = ["at", "past", "to", "in", "by", "around", "for", "level"];

#[derive(Clone, Copy)]
enum Num {
    Value(u32),
    /// "oh five": a minute with a leading zero
    Padded(u32),
}

fn small(w: &str) -> Option<u32> {
    ONES.iter().position(|o| *o == w).map(|i| i as u32).or_else(|| TENS.iter().find(|(t, _)| *t == w).map(|(_, v)| *v))
}

fn is_number_word(w: &str) -> bool {
    small(w).is_some() || w == "oh"
}

/// "twenty three" is one number (23); "twenty three thirty" is two (23, 30); "four oh five" is 4 and 05.
fn parse_run(run: &[&str]) -> Vec<Num> {
    let mut out = vec![];
    let mut i = 0;
    while i < run.len() {
        let w = run[i];
        if w == "oh" {
            match run.get(i + 1).and_then(|n| small(n)).filter(|v| (1..10).contains(v)) {
                Some(v) => {
                    out.push(Num::Padded(v));
                    i += 2;
                }
                None => i += 1, // a stray "oh"
            }
            continue;
        }
        let v = small(w).unwrap_or(0);
        if v >= 20 && v % 10 == 0 {
            if let Some(o) = run.get(i + 1).and_then(|n| small(n)).filter(|o| (1..10).contains(o)) {
                out.push(Num::Value(v + o));
                i += 2;
                continue;
            }
        }
        out.push(Num::Value(v));
        i += 1;
    }
    out
}

fn render(nums: &[Num], clock: bool) -> String {
    match nums {
        [Num::Value(h), Num::Value(m)] if clock && *h <= 24 && *m <= 59 => format!("{h}:{m:02}"),
        [Num::Value(h), Num::Padded(m)] if clock && *h <= 24 => format!("{h}:{m:02}"),
        _ => nums.iter().map(|n| match n { Num::Value(v) => v.to_string(), Num::Padded(v) => format!("0{v}") }).collect::<Vec<_>>().join(" "),
    }
}

/// Lower-case text with spoken numbers as digits and "a m" / "a.m." as "am". Punctuation is dropped.
pub fn normalize_spoken(text: &str) -> String {
    let lowered = text.to_lowercase().replace('\u{2019}', "'");
    let mut words: Vec<String> = lowered
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'' || c == ':')))
        // "p.m." loses its dots; "1.5 hours" and "8.30pm" keep theirs, or they become 15 and 830
        .map(|w| if w.starts_with(|c: char| c.is_ascii_digit()) { w.replace("a.m", "am").replace("p.m", "pm") } else { w.replace('.', "") })
        .filter(|w| !w.is_empty())
        .collect();
    // "a m" and "p m" (and "a.m.", which lost its dots above) after a number
    let mut i = 1;
    while i < words.len() {
        let after_number = is_number_word(&words[i - 1]) || words[i - 1].chars().all(|c| c.is_ascii_digit() || c == ':');
        if after_number && (words[i] == "a" || words[i] == "p") && words.get(i + 1).is_some_and(|m| m == "m") {
            words[i] = format!("{}m", words[i]);
            words.remove(i + 1);
        }
        i += 1;
    }
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < words.len() {
        if !is_number_word(&words[i]) || words[i] == "oh" {
            out.push(words[i].clone());
            i += 1;
            continue;
        }
        let mut j = i;
        while j < words.len() && is_number_word(&words[j]) {
            j += 1;
        }
        let prev = out.last().map(String::as_str).unwrap_or("");
        let next = words.get(j).map(String::as_str).unwrap_or("");
        let in_context = UNITS.contains(&next) || LEADS.contains(&prev) || prev == "volume";
        if in_context {
            let run: Vec<&str> = words[i..j].iter().map(String::as_str).collect();
            let clock = prev == "at" || UNITS[9..].contains(&next); // "4:30" only for a time of day
            out.push(render(&parse_run(&run), clock));
        } else {
            out.extend(words[i..j].iter().cloned());
        }
        i = j;
    }
    // Recogniser slips with a known cure. "at 4m" and "at four m" (an "AM" that lost its A) are a time of day, never "4 minutes".
    // Which half of the day was said is unknown, so the letter is dropped and the confirm card shows the time that was understood.
    let mut tidy: Vec<String> = vec![];
    for w in out {
        let after_at = tidy.len() >= 1 && (tidy[tidy.len() - 1] == "at" || (tidy.len() >= 2 && tidy[tidy.len() - 2] == "at" && tidy[tidy.len() - 1].chars().all(|c| c.is_ascii_digit() || c == ':')));
        let lone_m = w == "m" && tidy.last().is_some_and(|p| p.chars().all(|c| c.is_ascii_digit() || c == ':'));
        let num_m = w.len() > 1 && w.ends_with('m') && w[..w.len() - 1].chars().all(|c| c.is_ascii_digit() || c == ':');
        if lone_m && after_at {
            continue;
        }
        if num_m && tidy.last().is_some_and(|p| p == "at") {
            tidy.push(w[..w.len() - 1].to_string());
            continue;
        }
        // "the sea drive" is the C drive
        if w == "drive" {
            if let Some(l) = tidy.last_mut() {
                match l.as_str() {
                    "sea" | "see" => *l = "c".into(),
                    "dee" => *l = "d".into(),
                    "eff" => *l = "f".into(),
                    _ => {}
                }
            }
        }
        tidy.push(w);
    }
    tidy.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_numbers_become_digits_where_they_mean_something() {
        for (said, want) in [
            ("restart in ten minutes", "restart in 10 minutes"),
            ("Restart in twenty minutes.", "restart in 20 minutes"),
            ("close discord in ten minutes", "close discord in 10 minutes"),
            ("shut down at four thirty p m", "shut down at 4:30 pm"),
            ("turn off the computer at eleven thirty pm", "turn off the computer at 11:30 pm"),
            ("shut down my pc at four am", "shut down my pc at 4 am"),
            ("Shut down my PC at 4 a.m.", "shut down my pc at 4 am"),
            ("shut down at 4:30 PM", "shut down at 4:30 pm"),
            ("at twenty three thirty", "at 23:30"),
            ("wake it at four oh five pm", "wake it at 4:05 pm"),
            ("set the volume to forty", "set the volume to 40"),
            ("set the volume to forty five", "set the volume to 45"),
            ("volume fifty", "volume 50"),
            ("sleep in an hour", "sleep in an hour"),
            ("shut down in 1.5 hours.", "shut down in 1.5 hours"), // not 15
            ("shut down at 8.30 p.m.", "shut down at 8.30 pm"),
            ("turn it off at seven", "turn it off at 7"),
        ] {
            assert_eq!(normalize_spoken(said), want, "{said}");
        }
    }

    #[test]
    fn number_words_without_a_time_or_unit_stay_words() {
        for said in ["open one note", "kill the one", "close one", "open windows eleven", "open two"] {
            assert_eq!(normalize_spoken(said), said, "{said}");
        }
    }

    #[test]
    fn a_lost_a_or_p_is_not_guessed() {
        // a recogniser sometimes writes "four M" for "four AM": the letter is gone, so leave the time as heard
        // and it is never read as "in 4 minutes"
        assert_eq!(normalize_spoken("shut down my pc at four M."), "shut down my pc at 4");
        assert_eq!(normalize_spoken("Shut down my pc at 4M"), "shut down my pc at 4");
        assert_eq!(normalize_spoken("shut down in 4m"), "shut down in 4m"); // "4m" after "in" is left alone
    }

    #[test]
    fn letter_homophones_before_drive() {
        assert_eq!(normalize_spoken("What is the sea drive usage?"), "what is the c drive usage");
        assert_eq!(normalize_spoken("how full is the dee drive"), "how full is the d drive");
        assert_eq!(normalize_spoken("the sea is wide"), "the sea is wide");
    }
}
