//! Turns stored facts into what hangs on the wall: which events, how large, and why.
//!
//! [`Ticket`] and [`Line`] are components: a struct plus a template under `templates/components`.
//! Every page and every partial answer uses the same ones.

use crate::area::{Area, Spot};
use crate::listens::Ears;
use crate::plugins::{self, Badge};
use crate::taste::Taste;
use crate::{labels, App};
use askama::filters::HtmlSafe;
use askama::Template;
use chrono::{DateTime, Datelike, Days, Duration, NaiveDate, Utc};
use chrono_tz::Tz;
use happenings_core::billing::billing;
use happenings_core::geo::{self, Point};
use happenings_core::look::{self, Face};
use happenings_core::motif::Piece;
use happenings_core::scoring::{self, Cause, Reason, Signals, Weights};
use happenings_core::{Answer, Sale, SchemaType};
use happenings_store::{City, EventRow, FollowedSeries, Follows, Mute, Profile, Result, Venue};
use std::collections::{HashMap, HashSet};

/// Followed artists may play further away than the everyday radius.
pub const ARTIST_RADIUS_KM: f64 = 40.0;

/// What belongs to another city, unless somebody chose otherwise.
pub const CITY_RADIUS_KM: f64 = 15.0;

/// So long an event counts as new.
const FRESH_DAYS: i64 = 3;
/// So long the wall asks how an evening was. Under "Dabei" they can say it later, too.
const ASK_DAYS: i64 = 7;
/// Sheets of one venue, as long as others have something too. By day: on that day.
const PER_VENUE: usize = 2;
/// So many sheets hang before no further day is begun.
pub const SHEETS: usize = 16;
/// With fewer than this many, days further away hang as well.
const FEW: usize = 4;
/// Sheets on the pages that have only a few to show.
const SAMPLES: usize = 8;

/// Somebody they follow, or a followed venue with a kind they nearly always say yes to.
const WORTH_IT: f64 = 36.0;

/// All upcoming events and all venues one person may see. Small enough to load for every request.
pub struct World {
    pub events: Vec<EventRow>,
    pub venues: HashMap<String, Venue>,
    /// Events of organisers who only say the city: the organiser, but there. And those in
    /// several houses of a venue: the venue, with their names.
    places: HashMap<i64, Venue>,
    /// What plugins put on the sheets.
    badges: HashMap<i64, Vec<Badge>>,
}

impl World {
    /// For one person. `None`: only what everybody here may see.
    pub async fn load(app: &App, profile: Option<i64>) -> Result<World> {
        let venues = app.store.venues_for(profile).await?;
        let venues: HashMap<_, _> = venues.into_iter().map(|v| (v.id.clone(), v)).collect();
        let events = app.store.upcoming_for(Utc::now(), profile).await?;
        let places = events.iter();
        Ok(World {
            places: places
                .filter_map(|e| {
                    let venue = venues.get(&e.venue_id)?;
                    Some((e.id, in_city(e, venue).or_else(|| in_houses(e, venue))?))
                })
                .collect(),
            events,
            venues,
            badges: plugins::badges(app).await.unwrap_or_else(|e| {
                tracing::error!("badges: {e:#}");
                HashMap::new()
            }),
        })
    }

    /// Where an event is.
    pub fn place(&self, e: &EventRow) -> Option<&Venue> {
        self.places.get(&e.id).or_else(|| self.venue(&e.venue_id))
    }

    pub fn venue(&self, id: &str) -> Option<&Venue> {
        self.venues.get(id)
    }

    /// A city where something is on, by its name in an address: the middle of what is there.
    pub fn city(&self, slug: &str) -> Option<City> {
        let there = self.events.iter().filter_map(|e| self.place(e));
        let there: Vec<_> = there
            .filter(|v| !v.city.is_empty() && crate::pages::slug(&v.city) == slug)
            .filter_map(|v| Some((&v.city, v.point()?)))
            .collect();
        let n = there.len() as f64;
        Some(City {
            name: there.first()?.0.clone(),
            lat: there.iter().map(|t| t.1.lat).sum::<f64>() / n,
            lon: there.iter().map(|t| t.1.lon).sum::<f64>() / n,
            radius_km: CITY_RADIUS_KM,
            ..City::default()
        })
    }
}

/// Does it hang on the wall of this city?
pub fn lies_in(city: &City, venue: Option<&Venue>) -> bool {
    let Some(v) = venue else { return false };
    let middle = Point {
        lat: city.lat,
        lon: city.lon,
    };
    match v.point() {
        Some(at) => geo::distance_km(middle, at) <= city.radius_km,
        None => v.city.to_lowercase() == city.name.to_lowercase(),
    }
}

/// The organiser as a place in the city of this event, if nobody knows the hall.
fn in_city(e: &EventRow, organiser: &Venue) -> Option<Venue> {
    let l = e.spot()?;
    Some(Venue {
        address: String::new(),
        city: l.city,
        lat: Some(l.at.lat),
        lon: Some(l.at.lon),
        region: String::new(),
        state: l.state,
        country: l.country,
        ..organiser.clone()
    })
}

fn in_houses(e: &EventRow, whole: &Venue) -> Option<Venue> {
    (!e.houses.is_empty()).then(|| Venue {
        name: format!("{}, {}", whole.name, e.houses),
        ..whole.clone()
    })
}

pub fn is_free(e: &EventRow) -> bool {
    e.price.as_deref().is_some_and(|p| {
        let p = p.to_lowercase();
        p.starts_with("frei") || p.starts_with("hut")
    })
}

/// A profile with everything that influences what it sees.
pub struct Person {
    pub profile: Profile,
    pub follows: Follows,
    pub answers: HashMap<i64, Answer>,
    pub weights: Weights,
    pub mutes: Vec<Mute>,
    /// Events they have a ticket for.
    pub tickets: HashSet<i64>,
    /// Where they were, exhibitions and evenings, and whether they liked it.
    pub seen: HashMap<i64, Option<bool>>,
    liked_places: HashMap<String, i64>,
    /// Whom they saw at which event: (event, artist).
    pub saw: HashSet<(i64, i64)>,
    /// The city they are looking at, instead of home.
    visiting: Option<City>,
    /// How far they look around. Only where they browse: everything else keeps to the radius.
    area: Area,
    pub taste: Taste,
    ears: Ears,
    /// Event → friends who go there: id and name.
    company: HashMap<i64, Vec<(i64, String)>>,
    /// Event → how many more go there, without names.
    crowds: HashMap<i64, i64>,
}

