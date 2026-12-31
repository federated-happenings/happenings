//! Who plays when, and on which floor (ADR 0072).

use crate::labels;
use crate::listen::Play;
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use chrono_tz::Tz;
use happenings_core::{matching, Slot};
use happenings_store::EventRow;
use std::collections::HashSet;

/// One set, as a line of the list.
pub struct Set {
    /// The weekday, where a new day begins.
    pub day: &'static str,
    pub time: String,
    pub name: String,
    pub artist: Option<i64>,
    pub follows: bool,
    pub label: String,
    pub play: Option<Play>,
}

/// The sets of one floor. Without a name if the page has only one.
pub struct Floor {
    pub name: String,
    /// Its own entry.
    pub venue: Option<String>,
    /// "14 Sets, ab Fr 01:00"
    pub about: String,
    pub open: bool,
    pub timed: bool,
    pub sets: Vec<Set>,
}

impl Floor {
    /// Somebody here can be heard, so there is a column for the keys.
    pub fn heard(&self) -> bool {
        self.sets.iter().any(|s| s.play.is_some())
    }
}

/// The floors in the order of the page, and which artists are on them. Empty if the page has
/// nothing beyond names. `venues` and `artists` are those somebody follows.
pub fn floors(
    event: &EventRow,
    slots: Vec<Slot>,
    venues: &HashSet<String>,
    artists: &HashSet<i64>,
    tz: Tz,
) -> (Vec<Floor>, HashSet<i64>) {
    let mut on = HashSet::new();
    if slots
        .iter()
        .all(|s| s.start.is_none() && s.stage.is_empty())
    {
        return (Vec::new(), on);
    }
    let mut groups: Vec<(String, Vec<Slot>)> = Vec::new();
    for s in slots {
        let stage = s.stage.to_lowercase();
        match groups.iter_mut().find(|g| g.0.to_lowercase() == stage) {
            Some(g) => g.1.push(s),
            None => groups.push((s.stage.clone(), vec![s])),
        }
    }
    let bill = event.artists.iter();
    let bill: Vec<(String, i64)> = bill.map(|a| (matching::plain(&a.name), a.id)).collect();
    let who = |name: &str| {
        let name = matching::plain(name);
        let within = |a: &str, b: &str| format!(" {b} ").contains(&format!(" {a} "));
        let exact = bill.iter().find(|(n, _)| *n == name);
        let alike = || {
            bill.iter()
                .find(|(n, _)| within(n, &name) || within(&name, n))
        };
        exact.or_else(alike).map(|b| b.1)
    };
    let mut floors: Vec<Floor> = Vec::new();
    for (name, mut slots) in groups {
        if slots.iter().all(|s| s.start.is_some()) {
            slots.sort_by_key(|s| s.start);
        }
        let first = slots.iter().filter_map(|s| s.start).min();
        let mut last: Option<NaiveDate> = None;
        let mut sets = Vec::new();
        for s in slots {
            let artist = who(&s.name);
            on.extend(artist);
            let day = s.start.map(|t| t.with_timezone(&tz).date_naive());
            sets.push(Set {
                day: day.filter(|d| last != Some(*d)).map_or("", weekday),
                time: s.start.map(|t| labels::time(t, tz)).unwrap_or_default(),
                follows: artist.is_some_and(|a| artists.contains(&a)),
                artist,
                name: s.name,
                label: s.label,
                play: None,
            });
            last = day.or(last);
        }
        let mut own = event.floors.iter();
        let own = own.find(|f| f.1.to_lowercase() == name.to_lowercase());
        floors.push(Floor {
            venue: own.map(|f| f.0.clone()),
            about: about(sets.len(), first, tz),
            open: false,
            timed: first.is_some(),
            name,
            sets,
        });
    }
    // The floor they follow, or else the first.
    let followed = |f: &Floor| f.venue.as_ref().is_some_and(|v| venues.contains(v));
    let first = floors.iter().position(followed).unwrap_or(0);
    if let Some(f) = floors.get_mut(first) {
        f.open = true;
    }
    (floors, on)
}

fn weekday(d: NaiveDate) -> &'static str {
    labels::WEEKDAYS[d.weekday().num_days_from_monday() as usize]
}

fn about(sets: usize, first: Option<DateTime<Utc>>, tz: Tz) -> String {
    let n = labels::count(sets, "Set", "Sets");
    match first {
        Some(t) => {
            let day = weekday(t.with_timezone(&tz).date_naive());
            format!("{n}, ab {day} {}", labels::time(t, tz))
        }
        None => n,
    }
}
