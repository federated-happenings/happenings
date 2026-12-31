//! Days and hours as programmes print them: "Fr 08.01.27 20:00", "5. bis 7. März", "20–23 Uhr".

use chrono::{DateTime, Datelike, Days, Duration, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use regex::{Captures, Regex};
use std::sync::LazyLock;

/// Every pattern is a constant that the tests run.
fn pattern(p: &str) -> Regex {
    Regex::new(p).expect("a constant pattern")
}

static ISO: LazyLock<Regex> = LazyLock::new(|| pattern(r"\b(\d{4})-(\d{2})-(\d{2})"));
/// "08.01.27", "8.1.", "5.–7.1.2027". Two digits are a year only if nothing is in between:
/// in "08.01. 20:00" they are the hour.
static NUMBERS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\b(?:(\d{1,2})\.\s*(?:[-–—]|bis)\s*)?(\d{1,2})\.\s?(\d{1,2})\.(?:\s?(20\d{2})\b|(\d{2})\b)?",
    )
});
static WORDS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\b(?:(\d{1,2})\.?\s*(?:[-–—]|bis)\s*)?(\d{1,2})\.?\s*(januar|january|jänner|jan|februar|february|feb|märz|maerz|march|mär|mrz|mar|april|apr|mai|may|juni|june|jun|juli|july|jul|august|aug|september|sept|sep|oktober|october|okt|oct|november|nov|dezember|december|dez|dec)\b\.?(?:\s*(20\d{2})\b)?",
    )
});
/// An hour or two with a dash. Counts only with a colon or "Uhr".
static HOURS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\b(\d{1,2})(?:[:.](\d{2}))?(?:\s*uhr)?(?:\s*(?:[-–—]|bis)\s*(\d{1,2})(?:[:.](\d{2}))?)?(?:\s*uhr)?\b",
    )
});

/// What a text says about time.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Said {
    /// The first and the last day.
    pub days: Option<(NaiveDate, Option<NaiveDate>)>,
    /// Begin and end in minutes after midnight.
    pub hours: Option<(u32, Option<u32>)>,
}

/// `today` tells the year where none is printed.
pub fn read(text: &str, today: NaiveDate, tz: Tz) -> Said {
    let text = text.trim();
    let exact = DateTime::parse_from_rfc3339(text)
        .or_else(|_| DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%z"))
        .or_else(|_| DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M%z"));
    if let Ok(t) = exact {
        let local = t.with_timezone(&tz).naive_local();
        let minutes = (local - local.date().and_time(Default::default())).num_minutes();
        return Said {
            days: Some((local.date(), None)),
            hours: Some((minutes as u32, None)),
        };
    }
    let mut rest = text.to_lowercase();
    let mut days = Vec::new();
    for (pattern, kind) in [
        (&ISO, Kind::Iso),
        (&NUMBERS, Kind::Numbers),
        (&WORDS, Kind::Words),
    ] {
        days = pattern
            .captures_iter(&rest)
            .filter_map(|c| kind.day(&c))
            .collect();
        if !days.is_empty() {
            // What is left are the hours. ISO glues them on with a T.
            rest = pattern.replace_all(&rest, " ").replace(" t", " ");
            break;
        }
    }
    Said {
        days: span(&days, today),
        hours: after(&rest, &["beginn", "begin", "start"])
            .and_then(hours)
            .or_else(|| hours(&rest)),
    }
}

/// A moment with day and hour.
pub fn exact(text: &str, tz: Tz) -> Option<DateTime<Utc>> {
    let said = read(text, NaiveDate::default(), tz);
    at(said.days?.0, said.hours?.0, tz)
}

/// When the doors open: the hour after "Einlass", or the only one there is, unless it is called
/// the beginning.
pub fn doors(text: &str) -> Option<u32> {
    let text = text.to_lowercase();
    let told = after(&text, &["einlass", "doors", "türen", "tür "]).and_then(hours);
    let only = || hours(&text).filter(|_| after(&text, &["beginn", "begin", "start"]).is_none());
    told.or_else(only).map(|h| h.0)
}

fn after<'a>(text: &'a str, words: &[&str]) -> Option<&'a str> {
    words
        .iter()
        .find_map(|w| text.find(w).map(|at| &text[at + w.len()..]))
}

/// A day as printed: maybe with the first of several days before it, maybe without a year.
struct Day {
    from: Option<u32>,
    day: u32,
    month: u32,
    year: Option<i32>,
}