impl Person {
    pub async fn load(app: &App, profile: Profile) -> Result<Person> {
        let id = profile.id;
        let mut company: HashMap<_, Vec<_>> = HashMap::new();
        for g in app.store.company(id, Utc::now()).await? {
            let there = company.entry(g.event_id).or_default();
            there.push((g.friend_id, g.name));
        }
        Ok(Person {
            company,
            crowds: app.store.crowds(id, Utc::now()).await?,
            follows: app.store.follows(id).await?,
            answers: app.store.answers(id).await?,
            weights: app.store.weights(id).await?,
            mutes: app.store.mutes(id).await?,
            tickets: app.store.purchases(id).await?,
            seen: app.store.seen(id).await?,
            saw: app.store.saw(id).await?,
            liked_places: app.store.liked_places(id).await?,
            visiting: None,
            area: Area::Near,
            ears: Ears::load(app, id).await?,
            taste: Taste::load(app, id, Utc::now()).await?,
            profile,
        })
    }

    pub fn answer(&self, event: i64) -> Answer {
        self.answers.get(&event).copied().unwrap_or_default()
    }

    /// Friends who go there and let them know.
    pub fn company(&self, event: i64) -> Vec<&str> {
        let there = self.company.get(&event).into_iter().flatten();
        there.map(|f| f.1.as_str()).collect()
    }

    /// How many others go, friends among them. `None` if that would tell who (ADR 0061).
    fn crowd(&self, e: &EventRow) -> Option<usize> {
        let more = self.crowds.get(&e.id).filter(|_| !e.cancelled())?;
        Some(self.company(e.id).len() + *more as usize)
    }

    /// "7 gehen hin", and without a number "Jana geht hin". `None` if there is nothing to say.
    pub fn who_goes(&self, e: &EventRow) -> Option<String> {
        let names = self.company(e.id);
        match self.crowd(e) {
            Some(n) => Some(format!("{n} gehen hin")),
            None => (!names.is_empty()).then(|| labels::company(&names)),
        }
    }

    /// Why an event is here, in words. Next to a number friends have no names either.
    pub fn because(&self, e: &EventRow, r: &Reason) -> String {
        match r.cause {
            Cause::FriendGoes(_) if self.crowd(e).is_some() => {
                "Jemand von deinen Leuten geht hin.".into()
            }
            _ => labels::cause(&r.cause),
        }
    }

    /// The same person in another city, by its name in an address: one of theirs, or any where
    /// something is on.
    pub fn visit(&mut self, world: &World, slug: &str) -> Option<City> {
        let mut theirs = self.profile.settings.elsewhere.iter();
        let saved = theirs.find(|c| crate::pages::slug(&c.name) == slug);
        self.visiting = Some(saved.cloned().or_else(|| world.city(slug))?);
        self.visiting.clone()
    }

    /// From now on as far as they chose on the wall.
    pub fn look_around(&mut self) {
        self.area = Area::of(&self.profile.settings);
    }

    /// Do they have a ticket? `None` if it does not take one.
    pub fn ticket(&self, e: &EventRow) -> Option<bool> {
        let bought = self.tickets.contains(&e.id);
        let sold =
            e.ticket_url.is_some() || !e.sales.is_empty() || (e.price.is_some() && !is_free(e));
        (bought || (sold && !e.cancelled())).then_some(bought)
    }

