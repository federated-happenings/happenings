//! Turns stored facts into what hangs on the wall: which events, how large, and why.
//!
//! [`Ticket`] and [`Line`] are components: a struct plus a template under `templates/components`.
//! Every page and every partial answer uses the same ones.

use crate::{labels, App};
use askama::filters::HtmlSafe;
use askama::Template;
use chrono::{DateTime, Datelike, Days, NaiveDate, Utc};
use chrono_tz::Tz;
use happenings_core::geo::{self, Point};
use happenings_core::look::{self, Face};
use happenings_core::scoring::{self, Reason, Signals, Weights};
use happenings_core::Answer;
use happenings_store::{EventRow, Follows, Profile, Result, Venue};
use std::collections::{HashMap, HashSet};

/// Followed artists may play further away than the everyday radius.
pub const ARTIST_RADIUS_KM: f64 = 40.0;

/// All upcoming events and all venues. Small enough to load for every request.
pub struct World {
    pub events: Vec<EventRow>,
    pub venues: HashMap<String, Venue>,
}

impl World {
    pub async fn load(app: &App) -> Result<World> {
        let venues = app.store.venues().await?;
        Ok(World {
            events: app.store.upcoming(Utc::now()).await?,
            venues: venues.into_iter().map(|v| (v.id.clone(), v)).collect(),
        })
    }

    pub fn venue(&self, id: &str) -> Option<&Venue> {
        self.venues.get(id)
    }
}

/// A profile with everything that influences what it sees.
pub struct Person {
    pub profile: Profile,
    pub follows: Follows,
    pub answers: HashMap<i64, Answer>,
    pub weights: Weights,
    balance: HashMap<String, i64>,
}

impl Person {
    pub async fn load(app: &App, profile: Profile) -> Result<Person> {
        let id = profile.id;
        Ok(Person {
            follows: app.store.follows(id).await?,
            answers: app.store.answers(id).await?,
            weights: app.store.weights(id).await?,
            balance: app.store.kind_balance(id).await?,
            profile,
        })
    }

    pub fn answer(&self, event: i64) -> Answer {
        self.answers.get(&event).copied().unwrap_or_default()
    }

    /// `None` if either side has no coordinates.
    pub fn km(&self, venue: Option<&Venue>) -> Option<f64> {
        let s = &self.profile.settings;
        let home = Point {
            lat: s.lat?,
            lon: s.lon?,
        };
        Some(geo::distance_km(home, venue?.point()?))
    }

    pub fn reasons(&self, e: &EventRow, venue: Option<&Venue>) -> Vec<Reason> {
        let kind = e.kind().as_str();
        let signals = Signals {
            venue: venue.map(|v| (v.id.clone(), v.name.clone())),
            follows_venue: self.follows.venues.contains(&e.venue_id),
            artists_followed: e
                .artists
                .iter()
                .filter(|a| self.follows.artists.contains(&a.id))
                .map(|a| (a.id, a.name.clone()))
                .collect(),
            kind: kind.to_owned(),
            kind_balance: self.balance.get(kind).copied().unwrap_or_default(),
            km: self.km(venue),
            radius_km: self.profile.settings.radius_km,
        };
        scoring::reasons(&signals, &self.weights)
    }

    pub fn score(&self, e: &EventRow, venue: Option<&Venue>) -> f64 {
        scoring::score(&self.reasons(e, venue))
    }

    /// Within the radius, or a followed artist not too far away. Unknown distance counts as near.
    pub fn in_reach(&self, e: &EventRow, venue: Option<&Venue>) -> bool {
        self.km(venue).is_none_or(|km| {
            km <= self.profile.settings.radius_km
                || (km <= ARTIST_RADIUS_KM
                    && e.artists
                        .iter()
                        .any(|a| self.follows.artists.contains(&a.id)))
        })
    }
}

/// Sheet sizes (DESIGN.md): every step is half of the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    A4,
    A5,
    A6,
}

impl Size {
    pub fn as_str(self) -> &'static str {
        match self {
            Size::A4 => "a4",
            Size::A5 => "a5",
            Size::A6 => "a6",
        }
    }

    pub fn parse(s: &str) -> Size {
        match s {
            "a4" => Size::A4,
            "a5" => Size::A5,
            _ => Size::A6,
        }
    }
}

/// What tickets, timetable rows and calendar slips have in common.
#[derive(Debug, Clone, Default)]
pub struct Poster {
    pub id: i64,
    pub title: String,
    pub venue: String,
    pub kind: &'static str,
    pub icon: &'static str,
    pub stock: &'static str,
    pub answer: &'static str,
    pub cancelled: bool,
    pub distance: String,
    pub price: String,
    /// "Sa 26.12.", or "bis 14.2." for a run.
    pub date: String,
    pub time: String,
    /// Old date and time, if the event moved.
    pub was: Option<String>,
    /// Typeface of the title (look::Face).
    pub face: &'static str,
    /// Prints the venue's mark instead of its name: a style with its address and shape.
    pub mark: Option<String>,
    /// Inline style: fitting numbers and guest colours.
    pub style: String,
}

/// Square marks are drawn higher than long ones, so both are equally present.
pub fn mark(v: &Venue) -> Option<String> {
    let (hash, ratio) = (v.mark.as_ref()?, v.mark_ratio?);
    let scale = (3.2 / ratio).sqrt().clamp(0.85, 1.7);
    Some(format!(
        "--mark:url(/ort/{}/zeichen.png?v={hash});--mr:{ratio:.3};--ms:{scale:.2}",
        v.id
    ))
}

