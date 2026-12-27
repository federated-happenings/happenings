//! German words and dates that the interface, the index and the pictures share.

use chrono::{DateTime, Datelike, Utc};
use chrono_tz::Tz;
use happenings_core::SchemaType;

pub const WEEKDAYS: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];

pub const MONTHS: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];

pub fn kind(t: SchemaType) -> &'static str {
    match t {
        SchemaType::Event => "Event",
        SchemaType::MusicEvent => "Konzert",
        SchemaType::DanceEvent => "Party",
        SchemaType::Festival => "Festival",
        SchemaType::TheaterEvent => "Theater",
        SchemaType::ComedyEvent => "Comedy",
        SchemaType::LiteraryEvent => "Lesung",
        SchemaType::ScreeningEvent => "Film",
        SchemaType::ExhibitionEvent => "Ausstellung",
        SchemaType::EducationEvent => "Workshop",
        SchemaType::SocialEvent => "Treff",
        SchemaType::SaleEvent => "Markt",
    }
}

/// What the names at an event are: heads their list.
pub fn people(t: SchemaType) -> &'static str {
    match t {
        SchemaType::MusicEvent
        | SchemaType::DanceEvent
        | SchemaType::Festival
        | SchemaType::TheaterEvent
        | SchemaType::ComedyEvent => "Wer spielt",
        SchemaType::LiteraryEvent => "Wer liest",
        SchemaType::ExhibitionEvent => "Künstler*innen",
        _ => "Mit dabei",
    }
}

/// "Sa 26.12."
pub fn date(t: DateTime<Utc>, tz: Tz) -> String {
    let t = t.with_timezone(&tz);
    format!(
        "{} {}.{}.",
        WEEKDAYS[t.weekday().num_days_from_monday() as usize],
        t.day(),
        t.month()
    )
}

pub fn time(t: DateTime<Utc>, tz: Tz) -> String {
    t.with_timezone(&tz).format("%H:%M").to_string()
}

/// Date and time as they stand on a poster. Exhibitions and other runs show
/// their first day until they are open, then their last.
pub fn when(
    start: DateTime<Utc>,
    end: Option<DateTime<Utc>>,
    all_day: bool,
    now: DateTime<Utc>,
    tz: Tz,
) -> (String, String) {
    match end.filter(|e| *e - start > chrono::Duration::hours(36)) {
        Some(end) => {
            let (word, day) = match start > now {
                true => ("ab", date(start, tz)),
                false => ("bis", date(end, tz)),
            };
            let day = day.split_once(' ').map_or(day.as_str(), |d| d.1);
            (format!("{word} {day}"), String::new())
        }
        None if all_day => (date(start, tz), String::new()),
        None => (date(start, tz), time(start, tz)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_shows_its_first_day_until_it_is_open() {
        let at = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        let shown = |now| {
            let (start, end) = (at("2027-06-24T10:00:00Z"), at("2027-06-28T10:00:00Z"));
            when(start, Some(end), true, at(now), chrono_tz::Europe::Berlin).0
        };
        assert_eq!(shown("2027-01-01T10:00:00Z"), "ab 24.6.");
        assert_eq!(shown("2027-06-25T10:00:00Z"), "bis 28.6.");
    }
}
