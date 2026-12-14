//! Due dates for to-dos: reading what people type ("tomorrow 9am",
//! "fri 17:00", "in 2h") and showing a date back in a short, friendly way.
//!
//! Times are local wall-clock times (`NaiveDateTime`): "5pm" means 5pm where
//! the user is. `now` is always passed in, so everything here is testable.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Weekday};

/// The time a date gets when none is typed ("tomorrow" = tomorrow 09:00).
pub const DEFAULT_TIME: (u32, u32) = (9, 0);
/// "today" with no time means the end of the working day.
pub const TODAY_DEFAULT_TIME: (u32, u32) = (17, 0);

/// Read a due date. Accepts, in any case:
///
/// - `today`, `tomorrow`, `tonight` (20:00), optionally with a time
/// - a weekday (`mon` or `monday`): the next one after today
/// - `2026-12-20`, optionally with a time
/// - a time alone (`17:00`, `5pm`, `5:30pm`): today, or tomorrow if it has passed
/// - `in 30m`, `in 2h`, `in 3d`, `in 1 hour`, `in 45 minutes`
///
/// Returns `None` when it can't make sense of the text.
pub fn parse_due(input: &str, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let text = input.trim().to_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    match words.as_slice() {
        [] => None,
        ["in", rest @ ..] => parse_in(&rest.join(" "), now),
        [day] => {
            if let Some(time) = parse_time(day) {
                let today = now.date().and_time(time);
                return Some(if today > now {
                    today
                } else {
                    today + Duration::days(1)
                });
            }
            let (date, default) = parse_day(day, now)?;
            Some(date.and_time(hm(default)))
        }
        [day, time @ ..] => {
            let (date, _) = parse_day(day, now)?;
            let time = parse_time(&time.join(""))?;
            Some(date.and_time(time))
        }
    }
}

/// Show a due date short: "today 17:00", "tomorrow 09:00", "Fri 09:00" within
/// the next week, else "2026-12-20 09:00". A date in the past says so.
pub fn format_due(due: NaiveDateTime, now: NaiveDateTime) -> String {
    let time = due.format("%H:%M");
    let days = (due.date() - now.date()).num_days();
    match days {
        0 => format!("today {time}"),
        1 => format!("tomorrow {time}"),
        -1 => format!("yesterday {time}"),
        2..=6 => format!("{} {time}", due.format("%a")),
        _ => format!("{} {time}", due.format("%Y-%m-%d")),
    }
}

fn hm((h, m): (u32, u32)) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).expect("valid default time")
}

/// A day word and the time it gets when none is typed.
fn parse_day(word: &str, now: NaiveDateTime) -> Option<(NaiveDate, (u32, u32))> {
    let today = now.date();
    match word {
        "today" => return Some((today, TODAY_DEFAULT_TIME)),
        "tonight" => return Some((today, (20, 0))),
        "tomorrow" | "tmr" | "tmrw" => return Some((today + Duration::days(1), DEFAULT_TIME)),
        _ => {}
    }
    if let Ok(date) = NaiveDate::parse_from_str(word, "%Y-%m-%d") {
        return Some((date, DEFAULT_TIME));
    }
    let weekday = parse_weekday(word)?;
    let ahead = (7 + weekday.num_days_from_monday() as i64
        - today.weekday().num_days_from_monday() as i64)
        % 7;
    let ahead = if ahead == 0 { 7 } else { ahead };
    Some((today + Duration::days(ahead), DEFAULT_TIME))
}

fn parse_weekday(word: &str) -> Option<Weekday> {
    let days = [
        ("mon", Weekday::Mon),
        ("tue", Weekday::Tue),
        ("wed", Weekday::Wed),
        ("thu", Weekday::Thu),
        ("fri", Weekday::Fri),
        ("sat", Weekday::Sat),
        ("sun", Weekday::Sun),
    ];
    let full = |short: &str| match short {
        "mon" => "monday",
        "tue" => "tuesday",
        "wed" => "wednesday",
        "thu" => "thursday",
        "fri" => "friday",
        "sat" => "saturday",
        _ => "sunday",
    };
    days.iter()
        .find(|(short, _)| word.len() >= 3 && full(short).starts_with(word))
        .map(|(_, d)| *d)
}

/// "17:00", "9:05", "5pm", "5:30pm", "12am".
fn parse_time(word: &str) -> Option<NaiveTime> {
    let (digits, pm) = if let Some(d) = word.strip_suffix("pm") {
        (d, Some(true))
    } else if let Some(d) = word.strip_suffix("am") {
        (d, Some(false))
    } else {
        (word, None)
    };
    let (h, m) = match digits.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None if pm.is_some() => (digits.parse::<u32>().ok()?, 0),
        None => return None, // a bare number is too vague
    };
    let h = match pm {
        Some(_) if !(1..=12).contains(&h) => return None,
        Some(true) => h % 12 + 12,
        Some(false) => h % 12,
        None => h,
    };
    NaiveTime::from_hms_opt(h, m, 0)
}

