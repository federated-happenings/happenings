//! Reads iCal/ICS feeds into event candidates.
//!
//! The first and cheapest extractor: feeds published by organizers need no scraping.
//! The parser covers what feeds in the wild use (RFC 5545 line folding, parameters, time zones,
//! recurrence) and skips single broken entries instead of giving up on the whole feed.

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use happenings_core::{classify, web_url, EventCandidate, EventStatus, SchemaType};
use happenings_plugin_api::{Context, Extractor, PluginError};
use std::collections::HashSet;

/// Recurring events are expanded this far ahead.
const HORIZON_DAYS: i64 = 90;

#[derive(Debug, Default)]
pub struct Ical {
    /// Fixed "now" for tests; the real clock otherwise.
    pub now: Option<DateTime<Utc>>,
}

impl Extractor for Ical {
    fn id(&self) -> &'static str {
        "ical"
    }

    fn extract(&self, cx: Context<'_>, raw: &str) -> Result<Vec<EventCandidate>, PluginError> {
        if !raw.contains("BEGIN:VCALENDAR") {
            return Err(PluginError::Input("not an iCal feed".into()));
        }
        let now = self.now.unwrap_or_else(Utc::now);
        let entries = entries(raw);
        // Single moved or cancelled dates of a series replace the date the rule would produce.
        let overridden: HashSet<(String, DateTime<Utc>)> = entries
            .iter()
            .filter_map(|e| {
                let at = e.time("RECURRENCE-ID", cx.tz)?.0;
                Some((e.text("UID")?, at))
            })
            .collect();
        Ok(entries
            .iter()
            .flat_map(|e| candidates(e, cx.tz, now, &overridden))
            .collect())
    }
}

struct Line {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

struct Entry(Vec<Line>);

impl Entry {
    fn line(&self, name: &str) -> Option<&Line> {
        self.0.iter().find(|l| l.name == name)
    }

    fn text(&self, name: &str) -> Option<String> {
        let v = unescape(&self.line(name)?.value);
        (!v.is_empty()).then_some(v)
    }

    /// The moment and whether it was a bare date.
    fn time(&self, name: &str, tz: Tz) -> Option<(DateTime<Utc>, bool)> {
        let line = self.line(name)?;
        parse_time(&line.value, line.zone().unwrap_or(tz))
    }
}

impl Line {
    fn zone(&self) -> Option<Tz> {
        let id = &self.params.iter().find(|(k, _)| k == "TZID")?.1;
        id.trim_matches('/').parse().ok().or(match id.as_str() {
            // What Outlook writes for Germany.
            "W. Europe Standard Time" | "Central European Standard Time" => {
                Some(chrono_tz::Europe::Berlin)
            }
            _ => None,
        })
    }
}

fn entries(raw: &str) -> Vec<Entry> {
    let unfolded = raw
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "");
    let (mut out, mut current, mut nested) = (Vec::new(), None::<Vec<Line>>, 0);
    for text in unfolded.lines() {
        match (text.trim_end(), &mut current) {
            ("BEGIN:VEVENT", _) => (current, nested) = (Some(Vec::new()), 0),
            ("END:VEVENT", Some(_)) => out.extend(current.take().map(Entry)),
            (t, Some(_)) if t.starts_with("BEGIN:") => nested += 1,
            (t, Some(_)) if t.starts_with("END:") => nested -= 1,
            (t, Some(lines)) if nested == 0 => lines.extend(parse_line(t)),
            _ => {}
        }
    }
    out
}

fn parse_line(text: &str) -> Option<Line> {
    let mut quoted = false;
    let colon = text.find(|c| {
        quoted ^= c == '"';
        c == ':' && !quoted
    })?;
    let mut head = text[..colon].split(';');
    Some(Line {
        name: head.next()?.to_ascii_uppercase(),
        params: head
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k.to_ascii_uppercase(), v.trim_matches('"').to_owned()))
            .collect(),
        value: text[colon + 1..].to_owned(),
    })
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match (c, c == '\\') {
            (_, true) => match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            },
            _ => out.push(c),
        }
    }
    out.trim().to_owned()
}

