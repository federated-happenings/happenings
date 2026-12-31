//! What a person likes, as far as their answers show it: from calendars, from the wall and from
//! the pages of events. The counting is in `core/src/learning.rs`, here it gets its facts.

use crate::genres;
use crate::series::Series;
use crate::similar::Alike;
use crate::App;
use chrono::{DateTime, Utc};
use happenings_core::genre::{self, Heard};
use happenings_core::learning::{Given, Learned, Traits};
use happenings_core::similar::{echo, Echo, Like};
use happenings_core::{Answer, SchemaType};
use happenings_store::{EveningRow, EventRow, Known, Result};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Older answers hardly count anyway.
const LATEST: i64 = 1000;

/// At most so many for one event or one person.
pub const GENRES: usize = 4;

/// Who says what somebody plays or makes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Teller {
    /// Somebody here, by hand (ADR 0055).
    Person,
    MusicBrainz,
    /// Pages about them (ADR 0034).
    Web,
    /// The pages of their own evenings here (ADR 0053).
    Evenings,
}

/// What somebody on stage is known for.
#[derive(Debug, Clone)]
pub struct Trade {
    pub genres: Vec<String>,
    pub from: Teller,
}

/// Which music or art an event is: as its page says, else in plain words of its text, else as
/// the people on stage are known for, else as the other dates of its series (docs/architecture.md, genre inheritance).
#[derive(Default)]
pub struct Genres {
    by_hand: HashMap<i64, String>,
    pages: HashMap<i64, String>,
    artists: HashMap<i64, Trade>,
    series: Arc<Series>,
}

fn lines(s: &str) -> Vec<String> {
    s.lines().map(str::to_owned).collect()
}

/// "Konzert" is no genre, though some pages say so.
fn tells(genre: &str) -> bool {
    genre::known(genre).is_some() || genre::kind(genre).is_none()
}

impl Trade {
    /// Whoever knows them best has the word. What evenings here say comes last, and only what
    /// these name themselves: else people and events would confirm each other in a circle.
    fn of(k: &Known) -> Option<Trade> {
        if let Some(said) = &k.by_hand {
            let (genres, from) = (lines(said), Teller::Person);
            return (!genres.is_empty()).then_some(Trade { genres, from });
        }
        let shown = |all: Vec<String>, from| {
            let genres = genre::together(&[all], false, GENRES);
            (!genres.is_empty()).then_some(Trade { genres, from })
        };
        // On pages stand subjects, too: "Frauen" or "Licht" is no kind of art.
        let fields = lines(&k.fields).into_iter();
        let fields = fields.filter(|f| genre::known(f).is_some()).collect();
        shown(lines(&k.listed), Teller::MusicBrainz)
            .or_else(|| shown(fields, Teller::Web))
            .or_else(|| {
                let said = k.evenings.iter().map(|e| {
                    let mut said = lines(e);
                    said.retain(|g| tells(g));
                    said
                });
                let said: Vec<_> = said.filter(|g| !g.is_empty()).collect();
                let genres = genre::together(&said, true, GENRES);
                let from = Teller::Evenings;
                (!genres.is_empty()).then_some(Trade { genres, from })
            })
    }

    /// Of these artists, or of all.
    pub async fn known(app: &App, of: Option<&[i64]>) -> Result<HashMap<i64, Trade>> {
        let all = app.store.artist_genres(of).await?.into_iter();
        Ok(all.filter_map(|(a, k)| Some((a, Trade::of(&k)?))).collect())
    }
}

/// What the people on stage bring to an event of this kind, and who of them.
pub fn inherited(
    kind: SchemaType,
    artists: impl IntoIterator<Item = i64>,
    known: &HashMap<i64, Trade>,
) -> (Vec<String>, Vec<i64>) {
    let mut lists = Vec::new();
    let mut who = Vec::new();
    for a in artists {
        let own = known.get(&a).map(|t| t.genres.iter());
        let own: Vec<String> = own
            .into_iter()
            .flatten()
            .map(|g| genre::at(g, kind).to_owned())
            .filter(|g| genre::suits(g, kind))
            .collect();
        if !own.is_empty() {
            lists.push(own);
            who.push(a);
        }
    }
    (genre::together(&lists, false, GENRES), who)
}

/// Does an event with these genres need those of its artists?
pub fn bare(genres: &[String]) -> bool {
    !genres.iter().any(|g| tells(g))
}

/// The genres an event names itself, from its page (one per line) or in its text.
fn own(page: Option<&str>, kind: SchemaType, title: &str, text: Option<&str>) -> Vec<String> {
    match page.filter(|p| !p.is_empty()) {
        Some(said) => lines(said),
        None => genres::printed(kind, &format!("{title}. {}", text.unwrap_or_default())),
    }
}

/// The genres an evening names itself, without those that only say what kind of evening it is.
pub fn own_genres(e: &EveningRow) -> Vec<String> {
    if e.by_hand {
        return lines(&e.genres);
    }
    let kind = e.schema_type.0;
    let own = lines(&last_words(e)).into_iter().filter(|g| tells(g));
    own.map(|g| genre::at(&g, kind).to_owned()).collect()
}

/// What to keep of an event that is forgotten.
pub fn last_words(e: &EveningRow) -> String {
    if e.by_hand {
        return e.genres.clone();
    }
    let text = e.description.as_deref();
    own(Some(&e.genres), e.schema_type.0, &e.title, text).join("\n")
}