/// "30m", "2h", "3d", "1 hour", "45 minutes", "2 days".
fn parse_in(rest: &str, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let rest = rest.replace(' ', "");
    let split = rest.find(|c: char| !c.is_ascii_digit())?;
    let (n, unit) = rest.split_at(split);
    let n: i64 = n.parse().ok()?;
    let step = match unit {
        "m" | "min" | "mins" | "minute" | "minutes" => Duration::minutes(n),
        "h" | "hr" | "hrs" | "hour" | "hours" => Duration::hours(n),
        "d" | "day" | "days" => Duration::days(n),
        "w" | "week" | "weeks" => Duration::weeks(n),
        _ => return None,
    };
    now.checked_add_signed(step)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Monday 2026-12-14, 10:30.
    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 14)
            .unwrap()
            .and_hms_opt(10, 30, 0)
            .unwrap()
    }

    fn at(d: u32, h: u32, m: u32) -> Option<NaiveDateTime> {
        NaiveDate::from_ymd_opt(2026, 12, d).and_then(|d| d.and_hms_opt(h, m, 0))
    }

    #[test]
    fn reads_days_and_times() {
        let n = now();
        assert_eq!(parse_due("today", n), at(14, 17, 0));
        assert_eq!(parse_due("Tomorrow", n), at(15, 9, 0));
        assert_eq!(parse_due("tomorrow 5pm", n), at(15, 17, 0));
        assert_eq!(parse_due("tomorrow 5:30 pm", n), at(15, 17, 30));
        assert_eq!(parse_due("tonight", n), at(14, 20, 0));
        assert_eq!(parse_due("fri 17:00", n), at(18, 17, 0));
        assert_eq!(parse_due("friday", n), at(18, 9, 0));
        // next Monday, not today
        assert_eq!(parse_due("mon", n), at(21, 9, 0));
        assert_eq!(parse_due("2026-12-20 14:15", n), at(20, 14, 15));
        assert_eq!(parse_due("2026-12-20", n), at(20, 9, 0));
    }

    #[test]
    fn a_time_alone_is_the_next_one() {
        let n = now();
        assert_eq!(parse_due("17:00", n), at(14, 17, 0));
        assert_eq!(parse_due("9am", n), at(15, 9, 0)); // 9am has passed
        assert_eq!(parse_due("12am", n), at(15, 0, 0));
        assert_eq!(parse_due("12pm", n), at(14, 12, 0));
    }

    #[test]
    fn reads_in_amounts() {
        let n = now();
        assert_eq!(parse_due("in 30m", n), at(14, 11, 0));
        assert_eq!(parse_due("in 2 hours", n), at(14, 12, 30));
        assert_eq!(parse_due("in 1d", n), at(15, 10, 30));
        assert_eq!(parse_due("in 1 week", n), at(21, 10, 30));
    }

    #[test]
    fn rejects_nonsense() {
        let n = now();
        for bad in [
            "",
            "soon",
            "17",
            "25:00",
            "13pm",
            "in a while",
            "in 5 parsecs",
            "mo",
        ] {
            assert_eq!(parse_due(bad, n), None, "{bad:?}");
        }
    }

    #[test]
    fn formats_short() {
        let n = now();
        assert_eq!(format_due(at(14, 17, 0).unwrap(), n), "today 17:00");
        assert_eq!(format_due(at(15, 9, 0).unwrap(), n), "tomorrow 09:00");
        assert_eq!(format_due(at(13, 9, 0).unwrap(), n), "yesterday 09:00");
        assert_eq!(format_due(at(18, 9, 0).unwrap(), n), "Fri 09:00");
        assert_eq!(format_due(at(30, 9, 0).unwrap(), n), "2026-12-30 09:00");
    }
}

#[cfg(test)]
mod readme_examples {
    use super::*;

    /// Every example in the README's table reads.
    #[test]
    fn the_readme_examples_read() {
        let now = NaiveDateTime::parse_from_str("2026-12-14 12:00", "%Y-%m-%d %H:%M").unwrap();
        for s in [
            "today",
            "tonight",
            "tomorrow",
            "tmr",
            "fri",
            "friday 5pm",
            "5pm",
            "17:30",
            "in 30m",
            "in 2h",
            "in 3 days",
            "in 1 week",
            "2026-12-30",
            "2026-12-30 14:00",
            "tomorrow 9am",
            "fri 5pm",
        ] {
            assert!(parse_due(s, now).is_some(), "{s}");
        }
    }
}