    /// The sale this person should not miss: they want to go, or follow who plays or whoever
    /// invites to a festival, and have no ticket yet.
    pub fn sale<'e>(&self, e: &'e EventRow, now: DateTime<Utc>) -> Option<&'e Sale> {
        let follows = |id: &String| self.follows.venues.contains(id);
        let wants = match self.answer(e.id) {
            Answer::Yes | Answer::Maybe => true,
            Answer::No => false,
            Answer::Open => {
                let artists = &self.follows.artists;
                e.artists.iter().any(|a| artists.contains(&a.id))
                    || self.series(e).is_some()
                    || e.kind() == SchemaType::Festival
                        && (follows(&e.venue_id)
                            || e.organisers
                                .iter()
                                .chain(&e.floors)
                                .any(|(id, _)| follows(id)))
            }
        };
        if !wants || e.cancelled() || self.tickets.contains(&e.id) {
            return None;
        }
        e.sales.iter().find(|s| !s.over(now))
    }

    /// What hides this event. Whoever said yes to it still sees it.
    pub fn muted(&self, e: &EventRow) -> Option<&Mute> {
        if matches!(self.answer(e.id), Answer::Yes | Answer::Maybe) {
            return None;
        }
        self.mutes.iter().find(|m| m.hides(e))
    }

    /// Has no place on their wall: hidden, or an exhibition they have seen.
    pub fn hides(&self, e: &EventRow) -> bool {
        self.muted(e).is_some() || self.seen.contains_key(&e.id)
    }

    /// Who plays: id, name and whether this person follows them. Those come first.
    pub fn artists(&self, e: &EventRow) -> Vec<(i64, String, bool)> {
        let mut all: Vec<_> = e
            .artists
            .iter()
            .map(|a| (a.id, a.name.clone(), self.follows.artists.contains(&a.id)))
            .collect();
        all.sort_by_key(|a| !a.2);
        all
    }

    /// Saw them on stage, and not only on evenings that were no good.
    fn liked_to_see(&self, artist: i64) -> bool {
        let mut at = self.saw.iter().filter(|s| s.1 == artist);
        at.any(|s| self.seen.get(&s.0) != Some(&Some(false)))
    }

    /// Where they were lately and have not said how it was, the last one first. Exhibitions are
    /// asked about under "Museen".
    pub fn how_was_it<'e>(&self, been: &'e [EventRow], now: DateTime<Utc>) -> Option<&'e EventRow> {
        let asks = |e: &&EventRow| {
            e.kind() != SchemaType::ExhibitionEvent
                && e.ends() > now - Duration::days(ASK_DAYS)
                && !self.seen.contains_key(&e.id)
        };
        been.iter().find(asks)
    }

    /// `None` if either side has no coordinates.
    pub fn km(&self, venue: Option<&Venue>) -> Option<f64> {
        let s = &self.profile.settings;
        let from = match &self.visiting {
            Some(c) => Point {
                lat: c.lat,
                lon: c.lon,
            },
            None => Point {
                lat: s.lat?,
                lon: s.lon?,
            },
        };
        Some(geo::distance_km(from, venue?.point()?))
    }

    /// Outside the radius, but in the area they chose.
    fn looks_beyond(&self, venue: Option<&Venue>) -> bool {
        let far = |km| km > self.profile.settings.radius_km;
        self.area > Area::Near && self.visiting.is_none() && self.km(venue).is_some_and(far)
    }

    /// How far it is. Outside their radius the city says more, if they look around that far.
    fn whereabouts(&self, venue: Option<&Venue>) -> String {
        let km = self.km(venue).map(labels::distance).unwrap_or_default();
        match venue.map(|v| v.city.as_str()).unwrap_or_default() {
            "" => km,
            city if self.looks_beyond(venue) => city.to_owned(),
            _ => km,
        }
    }

    pub fn reasons(&self, e: &EventRow, venue: Option<&Venue>) -> Vec<Reason> {
        // Hearts and evenings that were already say it, and louder.
        let said = |id: i64| self.follows.artists.contains(&id) || self.liked_to_see(id);
        let mut traits = self.taste.traits(e, venue.map(|v| v.name.as_str()));
        traits.artists.retain(|a| !said(a.0));
        let signals = Signals {
            venue: venue.map(|v| (v.id.clone(), v.name.clone())),
            liked_here: match e.kind() {
                SchemaType::ExhibitionEvent => {
                    self.liked_places.get(&e.venue_id).copied().unwrap_or(0)
                }
                _ => 0,
            },
            follows_venue: self.follows.venues.contains(&e.venue_id),
            artists_followed: e
                .artists
                .iter()
                .filter(|a| self.follows.artists.contains(&a.id))
                .map(|a| (a.id, a.name.clone()))
                .collect(),
            artists_seen: e
                .artists
                .iter()
                .filter(|a| !self.follows.artists.contains(&a.id))
                .filter(|a| self.liked_to_see(a.id))
                .map(|a| (a.id, a.name.clone()))
                .collect(),
            artists_heard: e
                .artists
                .iter()
                .filter(|a| !self.follows.artists.contains(&a.id))
                .filter_map(|a| Some((a.id, a.name.clone(), self.ears.hear(a)?)))
                .collect(),
            series_followed: self.series(e).map(|s| (s.id, s.words.clone())),
            organisers_followed: e
                .organisers
                .iter()
                .filter(|(id, _)| self.follows.venues.contains(id))
                // Whoever follows the house and the museum follows one thing.
                .filter(|(id, _)| {
                    let whole = venue.and_then(|v| v.part_of.as_ref()) == Some(id);
                    !(whole && self.follows.venues.contains(&e.venue_id))
                })
                .cloned()
                .chain(self.floors(e))
                .collect(),
            friends: self.company.get(&e.id).cloned().unwrap_or_default(),
            answers: self.taste.learned.about(e.id, &traits),
            similar: self.taste.similar(e),
            // Nobody walks from the middle of a city they visit, and whoever wants to see the
            // whole country does not mind the distance.
            km: self
                .km(venue)
                .filter(|_| self.visiting.is_none() && self.area <= Area::Near),
            radius_km: self.profile.settings.radius_km,
        };
        scoring::reasons(&signals, &self.weights)
    }

    /// The floors of this event they follow. Following the venue says it already.
    fn floors(&self, e: &EventRow) -> Vec<(String, String)> {
        if self.follows.venues.contains(&e.venue_id) {
            return Vec::new();
        }
        let ours = e.floors.iter();
        let ours = ours.filter(|(id, _)| self.follows.venues.contains(id));
        ours.cloned().collect()
    }

    pub fn score(&self, e: &EventRow, venue: Option<&Venue>) -> f64 {
        scoring::score(&self.reasons(e, venue))
    }

    /// The series this event belongs to, if they follow it.
    pub fn series(&self, e: &EventRow) -> Option<&FollowedSeries> {
        self.follows.series.iter().find(|s| s.has(e))
    }

    /// An artist, a series or an organiser. Not a venue: that is always at the same distance.
    fn follows_somebody(&self, e: &EventRow, venue: Option<&Venue>) -> bool {
        let whole = venue.and_then(|v| v.part_of.as_ref());
        let organisers = e.organisers.iter().map(|o| &o.0);
        let organisers = organisers.filter(|id| Some(*id) != whole);
        let mut organisers = organisers.chain(e.spot().map(|_| &e.venue_id));
        organisers.any(|id| self.follows.venues.contains(id))
            || e.artists
                .iter()
                .any(|a| self.follows.artists.contains(&a.id))
            || self.series(e).is_some()
    }

    /// What the wall is for: whatever they follow, where friends go, what they or their circles
    /// entered and what they have answered.
    pub fn chose(&self, e: &EventRow) -> bool {
        self.follows.venues.contains(&e.venue_id)
            || !self.floors(e).is_empty()
            // Also the museum a house belongs to.
            || e.organisers.iter().any(|(id, _)| self.follows.venues.contains(id))
            || e.artists.iter().any(|a| self.follows.artists.contains(&a.id))
            || self.series(e).is_some()
            || self.company.contains_key(&e.id)
            || e.profile_id == Some(self.profile.id)
            || e.circle.is_some()
            || matches!(self.answer(e.id), Answer::Yes | Answer::Maybe)
    }

    /// Within reach, not hidden and still without an answer.
    pub fn may_see(&self, e: &EventRow, venue: Option<&Venue>) -> bool {
        !e.cancelled()
            && self.answer(e.id) == Answer::Open
            && self.in_reach(e, venue)
            && !self.hides(e)
    }

    /// How many events they have said something about.
    pub fn answered(&self) -> usize {
        self.answers
            .values()
            .filter(|a| **a != Answer::Open)
            .count()
    }

    pub fn follows_nothing(&self) -> bool {
        let f = &self.follows;
        f.venues.is_empty() && f.artists.is_empty() && f.series.is_empty()
    }

    /// Within the radius, or somebody they follow not too far away. Unknown distance counts as
    /// near, unless the venue says that it is in another of their cities. An organiser on the
    /// road could be anywhere, so without a city that is only for those who follow it.
    pub fn in_reach(&self, e: &EventRow, venue: Option<&Venue>) -> bool {
        self.within(self.area, e, venue)
    }

    /// Would it hang on their wall at home, if they looked around this far?
    pub fn at_home(&self, area: Area, e: &EventRow, venue: Option<&Venue>) -> bool {
        match self.visiting {
            // Distances are those from there.
            Some(_) => venue.is_some_and(|v| area.holds(&self.profile.settings, Spot::from(v))),
            None => self.within(area, e, venue),
        }
    }

    fn within(&self, area: Area, e: &EventRow, venue: Option<&Venue>) -> bool {
        // Its office says nothing about the evening.
        if e.is_nowhere() {
            let anywhere = self.visiting.is_none() && area != Area::City;
            return anywhere && (self.chose(e) || self.profile.settings.lat.is_none());
        }
        if let Some(c) = &self.visiting {
            return lies_in(c, venue);
        }
        let km = self.km(venue);
        let s = &self.profile.settings;
        let inside = venue.is_some_and(|v| area.holds(s, Spot::from(v)));
        if inside || area == Area::City {
            return inside;
        }
        if km.is_none() && s.elsewhere.iter().any(|c| lies_in(c, venue)) {
            return false;
        }
        km.is_none_or(|km| {
            km <= self.profile.settings.radius_km
                || (km <= ARTIST_RADIUS_KM && self.follows_somebody(e, venue))
        })
    }
}