fn parse_time(v: &str, tz: Tz) -> Option<(DateTime<Utc>, bool)> {
    let v = v.trim();
    if let Some(utc) = v.strip_suffix('Z') {
        let t = NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S").ok()?;
        return Some((t.and_utc(), false));
    }
    if v.len() == 8 {
        let d = NaiveDate::parse_from_str(v, "%Y%m%d").ok()?;
        return Some((local(tz, d.and_hms_opt(0, 0, 0)?)?, true));
    }
    let t = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?;
    Some((local(tz, t)?, false))
}

fn local(tz: Tz, t: NaiveDateTime) -> Option<DateTime<Utc>> {
    tz.from_local_datetime(&t)
        .earliest()
        .map(|t| t.with_timezone(&Utc))
}

fn candidates(
    e: &Entry,
    tz: Tz,
    now: DateTime<Utc>,
    overridden: &HashSet<(String, DateTime<Utc>)>,
) -> Vec<EventCandidate> {
    let (Some(title), Some((start, all_day))) = (e.text("SUMMARY"), e.time("DTSTART", tz)) else {
        return Vec::new();
    };
    let length = e
        .time("DTEND", tz)
        .map(|(end, _)| end - start)
        .or_else(|| duration(&e.text("DURATION")?))
        .filter(|d| *d > Duration::zero())
        // A bare end date is the first day after the event.
        .map(|d| if all_day { d - Duration::minutes(1) } else { d });
    let uid = e.text("UID");
    let description = e.text("DESCRIPTION").map(|d| strip_tags(&d));
    let categories = e.text("CATEGORIES").unwrap_or_default();
    let mut schema_type = classify::guess(&title, &categories);
    if schema_type == SchemaType::Event {
        schema_type = classify::guess("", description.as_deref().unwrap_or_default());
    }
    let base = EventCandidate {
        source_uid: uid.clone(),
        schema_type,
        all_day,
        end_date: length.map(|l| start + l),
        status: match e.text("STATUS").as_deref() {
            Some("CANCELLED") => EventStatus::Cancelled,
            _ => EventStatus::Scheduled,
        },
        venue_name: e.text("LOCATION"),
        description,
        url: e.text("URL").and_then(|u| web_url(&u)),
        ..EventCandidate::new(title, start)
    };

    let exception = e.time("RECURRENCE-ID", tz).map(|(t, _)| t);
    let Some(rule) = e.line("RRULE").filter(|_| exception.is_none()) else {
        return vec![EventCandidate {
            source_uid: match (uid, exception) {
                (Some(u), Some(at)) => Some(occurrence_uid(&u, at)),
                (u, _) => u,
            },
            ..base
        }];
    };
    let uid = uid.unwrap_or_else(|| base.title.clone());
    occurrences(e, &rule.value, tz, now)
        .into_iter()
        .filter(|at| !overridden.contains(&(uid.clone(), *at)))
        .map(|at| EventCandidate {
            source_uid: Some(occurrence_uid(&uid, at)),
            start_date: at,
            end_date: length.map(|l| at + l),
            ..base.clone()
        })
        .collect()
}

fn occurrence_uid(uid: &str, at: DateTime<Utc>) -> String {
    format!("{uid}/{}", at.format("%Y%m%dT%H%MZ"))
}

fn occurrences(e: &Entry, rule: &str, tz: Tz, now: DateTime<Utc>) -> Vec<DateTime<Utc>> {
    let Some(start) = e.line("DTSTART") else {
        return Vec::new();
    };
    let zone = start.zone().unwrap_or(tz);
    let Some((first, _)) = parse_time(&start.value, zone) else {
        return Vec::new();
    };
    // The rule must run in local time, otherwise a weekly 20:00 moves at the change of clocks.
    let first = first.with_timezone(&zone).format("%Y%m%dT%H%M%S");
    let text = format!("DTSTART;TZID={zone}:{first}\nRRULE:{rule}");
    let Ok(set) = text.parse::<rrule::RRuleSet>() else {
        return Vec::new();
    };
    let excluded: HashSet<DateTime<Utc>> =
        e.0.iter()
            .filter(|l| l.name == "EXDATE")
            .flat_map(|l| {
                let z = l.zone().unwrap_or(zone);
                l.value
                    .split(',')
                    .filter_map(move |v| parse_time(v, z))
                    .map(|t| t.0)
            })
            .collect();
    let utc = rrule::Tz::UTC;
    set.after((now - Duration::days(1)).with_timezone(&utc))
        .before((now + Duration::days(HORIZON_DAYS)).with_timezone(&utc))
        .all(200)
        .dates
        .into_iter()
        .map(|d| d.with_timezone(&Utc))
        .filter(|d| !excluded.contains(d))
        .collect()
}

