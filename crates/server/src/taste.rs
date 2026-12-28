//! What a person likes, as far as their answers show it: from calendars, from the wall and from
//! the pages of events. The counting is in `core/src/learning.rs`, here it gets its facts.

use crate::genres;
use crate::App;
use chrono::{DateTime, Utc};
use happenings_core::learning::{Given, Learned, Traits};
use happenings_core::SchemaType;
use happenings_store::{EventRow, Result};
use std::collections::HashMap;
use std::sync::Mutex;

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
        let given = answers.into_iter().filter_map(|a| {
            let artists = artists.remove(&a.event_id).unwrap_or_default();
            let kind = a.schema_type.0;
            let ids = artists.iter().map(|x| x.0);
            let text = a.description.as_deref();
            Some(Given {
                event: a.event_id,
                answer: a.answer.parse().ok()?,
                days_ago: (now - a.answered_at).num_hours() as f64 / 24.0,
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