/// Sheet sizes (DESIGN.md). Every wall hangs A6, the one sheet of an event is A4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    A4,
    A6,
}

impl Size {
    pub fn as_str(self) -> &'static str {
        match self {
            Size::A4 => "a4",
            Size::A6 => "a6",
        }
    }

    pub fn parse(s: &str) -> Size {
        match s {
            "a4" => Size::A4,
            _ => Size::A6,
        }
    }
}

/// How wide the headline is on one line, on two …
fn widths(p: &Poster, head: &[String]) -> Vec<(usize, f32)> {
    let parts: Vec<&str> = head.iter().map(String::as_str).collect();
    // Names are not hyphenated.
    let long = if p.names.is_empty() { 14 } else { 20 };
    happenings_poster::widths(p.face.parse().unwrap_or_default(), &parts, long)
}

/// Roughly the font size of a headline above small print on A6, in parts of the sheet's width.
fn small_size(p: &Poster, head: &[String]) -> f32 {
    widths(p, head)
        .into_iter()
        .map(|(n, w)| (0.87 / w).min(0.36 / n as f32))
        .fold(0.0, f32::max)
}

/// What tickets, timetable rows and calendar slips have in common.
#[derive(Debug, Clone, Default)]
pub struct Poster {
    pub id: i64,
    pub title: String,
    /// The people, if they are the headline (`billing`). The title is the small print then.
    pub names: Vec<String>,
    /// People the title does not name, if the title is the headline.
    pub with: Vec<String>,
    pub venue: String,
    pub kind: &'static str,
    pub icon: &'static str,
    pub stock: &'static str,
    pub answer: &'static str,
    pub cancelled: bool,
    pub distance: String,
    pub price: String,
    /// "Sa 26.12.", or "ab 3.1." and later "bis 14.2." for a run.
    pub date: String,
    pub time: String,
    /// Old date and time, if the event moved.
    pub was: Option<String>,
    /// Typeface of the title (look::Face).
    pub face: &'static str,
    /// Prints the venue's mark instead of its name: a style with its address and shape.
    pub mark: Option<String>,
    /// Inline style: guest colours.
    pub style: String,
    /// Drawn behind the text of a sheet: inline SVG, or empty.
    pub motif: String,
    /// Became known here a moment ago, see [`Presenter::fresh`].
    pub fresh: bool,
    /// What plugins say about it, in a word.
    pub badges: Vec<Badge>,
}

/// The shapes behind an event's poster, and their second colour (ADR 0031).
pub fn motif(e: &EventRow) -> (Vec<Piece>, Option<&str>) {
    if let Some(p) = e.print() {
        return (p.motif.clone(), Some(&p.accent));
    }
    let throw = match e.motif.as_deref() {
        Some("-") => return (Vec::new(), None),
        n => n.and_then(|n| n.parse().ok()).unwrap_or(0),
    };
    let names: Vec<String> = e.artists.iter().map(|a| a.name.clone()).collect();
    let made = happenings_poster::motif::invent(&names, &e.title, e.kind().stock(), throw);
    (made, None)
}

/// Square marks are drawn higher than long ones, so both are equally present.
pub fn mark(v: &Venue) -> Option<String> {
    Some(mark_style(&v.id, v.mark.as_ref()?, v.mark_ratio?))
}

pub fn mark_style(venue: &str, hash: &str, ratio: f64) -> String {
    let scale = (3.2 / ratio).sqrt().clamp(0.85, 1.7);
    format!("--mark:url(/ort/{venue}/zeichen.png?v={hash});--mr:{ratio:.3};--ms:{scale:.2}")
}

/// The shapes a venue or an artist wears, thrown from the name alone.
pub fn emblem(name: &str, paper: Option<&str>, ink: Option<&str>, quiet: bool) -> String {
    if quiet {
        return String::new();
    }
    let pieces = happenings_poster::motif::invent(&[], name, None, 0);
    match paper.filter(|p| look::is_colour(p)) {
        Some(p) => happenings_poster::motif::draw(&pieces, p, &look::readable_ink(p, ink), None),
        None => happenings_poster::motif::draw(&pieces, "#ffffff", "#000000", None)
            .replace("#000000", "currentColor"),
    }
}

impl Poster {
    /// `host` is the artist on whose own page this hangs. Everybody knows there who plays.
    pub fn new(
        e: &EventRow,
        venue: Option<&Venue>,
        person: &Person,
        tz: Tz,
        host: Option<i64>,
    ) -> Poster {
        let mut style = String::new();
        // Whoever you follow comes first, the others as the venue names them.
        let people = person.artists(e);
        let people: Vec<&str> = people
            .iter()
            .filter(|a| Some(a.0) != host)
            .map(|a| a.1.as_str())
            .collect();
        let mut bill = billing(e.kind(), &e.title, &people);
        if host.is_some() {
            bill.with.append(&mut bill.first);
        }
        let guest = e.look(venue, host).map(|l| l.1);
        let mut face = Face::default();
        let quiet = person.profile.settings.quiet;
        let mut motif = String::new();
        if !quiet {
            let (pieces, accent) = self::motif(e);
            let colours = guest.filter(|g| look::is_colour(g.0));
            motif = match colours {
                Some((paper, ink, _)) => {
                    let ink = look::readable_ink(paper, ink);
                    happenings_poster::motif::draw(&pieces, paper, &ink, accent)
                }
                // The house poster is another one by day and by night.
                None => happenings_poster::motif::draw(&pieces, "#ffffff", "#000000", None)
                    .replace("#000000", "currentColor"),
            };
        }
        // Checked again here, because this goes into a style attribute.
        if let Some((paper, ink, voice)) = guest.filter(|g| !quiet && look::is_colour(g.0)) {
            face = voice.and_then(|f| f.parse().ok()).unwrap_or_default();
            style.push_str(&format!(
                "--gp:{paper};--gi:{}",
                look::readable_ink(paper, ink)
            ));
        }
        let run = e.is_run();
        let open = e.under_way(Utc::now());
        let date = labels::date(if open { e.ends() } else { e.start_date }, tz);
        let time = |t: DateTime<Utc>| {
            if e.all_day {
                String::new()
            } else {
                labels::time(t, tz)
            }
        };
        Poster {
            face: face.as_str(),
            mark: venue.filter(|_| !quiet).and_then(mark),
            id: e.id,
            title: e.title.clone(),
            names: bill.first,
            with: bill.with,
            venue: venue.map(|v| v.name.clone()).unwrap_or_default(),
            kind: labels::kind(e.kind()),
            icon: labels::icon(e.kind()),
            stock: e.kind().stock().map_or("", |s| s.as_str()),
            answer: person.answer(e.id).as_str(),
            cancelled: e.cancelled(),
            distance: person.whereabouts(venue),
            price: e.price.clone().unwrap_or_default(),
            date: match (run, date.split_once(' ')) {
                (true, Some((_, day))) if open => format!("bis {day}"),
                (true, Some((_, day))) => format!("ab {day}"),
                _ => date,
            },
            time: if run {
                String::new()
            } else {
                time(e.start_date)
            },
            was: e.previous_start.filter(|_| !run).map(|t| {
                format!("{} {}", labels::date(t, tz), time(t))
                    .trim()
                    .to_owned()
            }),
            style,
            motif,
            fresh: false,
            badges: Vec::new(),
        }
    }

