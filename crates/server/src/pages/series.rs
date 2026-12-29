//! Series: what comes again and again at one venue or with one organiser, and following it
//! instead of the whole venue (ADR 0054).

use super::back::Act;
use super::events::FollowForm;
use super::venues::{colours, Row};
use super::{feeds, html, return_path, Page};
use crate::auth::Me;
use crate::error::{AppError, Result};
use crate::present::{emblem, Line, Person, Presenter, Ticket, World};
use crate::{labels, taste, App};
use askama::Template;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{Html, Redirect};
use axum::Form;
use chrono::Utc;
use happenings_core::choice::plain;
use happenings_core::genre::{self, Heard};
use happenings_core::look::{self, Face};
use happenings_core::repeats::{self, names};
use happenings_store::{EveningRow, EventRow, Role};
use std::collections::{HashMap, HashSet};
use url::form_urlencoded::byte_serialize;

/// Series with a date nearby that nobody has asked for, at most.
const SOON: usize = 40;
/// Past evenings on the page of a series.
const PAST: usize = 8;
/// So many people who were part of it before.
const PEOPLE: usize = 16;

/// The address of a series, without `/ort/`: the venue and its words.
pub fn path(venue: &str, words: &str) -> String {
    let words = plain(words).replace(' ', "-");
    let words: String = byte_serialize(words.as_bytes()).collect();
    format!("{venue}/reihe/{words}")
}

/// What most of these evenings have in common.
pub fn genres<'a>(evenings: impl Iterator<Item = &'a Heard>) -> Vec<String> {
    let known = evenings.filter(|h| !h.genres.is_empty());
    let lists: Vec<_> = known.map(|h| h.genres.clone()).collect();
    genre::together(&lists, true, 3)
}

/// How often it comes, in words. Empty if there is no telling.
fn rhythm(dates: &[&EventRow], tz: chrono_tz::Tz) -> String {
    use repeats::Every;
    let days = dates.iter().filter(|e| !e.cancelled() && !e.is_run());
    let days: Vec<_> = days
        .map(|e| e.start_date.with_timezone(&tz).date_naive())
        .collect();
    let (on, every) = repeats::rhythm(&days);
    let on = on.map(labels::weekday);
    match (every, on) {
        (Some(Every::Week), Some(on)) => format!("Jeden {on}"),
        (Some(Every::Week), None) => "Jede Woche".into(),
        (Some(Every::SecondWeek), Some(on)) => format!("Jeden zweiten {on}"),
        (Some(Every::SecondWeek), None) => "Alle zwei Wochen".into(),
        (Some(Every::Month), Some(on)) => format!("Einmal im Monat, meist am {on}"),
        (Some(Every::Month), None) => "Einmal im Monat".into(),
        (None, Some(on)) => format!("Meist am {on}"),
        (None, None) => String::new(),
    }
}

/// A series in a list.
pub struct Strand {
    /// See [`path`].
    pub path: String,
    pub words: String,
    /// Whose it is.
    pub venue: String,
    /// Dates we know of, also past ones.
    pub dates: usize,
    /// "Sa 2.1.", or empty.
    pub next: String,
    pub follows: bool,
}

impl Strand {
    /// The series of one event: the one they follow, else what its title says.
    pub fn of(app: &App, show: &Presenter<'_>, e: &EventRow) -> Option<Strand> {
        let counted = app.series.now();
        let known = counted.named(taste::houses(e), &e.title);
        let (house, words, dates) = match (show.person.series(e), known) {
            (Some(s), known) => {
                let same = known.filter(|k| plain(&k.1) == plain(&s.words));
                let dates = same.map(|k| k.2).unwrap_or_default();
                (s.venue_id.as_str(), s.words.clone(), dates)
            }
            (None, known) => known?,
        };
        let venue = show.world.venue(house)?;
        let mine = &show.person.follows.series;
        Some(Strand {
            path: path(house, &words),
            follows: mine
                .iter()
                .any(|s| s.venue_id == house && plain(&s.words) == plain(&words)),
            words,
            venue: venue.name.clone(),
            dates,
            next: match e.is_run() {
                true => "Gerade".into(),
                false => labels::date(e.start_date, show.tz),
            },
        })
    }

