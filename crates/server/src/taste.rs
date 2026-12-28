//! What a person likes, as far as their answers show it: from calendars, from the wall and from
//! the pages of events. The counting is in `core/src/learning.rs`, here it gets its facts.

use crate::genres;
use crate::similar::Alike;
use crate::App;
use chrono::{DateTime, Utc};
use happenings_core::learning::{Given, Learned, Traits};
use happenings_core::similar::{echo, Echo, Like};
use happenings_core::{Answer, SchemaType};
use happenings_store::{EventRow, Result};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Older answers hardly count anyway.
const LATEST: i64 = 1000;

/// Which music or art an event is: as its page says, else in plain words of its text, else as
/// the people on stage are known for (docs/architecture.md, genre inheritance).
#[derive(Default)]
pub struct Genres {
    pages: HashMap<i64, String>,
    artists: HashMap<i64, String>,
}

impl Genres {
    pub async fn load(app: &App) -> Result<Genres> {
        Ok(Genres {
            pages: app.store.researched_genres().await?,
            artists: app.store.artist_genres().await?,
        })
    }

    pub fn of_event(&self, e: &EventRow) -> Vec<String> {
        let artists = e.artists.iter().map(|a| a.id);
        self.of(e.id, e.kind(), &e.title, e.description.as_deref(), artists)
    }

    fn of(
        &self,
        event: i64,
        kind: SchemaType,
        title: &str,
        text: Option<&str>,
        artists: impl IntoIterator<Item = i64>,
    ) -> Vec<String> {
        let lines = |s: &String| s.lines().map(str::to_owned).collect();
        if let Some(said) = self.pages.get(&event) {
            return lines(said);
        }
        let plain = genres::printed(kind, &format!("{title}. {}", text.unwrap_or_default()));
        if !plain.is_empty() {
            return plain;
        }
        let mut known = artists.into_iter().filter_map(|a| self.artists.get(&a));
        known.next().map(lines).unwrap_or_default()
    }
}

#[derive(Default)]
pub struct Taste {
    pub learned: Learned,
    genres: Genres,
    /// Looked up once per event, because walls are sorted by them.
    known: Mutex<HashMap<i64, Vec<String>>>,
    alike: Arc<Alike>,
    /// Their answers with the event, by the number of its text in `alike`.
    said: HashMap<usize, Vec<(i64, Like)>>,
}

impl Taste {
    pub async fn load(app: &App, profile: i64, now: DateTime<Utc>) -> Result<Taste> {
        let answers = app.store.answered(profile, LATEST).await?;
        if answers.is_empty() {
            return Ok(Taste::default());
        }
        let genres = Genres::load(app).await?;
        let mut artists: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
        for (event, id, name) in app.store.answered_artists(profile).await? {
            artists.entry(event).or_default().push((id, name));
        }
        let alike = app.similar.alike();
        let mut said: HashMap<usize, Vec<(i64, Like)>> = HashMap::new();
        for a in &answers {
            if let (Some(text), Ok(answer)) = (alike.text(a.event_id), a.answer.parse()) {
                let like = Like {
                    title: a.title.clone(),
                    answer,
                    days_ago: age(now, a.answered_at),
                    much: 1.0,
                };
                said.entry(text).or_default().push((a.event_id, like));
            }
        }
        let given = answers.into_iter().filter_map(|a| {
            let artists = artists.remove(&a.event_id).unwrap_or_default();
            let kind = a.schema_type.0;
            let ids = artists.iter().map(|x| x.0);
            let text = a.description.as_deref();
            Some(Given {
                event: a.event_id,
                answer: a.answer.parse().ok()?,
                days_ago: age(now, a.answered_at),
                to: Traits {
                    kind,
                    genres: genres.of(a.event_id, kind, &a.title, text, ids),
                    venue: Some((a.venue_id, a.venue)),
                    artists,
                },
            })
        });
        Ok(Taste {
            learned: Learned::from(given),
            genres,
            known: Mutex::default(),
            alike,
            said,
        })
    }

    /// `venue`: by its own number, and the name people read.
    pub fn traits(&self, e: &EventRow, venue: Option<&str>) -> Traits {
        Traits {
            kind: e.kind(),
            genres: self.genres_of(e),
            venue: venue.map(|name| (e.venue_id.clone(), name.to_owned())),
            artists: e.artists.iter().map(|a| (a.id, a.name.clone())).collect(),
        }
    }

    /// Does it know events like those they answered?
    pub fn compares(&self) -> bool {
        !self.said.is_empty()
    }

    /// What they answered to other events with a similar text.
    pub fn similar(&self, e: &EventRow) -> Option<Echo> {
        let text = self.alike.text(e.id).filter(|_| !self.said.is_empty())?;
        let likes = self.alike.around(text).flat_map(|(other, much)| {
            let there = self.said.get(&other).map(Vec::as_slice).unwrap_or_default();
            let others = there.iter().filter(|(event, l)| {
                // No to one evening of a series mostly means that evening.
                *event != e.id && !(l.answer == Answer::No && l.title == e.title)
            });
            others.map(move |(_, l)| Like { much, ..l.clone() })
        });
        echo(likes)
    }

    fn genres_of(&self, e: &EventRow) -> Vec<String> {
        if !self.learned.knows_genres() {
            return Vec::new();
        }
        let find = || self.genres.of_event(e);
        match self.known.lock() {
            Ok(mut known) => known.entry(e.id).or_insert_with(find).clone(),
            Err(_) => find(),
        }
    }
}

/// In days.
fn age(now: DateTime<Utc>, then: DateTime<Utc>) -> f64 {
    (now - then).num_hours() as f64 / 24.0
}
