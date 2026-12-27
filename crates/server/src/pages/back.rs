//! The back of a poster in Discover: everything that helps to decide, without opening the event.

use super::events::{told, Facts};
use crate::error::Result;
use crate::labels;
use crate::present::{Presenter, World};
use crate::App;
use chrono::{DateTime, NaiveDate, Utc};
use happenings_core::Answer;
use happenings_store::{EventRow, Venue};

/// More names than this are only listed.
const PEOPLE: usize = 12;
/// Other events of the venue, at most.
const THERE: usize = 3;

/// Somebody on the bill.
pub struct Act {
    pub id: i64,
    pub name: String,
    pub follows: bool,
    /// Genres, whether they saw them, and where else they play.
    pub about: Vec<String>,
}

/// Another event, as a link with small print.
pub struct Also {
    pub id: i64,
    pub title: String,
    pub when: String,
}

#[derive(Default)]
pub struct Back {
    pub genres: Vec<String>,
    /// "in 18 Tagen" and the date.
    pub day: (String, String),
    pub facts: Facts,
    /// The sheet beside it says all of `facts`, so they are for phones only.
    pub known: bool,
    /// Rounds of the sale that are not over.
    pub sales: Vec<(String, Option<String>)>,
    pub text: Option<String>,
    pub acts: Vec<Act>,
    pub crowd: bool,
    pub venue: Venue,
    pub distance: String,
    pub follows_venue: bool,
    pub map: Option<String>,
    pub organisers: Vec<(String, String)>,
    /// What they said yes or maybe to on that day.
    pub same_day: Vec<Also>,
    /// What else comes at this venue.
    pub there: Vec<Also>,
    pub reasons: Vec<String>,
    pub tickets: Option<String>,
    pub website: Option<String>,
    /// Where it was read, and when.
    pub source: Option<(String, String)>,
}

fn day(t: DateTime<Utc>, tz: chrono_tz::Tz) -> NaiveDate {
    t.with_timezone(&tz).date_naive()
}

impl Back {
    pub async fn of(app: &App, show: &Presenter<'_>, e: &EventRow) -> Result<Back> {
        let (world, person, tz): (&World, _, _) = (show.world, show.person, show.tz);
        let now = Utc::now();
        let told = told(app, e).await?;
        let venue = world.venue(&e.venue_id).cloned().unwrap_or_default();
        let when = |o: &EventRow| {
            let date = labels::date(o.start_date, tz);
            match o.all_day || o.is_run() {
                true => date,
                false => format!("{date} {}", labels::time(o.start_date, tz)),
            }
        };
        let place = |o: &EventRow| world.venue(&o.venue_id).map(|v| v.name.clone());
        let others = || {
            let coming = world.events.iter().filter(|o| o.id != e.id);
            coming.filter(|o| !o.cancelled() && o.start_date > now)
        };

        let people = person.artists(e);
        let crowd = people.len() > PEOPLE;
        let mut acts = Vec::new();
        for (id, name, follows) in people {
            let mut about = Vec::new();
            if !crowd {
                let known = app.store.artist_match(id).await?;
                let genres = known.map(|m| m.genres.lines().collect::<Vec<_>>().join(", "));
                about.extend(genres.filter(|g| !g.is_empty() && *g != told.genres.join(", ")));
                if person.saw.iter().any(|s| s.1 == id) {
                    about.push("Schon gesehen".into());
                }
                let next = others().find(|o| o.artists.iter().any(|a| a.id == id));
                about.extend(next.map(|o| match place(o) {
                    Some(at) => format!("Auch {}, {at}", when(o)),
                    None => format!("Auch {}", when(o)),
                }));
            }
            acts.push(Act {
                id,
                name,
                follows,
                about,
            });
        }

        let also = |o: &EventRow, small: String| Also {
            id: o.id,
            title: show.poster(o).first(3),
            when: small,
        };
        let same_day = others()
            .filter(|o| {
                !e.is_run() && !o.is_run() && day(o.start_date, tz) == day(e.start_date, tz)
            })
            .filter_map(|o| {
                let said = match person.answer(o.id) {
                    Answer::Yes => "Dabei",
                    Answer::Maybe => "Vielleicht",
                    _ => return None,
                };
                let parts = [
                    Some(said.to_owned()),
                    (!o.all_day)
                        .then_some(o.start_date)
                        .map(|t| labels::time(t, tz)),
                    place(o),
                ];
                Some(also(
                    o,
                    parts.into_iter().flatten().collect::<Vec<_>>().join(", "),
                ))
            })
            .collect();
        let there = others()
            .filter(|o| o.venue_id == e.venue_id && !person.hides(o))
            .take(THERE)
            .map(|o| also(o, when(o)))
            .collect();

        let read = app.store.observations(e.id).await?.into_iter().next();
        let facts = Facts::of(e, tz);
        Ok(Back {
            genres: told.genres,
            day: (
                labels::until(day(e.start_date, tz), day(now, tz)),
                labels::date(e.start_date, tz),
            ),
            known: facts.on_the_sheet(),
            facts,
            sales: e
                .sales
                .iter()
                .filter(|s| !s.over(now))
                .map(|s| (labels::sale(s, now, tz), s.note.clone()))
                .collect(),
            text: told.text,
            acts,
            crowd,
            distance: person
                .km(Some(&venue))
                .map(labels::distance)
                .unwrap_or_default(),
            follows_venue: person.follows.venues.contains(&venue.id),
            map: labels::route(&venue),
            organisers: e.organisers.clone(),
            same_day,
            there,
            reasons: person
                .reasons(e, Some(&venue))
                .iter()
                .map(|r| labels::cause(&r.cause, e.kind()))
                .collect(),
            tickets: e.ticket_url.clone(),
            website: e.url.clone(),
            source: read.map(|o| {
                let link = happenings_core::web_url(&o.source);
                let host =
                    link.and_then(|u| url::Url::parse(&u).ok()?.host_str().map(str::to_owned));
                (host.unwrap_or(o.source), labels::ago(o.observed_at))
            }),
            venue,
        })
    }
}