    /// All with a coming date, each with its next one. The best match first.
    pub fn all(app: &App, show: &Presenter<'_>) -> Vec<Strand> {
        let person = show.person;
        let mut known = HashSet::new();
        let mut all = Vec::new();
        let coming = show.world.events.iter().filter(|e| !e.cancelled());
        for e in coming.filter(|e| !person.hides(e)) {
            let Some(s) = Strand::of(app, show, e) else {
                continue;
            };
            let place = show.world.place(e);
            if known.insert(s.path.clone()) && (s.follows || person.in_reach(e, place)) {
                all.push((person.score(e, place), s));
            }
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.into_iter().map(|a| a.1).collect()
    }
}

/// A series hangs out its sign, in the colours of its venue.
struct Sign {
    s: Strand,
    style: String,
    face: &'static str,
    motif: String,
    /// The longest word of the name, so that it fits.
    word: usize,
}

impl Sign {
    fn of(show: &Presenter<'_>, s: Strand) -> Sign {
        let quiet = show.person.profile.settings.quiet;
        let house = s.path.split('/').next().unwrap_or_default();
        let venue = show.world.venue(house).cloned().unwrap_or_default();
        let paper = venue.paper.as_deref();
        let paper = paper.filter(|p| !quiet && look::is_colour(p));
        let face = venue.face.as_deref().and_then(|f| f.parse::<Face>().ok());
        Sign {
            style: colours(&venue, quiet),
            face: paper.and(face).unwrap_or_default().as_str(),
            motif: emblem(&s.words, paper, venue.ink.as_deref(), quiet),
            word: look::fit(&s.words).0,
            s,
        }
    }
}

#[derive(Template)]
#[template(path = "pages/series.html")]
struct ListPage {
    page: Page,
    followed: Vec<Sign>,
    soon: Vec<Sign>,
    /// Podcasts and organisers without a place of their own.
    rows: Vec<Row>,
    curator: bool,
}

pub async fn list(State(app): State<App>, Me(me): Me) -> Result<Html<String>> {
    let world = World::load(&app, Some(me.id)).await?;
    let person = Person::load(&app, me).await?;
    let channels = app.store.channels().await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: None,
    };
    let touring = channels.iter().filter(|c| c.rules.roams);
    let roams: HashSet<&str> = touring.map(|c| c.venue_id.as_str()).collect();
    let roaming = world.venues.values();
    let mut rows: Vec<Row> = roaming
        .filter(|v| roams.contains(v.id.as_str()))
        .map(|v| Row::of(&app, &show, &channels, v))
        .collect();
    rows.sort_by_key(|r| (!r.follows, r.venue.name.to_lowercase()));
    let (mut followed, mut soon): (Vec<_>, Vec<_>) = Strand::all(&app, &show)
        .into_iter()
        .partition(|s| s.follows);
    soon.truncate(SOON);
    // Also those that pause.
    for s in &person.follows.series {
        let path = path(&s.venue_id, &s.words);
        let venue = world.venue(&s.venue_id);
        if let (Some(v), false) = (venue, followed.iter().any(|f| f.path == path)) {
            followed.push(Strand {
                path,
                words: s.words.clone(),
                venue: v.name.clone(),
                dates: 0,
                next: String::new(),
                follows: true,
            });
        }
    }
    followed.sort_by_key(|s| s.words.to_lowercase());
    html(&ListPage {
        page: Page::scene(&app, "Reihen", "reihen", &person).await?,
        followed: followed.into_iter().map(|s| Sign::of(&show, s)).collect(),
        soon: soon.into_iter().map(|s| Sign::of(&show, s)).collect(),
        rows,
        curator: person.profile.role >= Role::Curator,
    })
}

/// An evening that is over.
struct Past {
    title: String,
    day: String,
    /// As long as we have a page for it.
    event: Option<i64>,
}

#[derive(Template)]
#[template(path = "pages/one_series.html")]
struct SeriesPage {
    page: Page,
    motif: String,
    path: String,
    name: String,
    /// Whose it is: address, name.
    venue: (String, String),
    rhythm: String,
    genres: Vec<String>,
    follows: bool,
    follows_venue: bool,
    tickets: Vec<Ticket>,
    rest: Vec<Line>,
    acts: Vec<Act>,
    past: Vec<Past>,
    feed: String,
}

/// These words as the titles there print them. An error if nothing there is called that.
pub async fn name(app: &App, me: i64, venue: &str, words: &str) -> Result<String> {
    app.store
        .venue_for(venue, me)
        .await?
        .ok_or(AppError::NotFound)?;
    let follows = app.store.follows(me).await?.series;
    let mut mine = follows.into_iter().filter(|s| s.venue_id == venue);
    if let Some(s) = mine.find(|s| plain(&s.words) == words) {
        return Ok(s.words);
    }
    let coming = app.store.upcoming_for(Utc::now(), Some(me)).await?;
    let coming = coming.into_iter().filter(|e| e.belongs_to(venue));
    let known = app.store.evenings(Some(venue)).await?.into_iter();
    let mut titles = coming.map(|e| e.title).chain(known.map(|e| e.title));
    let name = titles.find_map(|t| repeats::printed(&t, words));
    name.filter(|n| plain(n).chars().count() >= 3)
        .ok_or(AppError::NotFound)
}

