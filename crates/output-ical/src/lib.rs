//! Publishes subscribable iCal feeds per venue, artist, tag and personal profile.
//!
//! Also provides the VEVENT that invitations carry, so that both outputs describe an event the same way.

use chrono::{DateTime, Duration, Utc};
use std::fmt::Write;

/// An event as calendars see it.
#[derive(Debug, Clone)]
pub struct Item {
    pub uid: String,
    pub sequence: i64,
    pub title: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    /// Local dates (first day, last day) for events without times.
    pub days: Option<(chrono::NaiveDate, chrono::NaiveDate)>,
    pub location: String,
    pub description: String,
    pub url: Option<String>,
    pub cancelled: bool,
    pub tentative: bool,
    /// Extra lines for invitations: ORGANIZER, ATTENDEE.
    pub extra: Vec<String>,
}

/// A complete calendar. `method` is empty for feeds and set for invitations (RFC 5546).
pub fn calendar(name: &str, method: Option<&str>, items: &[Item], now: DateTime<Utc>) -> String {
    let mut out = Writer::default();
    out.line("BEGIN:VCALENDAR");
    out.line("VERSION:2.0");
    out.line("PRODID:-//Happenings//EN");
    out.line("CALSCALE:GREGORIAN");
    match method {
        Some(m) => out.line(&format!("METHOD:{m}")),
        None => {
            out.line(&format!("X-WR-CALNAME:{}", escape(name)));
            out.line("REFRESH-INTERVAL;VALUE=DURATION:PT6H");
        }
    }
    items.iter().for_each(|i| event(&mut out, i, now));
    out.line("END:VCALENDAR");
    out.0
}

fn event(out: &mut Writer, i: &Item, now: DateTime<Utc>) {
    let utc = |t: DateTime<Utc>| t.format("%Y%m%dT%H%M%SZ").to_string();
    out.line("BEGIN:VEVENT");
    out.line(&format!("UID:{}", i.uid));
    out.line(&format!("SEQUENCE:{}", i.sequence));
    out.line(&format!("DTSTAMP:{}", utc(now)));
    match i.days {
        Some((first, last)) => {
            out.line(&format!("DTSTART;VALUE=DATE:{}", first.format("%Y%m%d")));
            out.line(&format!(
                "DTEND;VALUE=DATE:{}",
                (last + Duration::days(1)).format("%Y%m%d")
            ));
            // A run of weeks must not block the calendar.
            out.line("TRANSP:TRANSPARENT");
        }
        None => {
            out.line(&format!("DTSTART:{}", utc(i.start)));
            out.line(&format!("DTEND:{}", utc(i.end)));
        }
    }
    out.line(&format!("SUMMARY:{}", escape(&i.title)));
    out.line(&format!("LOCATION:{}", escape(&i.location)));
    if !i.description.is_empty() {
        out.line(&format!("DESCRIPTION:{}", escape(&i.description)));
    }
    if let Some(url) = &i.url {
        out.line(&format!("URL:{}", url.replace(['\r', '\n'], "")));
    }
    out.line(match (i.cancelled, i.tentative) {
        (true, _) => "STATUS:CANCELLED",
        (_, true) => "STATUS:TENTATIVE",
        _ => "STATUS:CONFIRMED",
    });
    i.extra.iter().for_each(|l| out.line(l));
    out.line("END:VEVENT");
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace(['\n', '\r'], "\\n")
        .replace('\u{ad}', "")
}

#[derive(Default)]
struct Writer(String);

impl Writer {
    /// Folds lines at 75 bytes without cutting a character in half.
    fn line(&mut self, text: &str) {
        let mut width = 0;
        for c in text.chars() {
            if width + c.len_utf8() > 74 {
                self.0.push_str("\r\n ");
                width = 1;
            }
            self.0.push(c);
            width += c.len_utf8();
        }
        let _ = write!(self.0, "\r\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn item() -> Item {
        let start = Utc.with_ymd_and_hms(2027, 1, 15, 19, 0, 0).unwrap();
        Item {
            uid: "event-1@happenings".into(),
            sequence: 2,
            title: "Moiré Moiré, live; laut".into(),
            start,
            end: start + Duration::hours(3),
            days: None,
            location: "Kellerclub, Wuppertal".into(),
            description: "Zwei Gitarren, zwei Projektoren. Das Muster entsteht live zur Musik, übrigens äußerst schön.\nEinlass 19:00".into(),
            url: Some("https://kellerclub.example/moire".into()),
            cancelled: false,
            tentative: false,
            extra: Vec::new(),
        }
    }

    #[test]
    fn escapes_and_folds() {
        let text = calendar("Kellerclub", None, &[item()], Utc::now());
        assert!(text.contains("SUMMARY:Moiré Moiré\\, live\\; laut\r\n"));
        assert!(text.lines().all(|l| l.trim_end_matches('\r').len() <= 75));
        assert!(text.replace("\r\n ", "").contains("schön.\\nEinlass 19:00"));
    }

    #[test]
    fn our_own_reader_understands_it() {
        use happenings_plugin_api::{Context, Extractor};
        let text = calendar("x", None, &[item()], Utc::now());
        let cx = Context {
            source: "self",
            tz: chrono_tz::Europe::Berlin,
        };
        let read = happenings_extract_ical::Ical::default()
            .extract(cx, &text)
            .unwrap();
        assert_eq!(read[0].title, item().title);
        assert_eq!(read[0].start_date, item().start);
        assert_eq!(read[0].description, Some(item().description));
    }
}