impl Genres {
    pub async fn load(app: &App) -> Result<Genres> {
        Ok(Genres {
            by_hand: app.store.event_genres().await?,
            pages: app.store.researched_genres().await?,
            artists: Trade::known(app, None).await?,
            series: app.series.now(),
        })
    }

    pub fn of_event(&self, e: &EventRow) -> Vec<String> {
        let artists = e.artists.iter().map(|a| a.id);
        let houses = houses(e);
        self.of(
            e.id,
            e.kind(),
            &e.title,
            e.description.as_deref(),
            artists,
            houses,
        )
    }

    fn of<'a>(
        &self,
        event: i64,
        kind: SchemaType,
        title: &str,
        text: Option<&str>,
        artists: impl IntoIterator<Item = i64>,
        houses: impl IntoIterator<Item = &'a str>,
    ) -> Vec<String> {
        if let Some(said) = self.by_hand.get(&event) {
            return lines(said);
        }
        let page = self.pages.get(&event).map(String::as_str);
        let said = own(page, kind, title, text);
        let others = || {
            let theirs = inherited(kind, artists, &self.artists).0;
            match theirs.is_empty() {
                true => self.series.genres(houses, title, kind).map(|s| s.0),
                false => Some(theirs),
            }
        };
        settled(said, || others().unwrap_or_default()).0
    }
}

/// Where an event may be part of a series: at its venue, or with whoever organises it.
pub fn houses(e: &EventRow) -> impl Iterator<Item = &str> {
    let organisers = e.organisers.iter().map(|o| o.0.as_str());
    std::iter::once(e.venue_id.as_str()).chain(organisers)
}

/// An event's own genres, or else those of others, and whether they are its own.
fn settled(own: Vec<String>, others: impl FnOnce() -> Vec<String>) -> (Vec<String>, bool) {
    if !bare(&own) {
        return (own, true);
    }
    let others = others();
    match others.is_empty() {
        true => (own, true),
        false => (others, false),
    }
}

/// All evenings, coming and past, with their genres: of one venue and its houses, of one
/// organiser, or of all.
async fn listen(
    app: &App,
    venue: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Vec<(EveningRow, Heard)>> {
    let known = Trade::known(app, None).await?;
    let series = app.series.now();
    let heard = |e: EveningRow| {
        let kind = e.schema_type.0;
        let said = own_genres(&e);
        let own = e.by_hand || !said.is_empty();
        let genres = match own {
            true => said,
            false => match inherited(kind, e.artists(), &known).0 {
                none if none.is_empty() => {
                    let series = series.genres(e.houses(), &e.title, kind);
                    series.map(|s| s.0).unwrap_or_default()
                }
                theirs => theirs,
            },
        };
        let heard = Heard {
            days_ago: age(now, e.day),
            title: e.title.clone(),
            genres: genre::together(&[genres], false, GENRES),
            own,
        };
        (e, heard)
    };
    let all = app.store.evenings(venue).await?;
    Ok(all.into_iter().map(heard).collect())
}

/// Everything we know of, by venue and by organiser.
pub async fn heard(app: &App, now: DateTime<Utc>) -> Result<HashMap<String, Vec<Heard>>> {
    let unfit = app.store.unfit_genres().await?;
    let mut all: HashMap<String, Vec<Heard>> = HashMap::new();
    for (e, h) in listen(app, None, now).await? {
        for id in e.houses() {
            let heard = fitting(h.clone(), unfit.get(id));
            all.entry(id.to_owned()).or_default().push(heard);
        }
    }
    Ok(all)
}

/// The evenings of a venue and its houses, or of an organiser. See [`genre::usual`].
pub async fn heard_at(app: &App, venue: &str, now: DateTime<Utc>) -> Result<Vec<Heard>> {
    let all = listen(app, Some(venue), now).await?;
    let unfit = app.store.unfit_genres().await?.remove(venue);
    let all = all.into_iter();
    Ok(all.map(|(_, h)| fitting(h, unfit.as_ref())).collect())
}

/// Without the genres somebody said do not fit this venue, nor parts of them.
fn fitting(mut heard: Heard, unfit: Option<&Vec<String>>) -> Heard {
    for u in unfit.into_iter().flatten() {
        heard.genres.retain(|g| !genre::within(g, u));
    }
    heard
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
                    liked: a.liked,
                    days_ago: age(now, a.answered_at),
                    much: 1.0,
                };
                said.entry(text).or_default().push((a.event_id, like));
            }
        }
        let given = answers.into_iter().filter_map(|a| {
            let artists = artists.remove(&a.event_id).unwrap_or_default();
            let kind = a.schema_type.0;
            let house = a.venue_id.clone();
            let ids = artists.iter().map(|x| x.0);
            let text = a.description.as_deref();
            Some(Given {
                event: a.event_id,
                answer: a.answer.parse().ok()?,
                liked: a.liked,
                days_ago: age(now, a.answered_at),
                to: Traits {
                    kind,
                    genres: genres.of(a.event_id, kind, &a.title, text, ids, [house.as_str()]),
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
                *event != e.id
                    && !(l.answer == Answer::No && l.liked.is_none() && l.title == e.title)
            });
            others.map(move |(_, l)| Like { much, ..l.clone() })
        });
        echo(likes)
    }

    /// How much the texts of two events are alike, if the model finds them so.
    pub fn alike(&self, a: i64, b: i64) -> Option<f64> {
        let (a, b) = (self.alike.text(a)?, self.alike.text(b)?);
        let mut around = self.alike.around(a);
        around.find(|(text, _)| *text == b).map(|t| t.1)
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