pub async fn show(
    State(app): State<App>,
    Me(me): Me,
    Path((id, words)): Path<(String, String)>,
) -> Result<Html<String>> {
    let words = plain(&words);
    let name = name(&app, me.id, &id, &words).await?;
    let path = path(&id, &words);
    let feed = feeds::address(&app, &me, &format!("ort/{path}"));
    let world = World::load(&app, Some(me.id)).await?;
    let person = Person::load(&app, me).await?;
    let venue = world.venue(&id).cloned().ok_or(AppError::NotFound)?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: None,
    };
    let dates = world.events.iter().filter(|e| e.belongs_to(&id));
    let dates: Vec<&EventRow> = dates.filter(|e| names(&e.title, &words)).collect();

    let heard = taste::heard_at(&app, &id, Utc::now()).await?;
    let genres = genres(heard.iter().filter(|h| names(&h.title, &words)));
    let coming: HashSet<i64> = dates.iter().map(|e| e.id).collect();
    let mut past: Vec<EveningRow> = app.store.evenings(Some(&id)).await?;
    past.retain(|e| {
        let over = e.day < Utc::now() && e.event_id.is_none_or(|id| !coming.contains(&id));
        over && names(&e.title, &words)
    });
    past.sort_by_key(|e| std::cmp::Reverse(e.day));

    // Who was part of it most often.
    let mut often: HashMap<i64, usize> = HashMap::new();
    let there = dates.iter().filter(|e| !e.cancelled());
    let there = there.flat_map(|e| e.artists.iter().map(|a| a.id));
    for a in there.chain(past.iter().flat_map(EveningRow::artists)) {
        *often.entry(a).or_default() += 1;
    }
    let mut often: Vec<(i64, usize)> = often.into_iter().collect();
    often.sort_by_key(|(id, n)| (std::cmp::Reverse(*n), *id));
    let mut acts = Vec::new();
    for (id, _) in often.into_iter().take(PEOPLE) {
        acts.extend(app.store.artist(id).await?.map(|a| Act {
            id,
            name: a.name,
            follows: person.follows.artists.contains(&id),
            about: Vec::new(),
        }));
    }

    let at_home = |e: &EventRow| e.venue_id == id && e.spot().is_none() && e.houses.is_empty();
    let rhythm = rhythm(&dates, app.config.tz);
    let (mut tickets, rest) = show.wall(dates);
    // Whoever is here knows that they follow it.
    tickets.iter_mut().for_each(|t| t.why = None);
    let mut lines = show.lines(rest.iter().copied());
    for (l, e) in lines.iter_mut().zip(rest) {
        l.why = None;
        if at_home(e) {
            l.at_home();
        }
    }
    let theirs = (
        venue.paper.as_deref(),
        venue.ink.as_deref(),
        venue.face.as_deref(),
    );
    let quiet = person.profile.settings.quiet;
    html(&SeriesPage {
        page: Page::new(name.clone(), "szene", &person)
            .of(&person, theirs.0, theirs.1, theirs.2)
            .lit(&person, tickets.first().and_then(|t| t.p.paper()))
            .back(format!("/ort/{id}"), venue.name.clone()),
        motif: emblem(&name, theirs.0, theirs.1, quiet),
        follows: person
            .follows
            .series
            .iter()
            .any(|s| s.venue_id == id && plain(&s.words) == words),
        follows_venue: person.follows.venues.contains(&id),
        past: past
            .into_iter()
            .take(PAST)
            .map(|e| Past {
                day: labels::date(e.day, app.config.tz),
                title: e.title,
                event: e.event_id,
            })
            .collect(),
        venue: (id, venue.name),
        path,
        name,
        rhythm,
        genres,
        tickets,
        rest: lines,
        acts,
        feed,
    })
}

pub async fn follow(
    State(app): State<App>,
    Me(me): Me,
    Path((id, words)): Path<(String, String)>,
    headers: HeaderMap,
    Form(f): Form<FollowForm>,
) -> Result<Redirect> {
    let name = name(&app, me.id, &id, &plain(&words)).await?;
    app.store
        .follow_series(me.id, &id, &name, f.on == 1)
        .await?;
    let page = format!("/ort/{}", path(&id, &name));
    Ok(Redirect::to(&return_path(&headers, &page)))
}
