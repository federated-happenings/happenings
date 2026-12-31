//! The back of a poster in Discover: everything that helps to decide, without opening the event.

use super::events::{told, Facts};
use super::series::Strand;
use crate::error::Result;
use crate::labels;
use crate::listen::Play;
use crate::present::{Line, Presenter, World};
use crate::taste::Trade;
use crate::App;
use chrono::{DateTime, NaiveDate, Utc};
use happenings_core::houses::House;
use happenings_core::Answer;
use happenings_store::{EventRow, Role, Venue};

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
    /// Only the page of the event offers to listen.
    pub play: Option<Play>,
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
    /// Heads the list of `acts`.
    pub people: &'static str,
    pub acts: Vec<Act>,
    pub crowd: bool,
    pub venue: Venue,
    pub distance: String,
    pub follows_venue: bool,
    pub map: Option<String>,
    pub organisers: Vec<(String, String)>,
    /// The series it belongs to.
    pub series: Option<Strand>,
    /// The museum this house belongs to.
    pub whole: Option<(String, String)>,
    /// Houses to choose from, and whether we know which one it is.
    pub houses: Vec<House>,
    pub housed: bool,
    /// What they said yes or maybe to on that day.
    pub same_day: Vec<Line>,
    /// What else comes at this venue.
    pub there: Vec<Line>,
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
        let venue = world.place(e).cloned().unwrap_or_default();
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
        let ids: Vec<i64> = people.iter().map(|p| p.0).collect();
        let trades = Trade::known(app, Some(&ids)).await?;
        let mut acts = Vec::new();
        for (id, name, follows) in people {
            let mut about = Vec::new();
            if !crowd {
                let known = trades.get(&id).filter(|t| t.genres != told.genres);
                about.extend(known.map(|t| t.genres.join(", ")));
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
                play: None,
            });
        }

        let same_day = others()
            .filter(|o| {
                !e.is_run() && !o.is_run() && day(o.start_date, tz) == day(e.start_date, tz)
            })
            .filter(|o| matches!(person.answer(o.id), Answer::Yes | Answer::Maybe));
        let same_day = show.lines(same_day);
        let there = others().filter(|o| o.venue_id == e.venue_id && !person.hides(o));
        let mut there = show.lines(there.take(THERE));
        there.iter_mut().for_each(Line::at_home);

        let read = app.store.observations(e.id).await?.into_iter().next();
        let facts = Facts::of(e, tz);
        let part_of = |id: &String| venue.part_of.as_ref() == Some(id);
        let (whole, organisers) = e.organisers.iter().cloned().partition(|o| part_of(&o.0));
        let whole: Vec<_> = whole;
        let family = venue.part_of.as_ref().unwrap_or(&venue.id);
        let mut houses = Vec::new();
        if person.profile.role >= Role::Curator && !e.private() {
            houses = app.store.houses(family).await?;
        }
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
            people: happenings_poster::words::people(e.kind()),
            acts,
            crowd,
            distance: person
                .km(Some(&venue))
                .map(labels::distance)
                .unwrap_or_default(),
            follows_venue: person.follows.venues.contains(&venue.id),
            // The middle of a city is nowhere to go to.
            map: labels::route(&venue).filter(|_| e.spot().is_none()),
            organisers,
            series: Strand::of(app, show, e),
            whole: whole.into_iter().next(),
            houses,
            housed: venue.part_of.is_some() || !e.houses.is_empty(),
            same_day,
            there,
            reasons: {
                let all = person.reasons(e, Some(&venue));
                let mut all: Vec<_> = all.iter().map(|r| person.because(e, r)).collect();
                all.dedup();
                all
            },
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