    /// First and second half of the date: ("Sa", "26.12.")
    /// The colour the sheet has by day.
    pub fn paper(&self) -> Option<&str> {
        let own = self.style.strip_prefix("--gp:");
        own.and_then(|s| s.split(';').next()).or(match self.stock {
            "loud" => Some("#ffd43b"),
            "watch" => Some("#9db8f2"),
            "join" => Some("#3fb87a"),
            _ => None,
        })
    }

    pub fn date_parts(&self) -> (&str, &str) {
        self.date.split_once(' ').unwrap_or(("", &self.date))
    }

    /// What it is called in a list: the people, or the title.
    pub fn head(&self) -> String {
        self.first(6)
    }

    /// The same with at most `most` names, for narrow places.
    pub fn first(&self, most: usize) -> String {
        if self.names.is_empty() {
            self.title.clone()
        } else {
            labels::people(&self.names, most)
        }
    }

    /// Small print of a list that shows `head`: the title if it is not there yet, and the venue.
    pub fn place(&self) -> String {
        let title = (!self.names.is_empty()).then_some(&self.title);
        let parts = title.into_iter().chain([&self.venue]);
        let parts: Vec<&str> = parts
            .map(String::as_str)
            .filter(|p| !p.is_empty())
            .collect();
        parts.join(", ")
    }

    /// On the venue's own page nobody has to be told where it is.
    pub fn at_home(&mut self) {
        self.venue.clear();
        self.distance.clear();
        self.mark = None;
    }

    /// The title, if the headline of a row does not say it.
    pub fn other_title(&self) -> &str {
        match self.names.is_empty() {
            true => "",
            false => &self.title,
        }
    }

    /// Letters in the longest word of `head`, so that a narrow slip can fit it.
    pub fn word(&self) -> usize {
        look::fit(&self.head()).0
    }

    /// Title and people in one, for labels: a club has many a "Clubnight".
    pub fn label(&self) -> String {
        if self.names.is_empty() {
            self.title.clone()
        } else {
            format!("{} mit {}", self.title, labels::people(&self.names, 6))
        }
    }

    /// Does the venue's name need two lines on the smallest sheet?
    pub fn long_venue(&self) -> bool {
        self.mark.is_none() && self.venue.chars().count() > 16
    }

    pub fn is_open(&self) -> bool {
        self.answer == "open"
    }

    pub fn answered(&self) -> &'static str {
        match self.answer {
            "yes" => "Dabei",
            "maybe" => "Vielleicht",
            "no" => "Abgerissen",
            _ => "",
        }
    }
}

#[derive(Debug, Clone, Template)]
#[template(path = "components/ticket.html")]
pub struct Ticket {
    pub p: Poster,
    pub size: &'static str,
    pub why: Option<String>,
    /// The headline, one part per line: the title, or the people.
    pub head: Vec<String>,
    /// Below it: the title if the people lead, or whoever the title does not name.
    pub sub: String,
    /// Inline style with the widths of the headline, see `happenings_poster::widths`.
    pub fit: String,
    /// Who goes there, on a label stuck to a small sheet: whom, the rest of the sentence, and
    /// who that is.
    pub who: Option<(String, &'static str, String)>,
    /// They do not follow it. Says so on a label, `why` says more.
    pub tip: bool,
}

/// Sheets below one heading: a day, or what else belongs together.
#[derive(Debug, Clone)]
pub struct Row {
    pub name: String,
    /// The heading is a day, and it is today.
    pub today: bool,
    /// Address and words for what else there is.
    pub more: Option<(String, String)>,
    pub tickets: Vec<Ticket>,
}

impl Ticket {
    fn new(mut p: Poster, size: Size, why: Option<String>) -> Ticket {
        let friends = labels::sign("freunde");
        let at = p.badges.iter().position(|b| b.icon == friends);
        let who = at.filter(|_| size == Size::A6).map(|i| {
            let Badge { text, by, .. } = p.badges.remove(i);
            let verb = [" geht hin", " gehen hin"].into_iter();
            match verb.filter_map(|v| Some((text.strip_suffix(v)?, v))).next() {
                // A number alone would say nothing.
                Some((names, verb)) if !names.starts_with(|c: char| c.is_ascii_digit()) => {
                    (names.to_owned(), verb, by)
                }
                _ => (text, "", by),
            }
        });
        // More names than this would be too small to read from afar.
        let most = match size {
            Size::A4 => 8,
            Size::A6 => 3,
        };
        let more = p.names.len().saturating_sub(most);
        let shown = &p.names[..p.names.len() - more];
        let (head, sub) = if p.names.is_empty() {
            let sub = match p.with.is_empty() {
                true => String::new(),
                false => format!("mit {}", labels::people(&p.with, most)),
            };
            (vec![p.title.clone()], sub)
        } else {
            let head = match size {
                Size::A4 => shown.to_vec(),
                // One name per line reads best, but not if it makes them tiny.
                Size::A6 => {
                    let row = vec![shown.join(", ")];
                    if small_size(&p, shown) * 1.15 < small_size(&p, &row) {
                        row
                    } else {
                        shown.to_vec()
                    }
                }
            };
            let sub = match more {
                0 => p.title.clone(),
                n => format!("{}, {n} mehr", p.title),
            };
            (head, sub)
        };
        let fit = widths(&p, &head)
            .into_iter()
            .map(|(n, w)| format!("--w{n}:{w:.2}"))
            .collect::<Vec<_>>()
            .join(";");
        Ticket {
            p,
            size: size.as_str(),
            why,
            head,
            sub,
            fit,
            who,
            tip: false,
        }
    }
}

#[derive(Debug, Clone, Template)]
#[template(path = "components/line.html")]
pub struct Line {
    pub p: Poster,
    /// Why this one matters to the person: whom they follow or saw before.
    pub why: Option<String>,
    /// Heads the rows of a new day in a list by date: "Heute, So 27.12."
    pub day: Option<String>,
}

impl Line {
    /// On the venue's own page: neither where it is nor that they follow it.
    pub fn at_home(&mut self) {
        if self.why == Some(format!("Du folgst {}", self.p.venue)) {
            self.why = None;
        }
        self.p.at_home();
    }
}

/// One day in the stack at the top of the wall.
#[derive(Debug, Clone)]
pub struct Pile {
    pub href: String,
    pub weekday: &'static str,
    pub day: u32,
    pub label: String,
    pub current: bool,
    /// (paper, height in px)
    pub slips: Vec<(&'static str, u32)>,
    /// Friday to Sunday of the weekend that can be planned.
    pub weekend: bool,
}

#[derive(Debug, Clone, Template)]
#[template(path = "components/stack.html")]
pub struct Stack {
    pub piles: Vec<Pile>,
}

impl Stack {
    /// The columns below which the way to the plan stands, as CSS counts them.
    pub fn plan(&self) -> Option<(usize, usize)> {
        let first = self.piles.iter().position(|p| p.weekend)?;
        let last = self.piles.iter().rposition(|p| p.weekend)?;
        Some((first + 1, last + 2))
    }
}

/// Something that is on for a while, as a bar: the longer it stays, the longer.
#[derive(Debug, Clone)]
pub struct Bar {
    pub p: Poster,
    /// "noch 17 Tage"
    pub left: String,
    /// Percent of the width.
    pub width: i64,
}

/// One column of the calendar.
#[derive(Debug, Clone)]
pub struct Day {
    pub date: NaiveDate,
    /// The last day, if this column stands for a long stretch without events.
    pub until: Option<NaiveDate>,
    pub today: bool,
    pub posters: Vec<Poster>,
}

impl Day {
    pub fn weekday(&self) -> &'static str {
        labels::WEEKDAYS[self.date.weekday().num_days_from_monday() as usize]
    }