impl Poster {
    pub fn new(e: &EventRow, venue: Option<&Venue>, person: &Person, tz: Tz) -> Poster {
        let (word, chars) = look::fit(&e.title);
        let mut style = format!("--word:{word};--chars:{chars}");
        // The artist's colours come before the venue's (DESIGN.md, Guests).
        let guest = e
            .artists
            .iter()
            .find_map(|a| Some((a.paper.as_deref()?, a.ink.as_deref(), a.face.as_deref())))
            .or_else(|| {
                venue.and_then(|v| Some((v.paper.as_deref()?, v.ink.as_deref(), v.face.as_deref())))
            });
        let mut face = Face::default();
        let quiet = person.profile.settings.quiet;
        // Checked again here, because this goes into a style attribute.
        if let Some((paper, ink, voice)) = guest.filter(|g| !quiet && look::is_colour(g.0)) {
            face = voice.and_then(|f| f.parse().ok()).unwrap_or_default();
            style.push_str(&format!(
                ";--gp:{paper};--gi:{}",
                look::readable_ink(paper, ink)
            ));
        }
        let run = e.is_run();
        let date = labels::date(if run { e.ends() } else { e.start_date }, tz);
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
            venue: venue.map(|v| v.name.clone()).unwrap_or_default(),
            kind: labels::kind(e.kind()),
            icon: labels::icon(e.kind()),
            stock: e.kind().stock().map_or("", |s| s.as_str()),
            answer: person.answer(e.id).as_str(),
            cancelled: e.cancelled(),
            distance: person.km(venue).map(labels::distance).unwrap_or_default(),
            price: e.price.clone().unwrap_or_default(),
            date: match (run, date.split_once(' ')) {
                (true, Some((_, day))) => format!("bis {day}"),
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
        }
    }

    /// First and second half of the date: ("Sa", "26.12.")
    pub fn date_parts(&self) -> (&str, &str) {
        self.date.split_once(' ').unwrap_or(("", &self.date))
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
}

#[derive(Debug, Clone, Template)]
#[template(path = "components/line.html")]
pub struct Line {
    pub p: Poster,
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
}

#[derive(Debug, Clone, Template)]
#[template(path = "components/stack.html")]
pub struct Stack {
    pub piles: Vec<Pile>,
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
}

impl Presenter<'_> {
    pub fn poster(&self, e: &EventRow) -> Poster {
        Poster::new(e, self.world.venue(&e.venue_id), self.person, self.tz)
    }

    pub fn ticket(&self, e: &EventRow, size: Size) -> Ticket {
        let why = (size == Size::A4)
            .then(|| self.person.reasons(e, self.world.venue(&e.venue_id)))
            .and_then(|r| r.into_iter().find(|r| r.points > 0.0))
            .map(|r| labels::cause(&r.cause, e.kind()));
        Ticket {
            p: self.poster(e),
            size: size.as_str(),
            why,
        }
    }

    pub fn line(&self, e: &EventRow) -> Line {
        Line { p: self.poster(e) }
    }

    pub fn lines<'e>(&self, events: impl IntoIterator<Item = &'e EventRow>) -> Vec<Line> {
        events.into_iter().map(|e| self.line(e)).collect()
    }

    /// Best match first; equal matches by date.
    pub fn ranked<'e>(&self, events: Vec<&'e EventRow>) -> Vec<&'e EventRow> {
        let mut scored: Vec<_> = events
            .into_iter()
            .map(|e| (self.person.score(e, self.world.venue(&e.venue_id)), e))
            .collect();
        scored.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then(a.1.start_date.cmp(&b.1.start_date))
        });
        scored.into_iter().map(|(_, e)| e).collect()
    }

    /// Hangs the best events. Returns the sheets and what did not get one.
    /// A weekly series hangs once, with its next date, or it would paper over everything else.
    pub fn wall<'e>(&self, ranked: Vec<&'e EventRow>) -> (Vec<Ticket>, Vec<&'e EventRow>) {
        let mut seen = HashSet::new();
        let (ranked, repeats): (Vec<_>, Vec<_>) = ranked
            .into_iter()
            .partition(|e| seen.insert((&e.title, &e.venue_id)));
        let sizes = sizes(ranked.len());
        let mut hung: Vec<_> = ranked.iter().copied().take(sizes.len()).collect();
        let rest = ranked
            .into_iter()
            .skip(sizes.len())
            .chain(repeats)
            .collect();
        // Long titles need the wide sheet.
        if let Some(wide) = sizes.iter().position(|s| *s == Size::A5) {
            let long = |e: &EventRow| e.title.chars().count() > 40;
            if let Some(i) = (0..sizes.len()).find(|i| sizes[*i] == Size::A6 && long(hung[*i])) {
                hung.swap(i, wide);
            }
        }
        (
            hung.into_iter()
                .zip(sizes)
                .map(|(e, s)| self.ticket(e, *s))
                .collect(),
            rest,
        )
    }
}

/// Mixes that always fill whole rows, in two and in four columns.
fn sizes(n: usize) -> &'static [Size] {
    use Size::*;
    match n {
        0 => &[],
        1 => &[A4],
        2 => &[A5, A5],
        3 => &[A5, A6, A6],
        4..=7 => &[A4, A5, A6, A6],
        _ => &[A4, A5, A6, A6, A6, A6, A6, A6],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn the_wall_has_no_holes() {
        for n in 1..20 {
            let cells: usize = sizes(n)
                .iter()
                .map(|s| match s {
                    Size::A4 => 4,
                    Size::A5 => 2,
                    Size::A6 => 1,
                })
                .sum();
            assert_eq!(cells % 4, 0, "{n} events");
            assert!(sizes(n).len() <= n);
        }
    }
}
