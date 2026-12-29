//! When a museum is open, in a few words. The hours come from the map (ADR 0044).

use crate::labels::WEEKDAYS;
use chrono::{DateTime, Datelike, Days, NaiveDate, Timelike, Utc};
use chrono_tz::Tz;
use happenings_core::hours::{self, Hours, Span};
use happenings_store::Venue;

/// Further ahead nobody plans a visit by it.
const AHEAD: u64 = 14;

#[derive(Debug, Clone, PartialEq)]
pub struct Opening {
    /// "Jetzt offen bis 18 Uhr"
    pub now: String,
    /// "Di bis So 11 bis 18 Uhr, Do 11 bis 20 Uhr"
    pub week: String,
    /// The entry on the map.
    pub source: String,
}

impl Opening {
    pub fn of(venue: &Venue, now: DateTime<Utc>, tz: Tz) -> Option<Opening> {
        let hours = Hours::parse(venue.opening_hours.as_deref()?)?;
        let german = german(venue);
        let local = now.with_timezone(&tz);
        let minute = (local.hour() * 60 + local.minute()) as u16;
        Some(Opening {
            now: today(&hours, local.date_naive(), minute, german)?,
            week: week(&hours, local.date_naive(), german),
            source: format!("https://www.openstreetmap.org/{}", venue.osm_id.as_deref()?),
        })
    }
}

/// When a house is open on one day: "11 bis 18 Uhr", empty if it is closed or may be.
/// `None`: nobody knows.
pub fn on(venue: &Venue, day: NaiveDate) -> Option<String> {
    let hours = Hours::parse(venue.opening_hours.as_deref()?)?;
    let it = hours.on(day, german(venue));
    Some(match it.doubtful {
        true => String::new(),
        false => spans(&it.open),
    })
}

fn german(venue: &Venue) -> bool {
    matches!(venue.country.as_str(), "" | "Deutschland")
}

/// "10 bis 13 Uhr und 14 bis 18 Uhr"
fn spans(open: &[Span]) -> String {
    let all = open
        .iter()
        .map(|(a, b)| format!("{} bis {}", clock(*a).trim_end_matches(" Uhr"), clock(*b)));
    all.collect::<Vec<_>>().join(" und ")
}

/// "18 Uhr", "17:30 Uhr"
fn clock(minute: u16) -> String {
    match (minute / 60, minute % 60) {
        (h, 0) => format!("{h} Uhr"),
        (h, m) => format!("{h}:{m:02} Uhr"),
    }
}

fn weekday(day: NaiveDate) -> &'static str {
    WEEKDAYS[day.weekday().num_days_from_monday() as usize]
}

/// `None`: closed for weeks. We ask only because something is on there, so the hours are wrong.
fn today(hours: &Hours, day: NaiveDate, minute: u16, german: bool) -> Option<String> {
    let it = hours.on(day, german);
    if it.doubtful {
        return Some("Heute vielleicht andere Öffnungszeiten".into());
    }
    if let Some((_, until)) = it.open.iter().find(|s| s.0 <= minute && minute < s.1) {
        return Some(format!("Jetzt offen bis {}", clock(*until)));
    }
    if let Some((from, _)) = it.open.iter().find(|s| s.0 > minute) {
        return Some(format!("Heute ab {} offen", clock(*from)));
    }
    let closed = if it.open.is_empty() {
        "Heute geschlossen"
    } else {
        "Schon geschlossen"
    };
    let next = (1..=AHEAD).find_map(|n| {
        let day = day + Days::new(n);
        let it = hours.on(day, german);
        let from = it.open.first()?.0;
        let when = match n {
            1 => "morgen".to_owned(),
            2..=6 => weekday(day).to_owned(),
            _ => format!("am {}", day.format("%-d.%-m.")),
        };
        Some(match it.doubtful {
            // It may be closed then, and we would send people there.
            true => String::new(),
            false => format!(", wieder {when} ab {}", clock(from)),
        })
    })?;
    Some(format!("{closed}{next}"))
}