    pub fn monday(&self) -> bool {
        self.date.weekday() == chrono::Weekday::Mon
    }

    pub fn weekend(&self) -> bool {
        self.date.weekday().num_days_from_monday() > 4
    }

    pub fn number(&self) -> u32 {
        self.date.day()
    }

    pub fn last(&self) -> Option<u32> {
        self.until.map(|d| d.day())
    }
}

#[derive(Debug, Clone)]
pub struct Month {
    pub name: &'static str,
    pub year: i32,
    pub days: Vec<Day>,
}

impl Month {
    /// Address of its first column on the page.
    pub fn href(&self) -> String {
        self.days
            .first()
            .map(|d| format!("#t-{}", d.date))
            .unwrap_or_default()
    }
}

/// All days side by side, to scroll through sideways.
#[derive(Debug, Clone, Template)]
#[template(path = "components/calendar.html")]
pub struct Calendar {
    pub months: Vec<Month>,
    /// Address and number of the events not shown.
    pub more: Option<(String, usize)>,
}

/// These days always have a column of their own: the stack above the calendar leads to them.
pub const NEAR_DAYS: u64 = 14;
/// Bars get no longer than for something that stays this many days.
const LONG_RUN: i64 = 120;
/// So many days in a row without events become one column.
const LONG_GAP: usize = 10;

impl Calendar {
    /// Needs posters in order of their days.
    pub fn new(posters: Vec<(NaiveDate, Poster)>, today: NaiveDate) -> Calendar {
        let near = today + Days::new(NEAR_DAYS - 1);
        let end = posters.last().map_or(near, |(d, _)| near.max(*d));
        let mut posters = posters.into_iter().peekable();
        let mut months: Vec<Month> = Vec::new();
        for date in today.iter_days().take_while(|d| *d <= end) {
            let mut on_day = Vec::new();
            while let Some((_, p)) = posters.next_if(|(d, _)| *d <= date) {
                on_day.push(p);
            }
            if months.is_empty() || date.day() == 1 {
                months.push(Month {
                    name: labels::MONTHS[date.month0() as usize],
                    year: date.year(),
                    days: Vec::new(),
                });
            }
            if let Some(month) = months.last_mut() {
                month.days.push(Day {
                    date,
                    until: None,
                    today: date == today,
                    posters: on_day,
                });
            }
        }
        for month in &mut months {
            month.days = folded(std::mem::take(&mut month.days), near);
        }
        Calendar { months, more: None }
    }
}

fn folded(days: Vec<Day>, near: NaiveDate) -> Vec<Day> {
    let empty = |d: &Day| d.posters.is_empty() && d.date > near;
    let mut out = Vec::new();
    for run in days.chunk_by(|a, b| empty(a) && empty(b)) {
        match run {
            [first, .., last] if run.len() >= LONG_GAP => out.push(Day {
                until: Some(last.date),
                ..first.clone()
            }),
            _ => out.extend_from_slice(run),
        }
    }
    out
}

// These render escaped HTML themselves, so templates may print them as they are.
impl HtmlSafe for Ticket {}
impl HtmlSafe for Line {}
impl HtmlSafe for Stack {}
impl HtmlSafe for Calendar {}

/// Builds components for one person.
pub struct Presenter<'a> {
    pub world: &'a World,
    pub person: &'a Person,
    pub tz: Tz,
    /// The artist whose page this is.
    pub host: Option<i64>,
}