impl Day {
    /// A leap year for whoever prints none, so that 29 February is a day.
    fn exists(&self) -> bool {
        let there = |d| NaiveDate::from_ymd_opt(self.year.unwrap_or(2028), self.month, d);
        there(self.day).is_some() && self.from.is_none_or(|d| there(d).is_some())
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Iso,
    Numbers,
    Words,
}

impl Kind {
    fn day(self, c: &Captures) -> Option<Day> {
        let n = |i: usize| c.get(i)?.as_str().parse::<u32>().ok();
        let day = match self {
            Kind::Iso => Day {
                from: None,
                day: n(3)?,
                month: n(2)?,
                year: Some(n(1)? as i32),
            },
            Kind::Numbers => Day {
                from: n(1),
                day: n(2)?,
                month: n(3)?,
                year: n(4).or_else(|| Some(n(5)? + 2000)).map(|y| y as i32),
            },
            Kind::Words => Day {
                from: n(1),
                day: n(2)?,
                month: month(c.get(3)?.as_str()),
                year: n(4).map(|y| y as i32),
            },
        };
        day.exists().then_some(day)
    }
}

fn month(name: &str) -> u32 {
    let is = |starts: &[&str]| starts.iter().any(|s| name.starts_with(s));
    match name {
        _ if is(&["jan", "jän"]) => 1,
        _ if is(&["feb"]) => 2,
        _ if is(&["mär", "mae", "mrz", "mar"]) => 3,
        _ if is(&["apr"]) => 4,
        _ if is(&["mai", "may"]) => 5,
        _ if is(&["jun"]) => 6,
        _ if is(&["jul"]) => 7,
        _ if is(&["aug"]) => 8,
        _ if is(&["sep"]) => 9,
        _ if is(&["okt", "oct"]) => 10,
        _ if is(&["nov"]) => 11,
        _ => 12,
    }
}

/// The first and the last day of what is printed.
fn span(days: &[Day], today: NaiveDate) -> Option<(NaiveDate, Option<NaiveDate>)> {
    let first = days.first()?;
    let last = days.get(1);
    let on = |year: i32, d: &Day| NaiveDate::from_ymd_opt(year, d.month, d.day);
    let start = match (first.year, last.and_then(|l| l.year.map(|y| (y, l)))) {
        (Some(y), _) => on(y, first)?,
        // "28.12. – 10.01.2027" began the year before.
        (None, Some((y, l))) => on(y, first)
            .filter(|d| on(y, l).is_some_and(|end| *d <= end))
            .or_else(|| on(y - 1, first))?,
        (None, None) => nearest(first, today)?,
    };
    if let Some(from) = first.from {
        return Some((start.with_day(from)?, Some(start)));
    }
    let end = last.and_then(|l| match l.year {
        Some(y) => on(y, l),
        None => on(start.year(), l)
            .filter(|d| *d >= start)
            .or_else(|| on(start.year() + 1, l)),
    });
    Some((start, end.filter(|e| *e > start)))
}

/// Programmes look ahead: a day without a year is up to three months ago, or else to come.
fn nearest(d: &Day, today: NaiveDate) -> Option<NaiveDate> {
    (-1..=1)
        .filter_map(|n| NaiveDate::from_ymd_opt(today.year() + n, d.month, d.day))
        .find(|day| *day >= today - Days::new(90))
}

fn hours(text: &str) -> Option<(u32, Option<u32>)> {
    let minutes = |c: &Captures, h: usize, m: usize| {
        let n = |i: usize| c.get(i).map_or(Ok(0), |x| x.as_str().parse::<u32>()).ok();
        c.get(h)?;
        let (h, m) = (n(h)?, n(m)?);
        (m < 60 && h * 60 + m <= 24 * 60).then_some(h * 60 + m)
    };
    HOURS
        .captures_iter(text)
        .filter(|c| c[0].contains(':') || c[0].contains("uhr"))
        .find_map(|c| Some((minutes(&c, 1, 2)?, minutes(&c, 3, 4))))
}

/// A minute of a day as a moment. 24:00 is the next midnight.
pub fn at(day: NaiveDate, minutes: u32, tz: Tz) -> Option<DateTime<Utc>> {
    let local: NaiveDateTime = day.and_hms_opt(0, 0, 0)? + Duration::minutes(minutes.into());
    tz.from_local_datetime(&local)
        .earliest()
        .map(|t| t.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(text: &str) -> String {
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let said = read(text, today, chrono_tz::Europe::Berlin);
        let clock = |m: u32| format!("{}:{:02}", m / 60, m % 60);
        let mut out = Vec::new();
        if let Some((from, to)) = said.days {
            out.push(from.to_string());
            out.extend(to.map(|d| format!("bis {d}")));
        }
        if let Some((from, to)) = said.hours {
            out.push(clock(from));
            out.extend(to.map(|m| format!("bis {}", clock(m))));
        }
        out.join(" ")
    }

    #[test]
    fn days_and_hours_as_people_print_them() {
        for (text, meant) in [
            ("Fr 08.01.27 20:00", "2027-01-08 20:00"),
            ("Thu.31.12.26", "2026-12-31"),
            ("22:00–07:00", "22:00 bis 7:00"),
            ("Sa, 8. Januar 2027, 20 Uhr", "2027-01-08 20:00"),
            ("8. März, 19.30 Uhr", "2027-03-08 19:30"),
            ("16.01. 20–23 Uhr", "2027-01-16 20:00 bis 23:00"),
            ("08.01. 20:00", "2027-01-08 20:00"),
            ("20.12.", "2026-12-20"),
            ("29. Februar 2027", ""),
            ("Einlass 19:00, Beginn 20:00, 16.1.2027", "2027-01-16 20:00"),
            ("5.–7.2.2027", "2027-02-05 bis 2027-02-07"),
            ("5. bis 7. März", "2027-03-05 bis 2027-03-07"),
            ("28.12. – 10.01.2027", "2026-12-28 bis 2027-01-10"),
            ("28.12.2026 – 10.01.", "2026-12-28 bis 2027-01-10"),
            ("2027-01-08T20:00", "2027-01-08 20:00"),
            ("2027-01-08T20:00:00", "2027-01-08 20:00"),
            ("2027-01-08T19:00:00Z", "2027-01-08 20:00"),
            ("2027-01-08", "2027-01-08"),
            ("20:00–24:00", "20:00 bis 24:00"),
            ("12.50 €", ""),
            ("20 Junge Talente", ""),
            ("99.99.27 77:00", ""),
        ] {
            assert_eq!(told(text), meant, "{text}");
        }
    }

    #[test]
    fn doors_open_before_it_begins() {
        assert_eq!(doors("Beginn 20 Uhr, Einlass 19 Uhr"), Some(19 * 60));
        assert_eq!(doors("19:30"), Some(19 * 60 + 30));
        assert_eq!(doors("tür 19:00 beginn 20:00"), Some(19 * 60));
        assert_eq!(doors("beginn 23:59"), None);
        assert_eq!(doors("bald"), None);
    }
}