/// The parts of an ISO 8601 duration that calendars use, e.g. `PT2H30M` or `P1D`.
fn duration(s: &str) -> Option<Duration> {
    let (mut total, mut number) = (Duration::zero(), 0i64);
    for c in s.trim_start_matches('+').chars() {
        match c {
            '0'..='9' => number = number * 10 + i64::from(c.to_digit(10)?),
            'P' | 'T' => {}
            unit => {
                total += match unit {
                    'W' => Duration::weeks(number),
                    'D' => Duration::days(number),
                    'H' => Duration::hours(number),
                    'M' => Duration::minutes(number),
                    'S' => Duration::seconds(number),
                    _ => return None,
                };
                number = 0;
            }
        }
    }
    Some(total)
}

/// Some feeds put HTML into DESCRIPTION. We only show text.
fn strip_tags(s: &str) -> String {
    if !s.contains('<') {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => {
                inside = false;
                out.push(' ');
            }
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(raw: &str) -> Vec<EventCandidate> {
        let now = Utc.with_ymd_and_hms(2026, 12, 26, 12, 0, 0).unwrap();
        let cx = Context {
            source: "test",
            tz: chrono_tz::Europe::Berlin,
        };
        Ical { now: Some(now) }.extract(cx, raw).unwrap()
    }

    #[test]
    fn reads_a_wordpress_feed() {
        let events = read(include_str!("../tests/fixtures/wordpress.ics"));
        assert_eq!(events.len(), 3);
        let e = &events[0];
        assert_eq!(e.title, "Hinterhof-Session, mit Trio Treppenhaus");
        assert_eq!(e.start_date.to_rfc3339(), "2026-12-26T19:00:00+00:00");
        assert_eq!(e.schema_type, SchemaType::MusicEvent);
        assert_eq!(
            e.description.as_deref(),
            Some("Zwei Bands, der Hut geht rum. Bei Regen in der Werkstatt.")
        );
        assert_eq!(
            e.url.as_deref(),
            Some("https://hof12.example/hinterhof-session/")
        );
        assert_eq!(events[1].status, EventStatus::Cancelled);
        assert!(events[2].all_day);
    }

    #[test]
    fn expands_a_series_across_the_change_of_clocks() {
        let events = read(include_str!("../tests/fixtures/google-series.ics"));
        // Weekly for 90 days: one date excluded, one moved by an exception.
        let starts: Vec<_> = events
            .iter()
            .map(|e| {
                e.start_date
                    .with_timezone(&chrono_tz::Europe::Berlin)
                    .format("%d.%m. %H:%M")
                    .to_string()
            })
            .collect();
        assert!(starts.contains(&"05.01. 19:30".into()), "{starts:?}");
        assert!(!starts.contains(&"12.01. 19:30".into()), "excluded");
        assert!(!starts.contains(&"19.01. 19:30".into()), "moved away");
        assert!(starts.contains(&"20.01. 20:00".into()), "moved here");
        let uids: HashSet<_> = events.iter().map(|e| &e.source_uid).collect();
        assert_eq!(uids.len(), events.len());
    }

    #[test]
    fn skips_broken_entries() {
        let raw = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:Ohne Datum\nEND:VEVENT\nBEGIN:VEVENT\nSUMMARY:Gut\nDTSTART:20270101T200000Z\nEND:VEVENT\nEND:VCALENDAR";
        assert_eq!(read(raw).len(), 1);
    }

    #[test]
    fn refuses_a_web_page() {
        let cx = Context {
            source: "test",
            tz: chrono_tz::UTC,
        };
        assert!(Ical::default().extract(cx, "<html>").is_err());
    }
}