impl Presenter<'_> {
    pub fn poster(&self, e: &EventRow) -> Poster {
        let venue = self.world.place(e);
        let mut p = Poster::new(e, venue, self.person, self.tz, self.host);
        p.badges = self.world.badges.get(&e.id).cloned().unwrap_or_default();
        if let Some(text) = self.person.who_goes(e) {
            // Before what plugins say: a sheet has room for one line.
            let badge = Badge {
                icon: labels::sign("freunde").into(),
                text,
                by: match self.person.crowd(e).is_some() {
                    true => "Leute auf dieser Instanz".into(),
                    false => "Deine Leute".into(),
                },
            };
            p.badges.insert(0, badge);
        }
        if let Some(circle) = &e.circle {
            let badge = Badge {
                icon: labels::sign("kreis").into(),
                text: circle.clone(),
                by: "Nur für diesen Kreis".into(),
            };
            p.badges.insert(0, badge);
        }
        p
    }

    pub fn ticket(&self, e: &EventRow, size: Size) -> Ticket {
        let why = (size == Size::A4)
            .then(|| self.person.reasons(e, self.world.place(e)))
            // Friends are named on the sheet anyway.
            .and_then(|r| {
                let friend = |r: &Reason| matches!(r.cause, Cause::FriendGoes(_));
                r.into_iter().find(|r| r.points > 0.0 && !friend(r))
            })
            .map(|r| labels::cause(&r.cause));
        Ticket::new(self.poster(e), size, why)
    }

    pub fn line(&self, e: &EventRow) -> Line {
        let known = |c: &Cause| match c {
            Cause::FollowsArtist(_) | Cause::SawArtist(_) | Cause::Hears(_) => self.host.is_none(),
            Cause::FollowsVenue(_) | Cause::FollowsSeries(_) => true,
            _ => false,
        };
        let reasons = self.person.reasons(e, self.world.place(e));
        let why = reasons.iter().find(|r| r.points > 0.0 && known(&r.cause));
        Line {
            p: self.poster(e),
            why: why.map(|r| match &r.cause {
                Cause::SawArtist(name) => format!("Du hast {name} schon gesehen"),
                Cause::Hears(name) => format!("Du hörst viel {name}"),
                Cause::FollowsArtist(name)
                | Cause::FollowsVenue(name)
                | Cause::FollowsSeries(name) => {
                    format!("Du folgst {name}")
                }
                other => labels::cause(other),
            }),
            day: None,
        }
    }

    pub fn lines<'e>(&self, events: impl IntoIterator<Item = &'e EventRow>) -> Vec<Line> {
        let fresh = self.fresh();
        let line = |e: &EventRow| {
            let mut line = self.line(e);
            line.p.fresh = fresh.contains(&e.id);
            line
        };
        events.into_iter().map(line).collect()
    }

    /// Where friends go, day by day. Here they have names, whatever the sheet says.
    pub fn with_friends<'e>(&self, events: impl IntoIterator<Item = &'e EventRow>) -> Vec<Line> {
        let (named, events): (Vec<_>, Vec<_>) = events
            .into_iter()
            .map(|e| (labels::company(&self.person.company(e.id)), e))
            .unzip();
        let mut lines = self.by_day(events);
        for (line, names) in lines.iter_mut().zip(named) {
            let icon = labels::sign("freunde");
            if let Some(b) = line.p.badges.iter_mut().find(|b| b.icon == icon) {
                b.text = names;
                b.by = "Deine Leute".into();
            }
        }
        lines
    }

    /// The same in order of their days, with a heading for each.
    pub fn by_day<'e>(&self, events: impl IntoIterator<Item = &'e EventRow>) -> Vec<Line> {
        let today = labels::date(Utc::now(), self.tz);
        let fresh = self.fresh();
        let mut before = String::new();
        let line = |e: &EventRow| {
            let mut line = self.line(e);
            line.p.fresh = fresh.contains(&e.id);
            let day = labels::date(e.start_date, self.tz);
            if day != before {
                line.day = Some(match day == today {
                    true => format!("Heute, {day}"),
                    false => day.clone(),
                });
                before = day;
            }
            line
        };
        events.into_iter().map(line).collect()
    }

    /// Found within the last days and not answered yet. On a young instance everything is new,
    /// so there it says nothing.
    pub fn fresh(&self) -> HashSet<i64> {
        let since = Utc::now() - Duration::days(FRESH_DAYS);
        let events = &self.world.events;
        let new: HashSet<i64> = events
            .iter()
            .filter(|e| e.created_at > since)
            .map(|e| e.id)
            .collect();
        match new.len() * 2 > events.len() {
            true => HashSet::new(),
            false => new,
        }
    }

    /// Order for the wall of a day: what is new, then the coming two weeks, then the rest, the
    /// best first in each. No venue takes more than two sheets while others have something.
    pub fn news_first<'e>(
        &self,
        ranked: Vec<&'e EventRow>,
        fresh: &HashSet<i64>,
    ) -> Vec<&'e EventRow> {
        let soon = Utc::now() + Duration::days(NEAR_DAYS as i64);
        let mut taken: HashMap<&str, usize> = HashMap::new();
        let mut series = HashSet::new();
        let mut tiers: [Vec<&EventRow>; 6] = Default::default();
        let (new, old): (Vec<_>, Vec<_>) = ranked.into_iter().partition(|e| fresh.contains(&e.id));
        let (near, late): (Vec<_>, Vec<_>) = old.into_iter().partition(|e| e.start_date < soon);
        for (i, tier) in [new, near, late].into_iter().enumerate() {
            for e in tier {
                let people: Vec<i64> = e.artists.iter().map(|a| a.id).collect();
                let first = series.insert((&e.title, &e.venue_id, people));
                let n = taken.entry(&e.venue_id).or_default();
                let fits = first && *n < PER_VENUE;
                *n += usize::from(fits);
                // Too much of one place still comes before what is far off.
                tiers[2 * i + usize::from(!fits)].push(e);
            }
        }
        let [new, more_new, near, more_near, late, more_late] = tiers;
        [new, near, more_new, more_near, late, more_late].concat()
    }

    /// The sheets of the coming days, and what did not get one. Within a day friends come first,
    /// then the best match. A weekly series hangs once, with its next date.
    pub fn days<'e>(
        &self,
        mut events: Vec<&'e EventRow>,
        per_day: usize,
    ) -> (Vec<(NaiveDate, Vec<&'e EventRow>)>, Vec<&'e EventRow>) {
        let day = |e: &EventRow| e.start_date.with_timezone(&self.tz).date_naive();
        let soon = Utc::now() + Duration::days(NEAR_DAYS as i64);
        events.sort_by_key(|e| e.start_date);
        let (first, mut rest) = once(events);
        let mut days = Vec::new();
        let mut hung = 0;
        for on in first.chunk_by(|a, b| day(a) == day(b)) {
            if hung >= SHEETS || (hung >= FEW && on[0].start_date > soon) {
                rest.extend(on);
                continue;
            }
            let mut ranked = self.ranked(on.to_vec());
            ranked.sort_by_key(|e| self.person.company(e.id).is_empty());
            let mut taken: HashMap<&str, usize> = HashMap::new();
            let (mut best, more): (Vec<_>, Vec<_>) = ranked.into_iter().partition(|e| {
                let n = taken.entry(&e.venue_id).or_default();
                *n += 1;
                *n <= PER_VENUE
            });
            best.extend(more);
            rest.extend(best.split_off(per_day.min(best.len())));
            hung += best.len();
            days.push((day(on[0]), best));
        }
        (days, rest)
    }

    /// Small sheets for a wall. Friends have their names on them, whatever else is said there.
    pub fn sheets(&self, events: &[&EventRow], fresh: &HashSet<i64>) -> Vec<Ticket> {
        let sheet = |e: &&EventRow| {
            let mut t = self.ticket(e, Size::A6);
            t.p.fresh = fresh.contains(&e.id);
            let names = self.person.company(e.id);
            if !names.is_empty() {
                let verb = if names.len() == 1 {
                    " geht hin"
                } else {
                    " gehen hin"
                };
                t.who = Some((labels::together(&names), verb, "Deine Leute".into()));
            }
            t
        };
        events.iter().map(sheet).collect()
    }

    /// What is on for a while, the one that closes first at the top.
    pub fn bars(&self, mut runs: Vec<&EventRow>) -> Vec<Bar> {
        let today = Utc::now().with_timezone(&self.tz).date_naive();
        let days =
            |e: &EventRow| (e.ends().with_timezone(&self.tz).date_naive() - today).num_days();
        runs.sort_by_key(|e| e.ends());
        // One that never ends must not make all others equally short.
        let longest = runs.last().map_or(1, |e| days(e).clamp(1, LONG_RUN));
        let bar = |e: &EventRow| Bar {
            p: self.poster(e),
            left: match days(e) {
                ..=0 => "letzter Tag".into(),
                1 => "noch bis morgen".into(),
                n => format!("noch {n} Tage"),
            },
            // The words need room, too.
            width: 45 + 55 * days(e).clamp(0, longest) / longest,
        };
        runs.into_iter().map(bar).collect()
    }

    /// Best match first; equal matches by date.
    pub fn ranked<'e>(&self, events: Vec<&'e EventRow>) -> Vec<&'e EventRow> {
        let mut scored: Vec<_> = events
            .into_iter()
            .map(|e| (self.person.score(e, self.world.place(e)), e))
            .collect();
        scored.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then(a.1.start_date.cmp(&b.1.start_date))
        });
        scored.into_iter().map(|(_, e)| e).collect()
    }

    /// Events out of reach that are worth the way: so good that near ones hardly ever get
    /// there, and nobody in them plays near home as well.
    pub fn worth_it(&self) -> Vec<(&EventRow, String)> {
        let person = self.person;
        let near = |e: &EventRow| person.in_reach(e, self.world.place(e));
        let coming: HashSet<i64> = self
            .world
            .events
            .iter()
            .filter(|e| near(e) && !e.cancelled())
            .flat_map(|e| e.artists.iter().map(|a| a.id))
            .collect();
        let mut seen = HashSet::new();
        let far = self.world.events.iter().filter(|e| {
            !e.cancelled()
                && person.chose(e)
                && person.answer(e.id) == Answer::Open
                && !person.hides(e)
                && !near(e)
                && !e.is_nowhere()
                && !e.artists.iter().any(|a| coming.contains(&a.id))
        });
        self.ranked(far.collect())
            .into_iter()
            .filter(|e| seen.insert((&e.title, &e.venue_id)))
            .filter_map(|e| {
                let reasons = person.reasons(e, self.world.place(e));
                let why = reasons.first()?;
                (scoring::score(&reasons) >= WORTH_IT).then(|| (e, self.person.because(e, why)))
            })
            .take(3)
            .collect()
    }

    /// Hangs the best events. Returns the sheets and what did not get one.
    /// A weekly series hangs once, with its next date, or it would paper over everything else.
    /// Other people make another evening, even if the title is the same.
    pub fn wall<'e>(&self, ranked: Vec<&'e EventRow>) -> (Vec<Ticket>, Vec<&'e EventRow>) {
        let (mut hung, repeats) = once(ranked);
        let mut rest = hung.split_off(SAMPLES.min(hung.len()));
        rest.extend(repeats);
        let hung = hung.into_iter().map(|e| self.ticket(e, Size::A6));
        (hung.collect(), rest)
    }
}