/// The hours of this week, days with the same ones together.
fn week(hours: &Hours, day: NaiveDate, german: bool) -> String {
    let mut groups: Vec<(Vec<usize>, Vec<Span>)> = Vec::new();
    let mut doubtful = Vec::new();
    for (i, d) in hours::week(day).into_iter().enumerate() {
        let it = hours.on(d, german);
        if it.doubtful {
            doubtful.push(i);
            continue;
        }
        let open = it.open;
        if open.is_empty() {
            continue;
        }
        match groups.iter_mut().find(|g| g.1 == open) {
            Some(g) => g.0.push(i),
            None => groups.push((vec![i], open)),
        }
    }
    let line = |(days, open): &(Vec<usize>, Vec<Span>)| format!("{} {}", names(days), spans(open));
    let mut lines: Vec<String> = groups.iter().map(line).collect();
    if !lines.is_empty() && !doubtful.is_empty() {
        lines.push(format!("{} vielleicht anders", names(&doubtful)));
    }
    lines.join(", ")
}

/// "Di, Mi und Fr bis So"
fn names(days: &[usize]) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for d in days {
        match runs.last_mut() {
            Some(r) if r.1 + 1 == *d => r.1 = *d,
            _ => runs.push((*d, *d)),
        }
    }
    let words: Vec<String> = runs
        .iter()
        .flat_map(|(a, b)| match b - a {
            0 => vec![WEEKDAYS[*a].to_owned()],
            1 => vec![WEEKDAYS[*a].to_owned(), WEEKDAYS[*b].to_owned()],
            _ => vec![format!("{} bis {}", WEEKDAYS[*a], WEEKDAYS[*b])],
        })
        .collect();
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} und {last}", rest.join(", ")),
        _ => words.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USUAL: &str = "Tu-Su 11:00-18:00; Th 11:00-20:30";

    fn at(text: &str, day: &str, hour: u16) -> Option<String> {
        let hours = Hours::parse(text).unwrap();
        today(&hours, day.parse().unwrap(), hour * 60, true)
    }

    #[test]
    fn says_what_counts_today() {
        // 8 June 2026 is a Monday.
        for (day, hour, words) in [
            (
                "2026-06-08",
                12,
                "Heute geschlossen, wieder morgen ab 11 Uhr",
            ),
            ("2026-06-09", 9, "Heute ab 11 Uhr offen"),
            ("2026-06-11", 19, "Jetzt offen bis 20:30 Uhr"),
            ("2026-06-14", 18, "Schon geschlossen, wieder Di ab 11 Uhr"),
            ("2026-12-24", 12, "Heute vielleicht andere Öffnungszeiten"),
            // Christmas Eve is the next day.
            ("2026-12-23", 19, "Schon geschlossen"),
        ] {
            assert_eq!(at(USUAL, day, hour).as_deref(), Some(words), "{day}");
        }
        // As at Skulpturenpark Waldfrieden, where an exhibition was on until 3 January.
        let old = "Mar-Oct: Tu-Su,PH 11:00-18:00; Nov-Dec: Fr-Su,PH 11:00-17:00; Jan off; Feb off";
        assert_eq!(at(old, "2026-12-28", 12), None);
        assert_eq!(
            at(old, "2026-12-20", 12).as_deref(),
            Some("Jetzt offen bis 17 Uhr")
        );
    }

    #[test]
    fn the_week_in_one_line() {
        let on = |t: &str, d: &str| week(&Hours::parse(t).unwrap(), d.parse().unwrap(), true);
        let week = |t: &str| on(t, "2026-06-10");
        // New Year is a Friday.
        assert_eq!(
            on("Tu-Su,PH 11:00-18:00", "2026-12-29"),
            "Di, Mi, Sa und So 11 bis 18 Uhr, Do und Fr vielleicht anders"
        );
        assert_eq!(
            week(USUAL),
            "Di, Mi und Fr bis So 11 bis 18 Uhr, Do 11 bis 20:30 Uhr"
        );
        assert_eq!(
            week("Sa,Su 10:00-12:30,14:00-17:00"),
            "Sa und So 10 bis 12:30 Uhr und 14 bis 17 Uhr"
        );
    }
}
