//! Invented venues and events for trying things out (`HAPPENINGS_DEMO=true`).
//!
//! They go through the same matching as real ones. Dates follow from the weekday, so the wall
//! is full on any day, and an event keeps its identity between two runs.

use crate::App;
use chrono::{DateTime, Datelike, Days, Duration, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use happenings_core::{EventCandidate, EventStatus, SchemaType};
use happenings_store::Venue;
use serde::Deserialize;

#[derive(Deserialize)]
struct Demo {
    venue: Vec<DemoVenue>,
    event: Vec<DemoEvent>,
}

#[derive(Deserialize)]
struct DemoVenue {
    id: String,
    name: String,
    city: String,
    lat: f64,
    lon: f64,
    paper: Option<String>,
    ink: Option<String>,
    face: Option<String>,
}

#[derive(Deserialize)]
struct DemoEvent {
    venue: String,
    title: String,
    kind: SchemaType,
    /// 0 is Monday.
    weekday: u32,
    /// Runs in the first, second, third … week from now.
    weeks: Vec<u64>,
    time: Option<NaiveTime>,
    #[serde(default)]
    hours: i64,
    /// Exhibitions: open since and for this many days.
    #[serde(default)]
    days: i64,
    door: Option<NaiveTime>,
    price: Option<String>,
    text: String,
    #[serde(default)]
    artists: Vec<String>,
    #[serde(default)]
    cancelled: bool,
}

fn load() -> Demo {
    toml::from_str(include_str!("../demo.toml")).expect("demo.toml is checked by a test")
}

pub async fn seed(app: &App) -> anyhow::Result<()> {
    let only = &app.config.demo_venues;
    for v in load().venue {
        if !only.is_empty() && !only.contains(&v.id) {
            continue;
        }
        let venue = Venue {
            id: v.id.clone(),
            name: v.name,
            city: v.city,
            lat: Some(v.lat),
            lon: Some(v.lon),
            state: "Nordrhein-Westfalen".into(),
            country: "Deutschland".into(),
            paper: v.paper,
            ink: v.ink,
            face: v.face,
            ..Venue::default()
        };
        app.store.save_venue(&venue).await?;
        app.store
            .add_channel(&v.id, &format!("demo:{}", v.id), "demo", 12)
            .await?;
    }
    Ok(())
}

pub fn candidates(venue: &str, now: DateTime<Utc>, tz: Tz) -> Vec<EventCandidate> {
    let today = now.with_timezone(&tz).date_naive();
    let monday = today - Days::new(u64::from(today.weekday().num_days_from_monday()));
    let mut out = Vec::new();
    for e in load().event.into_iter().filter(|e| e.venue == venue) {
        for week in &e.weeks {
            let mut day = monday + Days::new(week * 7 + u64::from(e.weekday));
            if e.days > 0 {
                // An exhibition of this month: same dates on every run within it.
                day = today.with_day(1).unwrap_or(today);
            } else if day < today {
                day = day + Days::new(7 * (1 + e.weeks.iter().max().unwrap_or(&0)));
            }
            let at = |t: NaiveTime| {
                tz.from_local_datetime(&day.and_time(t))
                    .earliest()
                    .map(|t| t.with_timezone(&Utc))
            };
            let Some(start) = at(e.time.unwrap_or(NaiveTime::MIN)) else {
                continue;
            };
            let end = start
                + if e.days > 0 {
                    Duration::days(e.days)
                } else {
                    Duration::hours(e.hours)
                };
            let mut c = EventCandidate {
                source_uid: Some(format!("demo-{}-{day}", e.title)),
                schema_type: e.kind,
                all_day: e.time.is_none(),
                end_date: Some(end),
                door_time: e.door.and_then(at),
                price: e.price.clone(),
                performers: e.artists.clone(),
                description: Some(e.text.clone()),
                status: if e.cancelled {
                    EventStatus::Cancelled
                } else {
                    EventStatus::Scheduled
                },
                ..EventCandidate::new(e.title.clone(), start)
            };
            c.provenance.source = "Beispieldaten".into();
            c.provenance.extractor = "demo".into();
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wall_is_full_on_every_weekday() {
        let d = load();
        for offset in 0..7 {
            let now = Utc.with_ymd_and_hms(2027, 3, 1, 9, 0, 0).unwrap() + Duration::days(offset);
            let all: Vec<_> = d
                .venue
                .iter()
                .flat_map(|v| candidates(&v.id, now, chrono_tz::Europe::Berlin))
                .collect();
            let soon = all
                .iter()
                .filter(|c| c.start_date > now && c.start_date < now + Duration::days(14))
                .count();
            assert!(soon >= 12, "day {offset}: {soon}");
            assert!(all
                .iter()
                .all(|c| c.end_date.unwrap() > now - Duration::days(1)));
        }
    }

    #[test]
    fn a_second_run_finds_the_same_events() {
        let now = Utc::now();
        let ids = |t| {
            candidates("hof-12", t, chrono_tz::Europe::Berlin)
                .into_iter()
                .map(|c| c.source_uid)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(now), ids(now + Duration::seconds(30)));
    }
}