/// The first of each, and what comes again: same title, venue and people.
fn once(events: Vec<&EventRow>) -> (Vec<&EventRow>, Vec<&EventRow>) {
    let mut seen = HashSet::new();
    events.into_iter().partition(|e| seen.insert(same(e)))
}

/// Equal for the evenings of one series. Other people make another evening.
pub fn same(e: &EventRow) -> (&str, &str, Vec<i64>) {
    (
        &e.title,
        &e.venue_id,
        e.artists.iter().map(|a| a.id).collect(),
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    fn poster(names: &[&str]) -> Poster {
        Poster {
            id: 1,
            title: "Clubnight".into(),
            names: names.iter().map(|n| (*n).to_owned()).collect(),
            with: Vec::new(),
            venue: "Kellerclub".into(),
            kind: "Party",
            icon: "",
            stock: "loud",
            answer: "open",
            cancelled: false,
            distance: String::new(),
            price: String::new(),
            date: "Sa 26.12.".into(),
            time: "22:00".into(),
            was: None,
            face: "narrow",
            mark: None,
            style: String::new(),
            motif: String::new(),
            fresh: false,
            badges: Vec::new(),
        }
    }

    #[test]
    fn people_are_the_headline_and_the_title_is_small() {
        let five = [
            "Rasterfeld",
            "Ada Umspann",
            "Trafo Süd",
            "DJ Nordbahn",
            "Kabelbrand",
        ];
        let t = Ticket::new(poster(&five), Size::A4, None);
        assert_eq!((t.head.len(), t.sub.as_str()), (5, "Clubnight"));
        assert!(t.fit.starts_with("--w5:"), "{}", t.fit);
        let t = Ticket::new(poster(&five), Size::A6, None);
        assert_eq!(t.sub, "Clubnight, 2 mehr");
        assert!(!t.head.concat().contains("DJ Nordbahn"));
        assert!(t.p.label().ends_with("DJ Nordbahn, Kabelbrand"));
        let t = Ticket::new(poster(&[]), Size::A6, None);
        assert_eq!((t.head, t.sub.as_str()), (vec!["Clubnight".into()], ""));
    }

    #[test]
    fn the_calendar_has_every_near_day_and_folds_long_gaps() {
        let d = |s: &str| s.parse::<NaiveDate>().unwrap();
        let poster = |title: &str| Poster {
            title: title.into(),
            ..Poster::default()
        };
        let c = Calendar::new(
            vec![
                (d("2026-12-26"), poster("a")),
                (d("2026-12-26"), poster("b")),
                (d("2027-02-25"), poster("c")),
            ],
            d("2026-12-26"),
        );
        let names: Vec<_> = c.months.iter().map(|m| (m.name, m.year)).collect();
        assert_eq!(
            names,
            [("Dezember", 2026), ("Januar", 2027), ("Februar", 2027)]
        );
        assert_eq!(c.months[0].days.len(), 6);
        assert_eq!(c.months[0].days[0].posters.len(), 2);
        // Eight near days, then one column for the rest of the month.
        let january = &c.months[1].days;
        assert_eq!(january.len(), 9);
        assert_eq!((january[8].number(), january[8].last()), (9, Some(31)));
        let february = &c.months[2].days;
        assert_eq!(february.len(), 2);
        assert_eq!(february[1].posters[0].title, "c");

        let empty = Calendar::new(Vec::new(), d("2026-12-26"));
        let days: usize = empty.months.iter().map(|m| m.days.len()).sum();
        assert_eq!(days as u64, NEAR_DAYS);
    }
}
