//! Exhibitions by house. They stay for months, so the wall with its dates is no place for
//! them: here people see what is new, what ends soon and what they have been to.

use super::events::told;
use super::wall::{places, Chip};
use super::{html, return_path, Page};
use crate::auth::{Curator, Me};
use crate::error::{AppError, Result};
use crate::opening::Opening;
use crate::present::{Person, Poster, World, ARTIST_RADIUS_KM};
use crate::preview::Art;
use crate::reminders::last_day;
use crate::{labels, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Tz;
use happenings_core::{classify, Answer, SchemaType};
use happenings_store::{Channel, EventRow, Role, Rules, Venue};
use serde::Deserialize;

/// New for so many days, and ending soon in so many.
const FRESH: i64 = 30;
const SOON: i64 = 21;
/// So many people are named on a sheet.
const NAMES: usize = 4;

/// Has the person been there?
#[derive(Debug, Clone, Copy)]
pub struct Seen {
    pub seen: bool,
    pub liked: Option<bool>,
}

impl Seen {
    pub fn of(person: &Person, event: i64) -> Seen {
        let known = person.seen.get(&event);
        Seen {
            seen: known.is_some(),
            liked: known.copied().flatten(),
        }
    }
}

struct Show {
    /// The colours, the shapes and the title.
    p: Poster,
    /// "bis 14.2." or "3.1. bis 14.2."
    when: String,
    /// "Neu", "Noch 5 Tage"
    tag: String,
    wants: bool,
    over: bool,
    /// Not open yet, so nobody can have seen it.
    ahead: bool,
    seen: Seen,
    /// Not for this person.
    no: bool,
    /// What it is about, and whose work it shows.
    text: String,
    people: String,
    art: Option<Art>,
}

struct Card {
    venue: Venue,
    /// If something is on there now.
    opening: Option<Opening>,
    distance: String,
    shows: Vec<Show>,
}

/// A museum that was here before there was the choice to read its exhibitions only.
struct Choice {
    channel: i64,
    name: String,
    /// What would happen: "12 Veranstaltungen gehen, 1 bleibt"
    says: String,
    on: bool,
}

/// Those nobody was asked about yet (ADR 0067).
async fn choices(app: &App, world: &World) -> Result<Vec<Choice>> {
    let mut all = Vec::new();
    let channels = app.store.channels().await?.into_iter();
    let channels: Vec<Channel> = channels
        .filter(|c| c.unasked && c.is_own() && !c.rules.roams && !c.rules.exhibitions)
        .collect();
    if channels.is_empty() {
        return Ok(all);
    }
    let shows = app.store.exhibiting().await?;
    for c in channels {
        let Some(venue) = world.venue(&c.venue_id) else {
            continue;
        };
        let museum = classify::is_museum(&venue.name);
        if !museum && !shows.contains(&c.id) {
            continue;
        }
        let (channel, name) = (c.id, venue.name.clone());
        let c = Channel {
            rules: Rules {
                exhibitions: true,
                ..c.rules.clone()
            },
            ..c
        };
        let misfits = app.store.misfits(&c, None).await?;
        // A place with exhibitions only, or none to lose, is no question.
        if !museum && misfits.is_empty() {
            continue;
        }
        let stay = misfits.iter().filter(|m| m.1).count();
        let go = match misfits.len() - stay {
            0 => "Gerade geht nichts weg".to_owned(),
            1 => "1 Veranstaltung geht".to_owned(),
            n => format!("{n} Veranstaltungen gehen"),
        };
        all.push(Choice {
            channel,
            name,
            says: match stay {
                0 => go,
                1 => format!("{go}, 1 bleibt"),
                n => format!("{go}, {n} bleiben"),
            },
            on: museum,
        });
    }
    all.sort_by(|a, b| (!a.on, &a.name).cmp(&(!b.on, &b.name)));
    Ok(all)
}

/// Only exhibitions from those that were ticked. Nobody is asked again.
pub async fn choose(
    State(app): State<App>,
    _: Curator,
    Form(ticked): Form<Vec<(String, i64)>>,
) -> Result<Redirect> {
    for (_, channel) in ticked.iter().filter(|(name, _)| name == "quelle") {
        let Some(c) = app.store.channel(*channel).await? else {
            continue;
        };
        // Somebody else was faster.
        if !c.unasked || !c.is_own() {
            continue;
        }
        let rules = Rules {
            exhibitions: true,
            ..c.rules.clone()
        };
        super::venues::choose(&app, c, rules).await?;
    }
    app.store.asked_all().await?;
    Ok(Redirect::to("/museen"))
}

#[derive(Template)]
#[template(path = "pages/museums.html")]
struct MuseumsPage {
    page: Page,
    heading: String,
    places: Vec<Chip>,
    what: Vec<Chip>,
    cards: Vec<Card>,
    filter: String,
    /// There are none at all, whatever the filter.
    none: bool,
    curator: bool,
    choices: Vec<Choice>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// `neu`, `endet`, `will`, `gesehen`, `nichts` or empty for all.
    zeig: String,
    stadt: String,
    /// They have just said no to this one. It keeps its place, so that they can take it back.
    weg: i64,
}

fn href(zeig: &str, stadt: &str) -> String {
    let pairs = [("zeig", zeig), ("stadt", stadt)];
    let query: Vec<String> = pairs
        .iter()
        .filter(|p| !p.1.is_empty())
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    match query.is_empty() {
        true => "/museen".into(),
        false => format!("/museen?{}", query.join("&")),
    }
}

/// Where to go after an answer given on this page: back to the same place on it.
pub fn answered(back: &str, event: i64, answer: Answer) -> Option<String> {
    let (path, query) = back.split_once('?').unwrap_or((back, ""));
    if path != "/museen" {
        return None;
    }
    let mut pairs: Vec<String> = query
        .split('&')
        .filter(|p| !p.is_empty() && !p.starts_with("weg="))
        .map(str::to_owned)
        .collect();
    if answer == Answer::No {
        pairs.push(format!("weg={event}"));
    }
    let mark = if pairs.is_empty() { "" } else { "?" };
    Some(format!("/museen{mark}{}#a-{event}", pairs.join("&")))
}

/// Opened within the last weeks, or became known here then.
fn fresh(e: &EventRow, now: DateTime<Utc>) -> bool {
    let since = now - Duration::days(FRESH);
    e.start_date > since && e.start_date <= now
}

fn soon(e: &EventRow, now: DateTime<Utc>) -> bool {
    e.start_date <= now && e.ends() < now + Duration::days(SOON)
}

fn show(e: &EventRow, venue: Option<&Venue>, person: &Person, tz: Tz, now: DateTime<Utc>) -> Show {
    let day = |d: NaiveDate| d.format("%-d.%-m.").to_string();
    let last = last_day(e, tz);
    let left = (last - now.with_timezone(&tz).date_naive()).num_days();
    let until = match left {
        // The year matters if it is not this winter.
        200.. => last.format("%-d.%-m.%Y").to_string(),
        _ => day(last),
    };
    let first = e.start_date.with_timezone(&tz).date_naive();
    let over = e.ends() < now;
    Show {
        p: Poster::new(e, venue, person, tz, None),
        when: if over {
            format!("war bis {}", last.format("%-d.%-m.%Y"))
        } else if e.start_date > now {
            format!("{} bis {until}", day(first))
        } else {
            format!("bis {until}")
        },
        tag: if over {
            String::new()
        } else if soon(e, now) {
            match left {
                ..=0 => "Letzter Tag".into(),
                1 => "Noch bis morgen".into(),
                n => format!("Noch {n} Tage"),
            }
        } else if fresh(e, now) {
            "Neu".into()
        } else if e.start_date > now {
            "Bald".into()
        } else {
            String::new()
        },
        no: person.answer(e.id) == Answer::No,
        text: String::new(),
        people: match e.artists.iter().any(|a| !e.title.contains(&a.name)) {
            true => labels::people(
                &e.artists.iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
                NAMES,
            ),
            false => String::new(),
        },
        art: None,
        wants: matches!(person.answer(e.id), Answer::Yes | Answer::Maybe),
        over,
        ahead: e.start_date > now,
        seen: Seen::of(person, e.id),
    }
}

pub async fn list(
    State(app): State<App>,
    Me(me): Me,
    Query(f): Query<Filter>,
) -> Result<Html<String>> {
    let (tz, now) = (app.config.tz, Utc::now());
    let today = now.with_timezone(&tz).date_naive();
    let world = World::load(&app, Some(me.id)).await?;
    let mut person = Person::load(&app, me).await?;
    let city = person.visit(&world, &f.stadt);
    let trip = city.as_ref().and_then(|c| c.trip(today));
    let follows = |e: &EventRow| {
        let mut whose = e.organisers.iter().map(|o| &o.0).chain([&e.venue_id]);
        whose.any(|id| person.follows.venues.contains(id))
    };
    let there = |e: &EventRow| {
        let venue = world.place(e);
        // A museum is worth more of a way than a bar.
        let near = person.in_reach(e, venue)
            || follows(e) && city.is_none()
            || city.is_none() && person.km(venue).is_some_and(|km| km <= ARTIST_RADIUS_KM);
        let first = e.start_date.with_timezone(&tz).date_naive();
        near && trip.is_none_or(|(from, until)| first <= until && last_day(e, tz) >= from)
    };
    let all: Vec<EventRow> = match f.zeig.as_str() {
        "gesehen" => app.store.seen_events(person.profile.id).await?,
        _ => {
            let shows = world.events.iter().filter(|e| {
                e.kind() == SchemaType::ExhibitionEvent
                    && e.is_run()
                    && !e.cancelled()
                    && person.muted(e).is_none()
                    && there(e)
            });
            shows.cloned().collect()
        }
    };
    let not_theirs = |e: &EventRow| person.answer(e.id) == Answer::No;
    let refused = f.zeig == "nichts" || all.iter().any(&not_theirs);
    let none = all.iter().all(&not_theirs);
    let fits = |e: &&EventRow| {
        let open = !person.seen.contains_key(&e.id);
        if f.zeig == "nichts" {
            return not_theirs(e);
        }
        if not_theirs(e) && f.zeig != "gesehen" {
            return e.id == f.weg;
        }
        match f.zeig.as_str() {
            "neu" => open && fresh(e, now),
            "endet" => open && soon(e, now),
            "will" => matches!(person.answer(e.id), Answer::Yes | Answer::Maybe),
            _ => true,
        }
    };
    let previews = match person.profile.settings.quiet {
        true => Default::default(),
        false => app.store.previews(None).await?,
    };
    let mut cards: Vec<(_, Card)> = Vec::new();
    for e in all.iter().filter(fits) {
        let i = match cards.iter().position(|(_, c)| c.venue.id == e.venue_id) {
            Some(i) => i,
            None => {
                let venue = world.place(e).cloned().unwrap_or_default();
                let km = person.km(Some(&venue));
                let card = Card {
                    distance: km.map(labels::distance).unwrap_or_default(),
                    shows: Vec::new(),
                    opening: None,
                    venue,
                };
                cards.push(((true, true, i64::MAX), card));
                cards.len() - 1
            }
        };
        let seen = person.seen.contains_key(&e.id);
        let mine = follows(e);
        let km = person.km(world.place(e)).unwrap_or(1e6);
        // Houses with something to see come first, those they follow before the others.
        let rank = (seen, !mine, km as i64);
        cards[i].0 = cards[i].0.min(rank);
        let mut s = show(e, world.place(e), &person, tz, now);
        if !s.no {
            s.text = told(&app, e).await?.text.unwrap_or_default();
            s.art = Art::of(e, previews.get(&e.id));
        }
        let card = &mut cards[i].1;
        if !s.no && !s.over && !s.ahead && card.opening.is_none() {
            card.opening = Opening::of(&card.venue, now, tz);
        }
        card.shows.push(s);
    }
    if f.zeig != "gesehen" {
        cards.sort_by_key(|c| c.0);
    }
    let order = |s: &Show| {
        let tag = match s.tag.as_str() {
            "Neu" => 0,
            "" => 2,
            "Bald" => 3,
            _ => 1,
        };
        (s.seen.seen, tag)
    };
    for (_, c) in &mut cards {
        c.shows.sort_by_key(order);
    }
    let mut what = vec![
        ("", "Alle"),
        ("neu", "Neu"),
        ("endet", "Endet bald"),
        ("will", "Will ich hin"),
        ("gesehen", "Gesehen"),
    ];
    if refused {
        what.push(("nichts", "Nichts für mich"));
    }
    let curator = person.profile.role >= Role::Curator;
    let choices = match curator {
        true => choices(&app, &world).await?,
        false => Vec::new(),
    };
    html(&MuseumsPage {
        choices,
        page: Page::new("Museen", "museen", &person).lit(
            &person,
            cards
                .first()
                .and_then(|c| c.1.shows.first())
                .and_then(|s| s.p.paper()),
        ),
        heading: city.map_or("Museen".into(), |c| format!("Museen in {}", c.name)),
        places: places(&person, &f.stadt, today, |s| href(&f.zeig, &s)),
        what: what
            .iter()
            .map(|(key, label)| Chip::new(label, href(key, &f.stadt), f.zeig == *key))
            .collect(),
        cards: cards.into_iter().map(|c| c.1).collect(),
        none,
        filter: f.zeig,
        curator,
    })
}

#[derive(Debug, Deserialize)]
pub struct SeenForm {
    /// `ja`, `gefallen`, `nicht`, `weg` or `nicht-da`
    value: String,
}

pub async fn seen(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Form(f): Form<SeenForm>,
) -> Result<Redirect> {
    let known = app.store.event_for(id, me.id).await?;
    known.ok_or(AppError::NotFound)?;
    let liked = match f.value.as_str() {
        "ja" => Some(None),
        "gefallen" => Some(Some(true)),
        "nicht" => Some(Some(false)),
        "weg" | "nicht-da" => None,
        _ => return Err(AppError::NotFound),
    };
    app.store.set_seen(me.id, id, liked).await?;
    if f.value == "nicht-da" {
        // Their yes would go on saying that they went.
        app.store.answer(me.id, id, Answer::Open, "web").await?;
    }
    let back = return_path(&headers, &format!("/event/{id}"));
    Ok(Redirect::to(&match back.starts_with("/museen") {
        true => format!("{back}#a-{id}"),
        false => back,
    }))
}

/// The picture the page of an exhibition offers, for people of this instance (ADR 0035).
pub async fn picture(State(app): State<App>, Me(me): Me, Path(id): Path<i64>) -> Result<Response> {
    let known = app.store.event_for(id, me.id).await?;
    known.ok_or(AppError::NotFound)?;
    let picture = app.store.preview_picture(id).await?;
    let picture = picture.ok_or(AppError::NotFound)?;
    let headers = [
        (header::CONTENT_TYPE, "image/jpeg"),
        (header::CACHE_CONTROL, "private, max-age=604800"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    Ok((headers, picture).into_response())
}
