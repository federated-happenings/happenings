//! The houses of a venue, and in which one an event is (ADR 0038).

use super::{html, venues, Page};
use crate::auth::Curator;
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::{houses, labels, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::{Html, Redirect};
use axum::Form;
use chrono::Utc;
use happenings_core::houses::{together, House, Where};
use happenings_store::Venue;
use serde::Deserialize;

#[derive(Template)]
#[template(path = "pages/houses.html")]
struct HousesPage {
    page: Page,
    venue: Venue,
    houses: Vec<House>,
    /// Floors with an entry of their own: id, name.
    floors: Vec<(String, String)>,
    lines: String,
    searched: bool,
    /// Events whose house nobody knows: id, title, when.
    open: Vec<(i64, String, String)>,
}

/// A house has none of its own, and an organiser on the road has no fixed ones.
async fn whole(app: &App, id: &str) -> Result<Venue> {
    let venue = app.store.venue(id).await?.ok_or(AppError::NotFound)?;
    let mut channels = app.store.channels().await?.into_iter();
    match venue.part_of.is_some() || channels.any(|c| c.venue_id == id && c.rules.roams) {
        true => Err(AppError::NotFound),
        false => Ok(venue),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Search {
    suchen: Option<u8>,
}

pub async fn show(
    State(app): State<App>,
    Curator(me): Curator,
    Path(id): Path<String>,
    Query(q): Query<Search>,
) -> Result<Html<String>> {
    let venue = whole(&app, &id).await?;
    let known = app.store.houses(&id).await?;
    let mut offered = Vec::new();
    if let (Some(_), Some(url)) = (q.suchen, &venue.url) {
        offered = houses::in_programme(&app.store.declared(&id).await?);
        match offered.is_empty() {
            true => offered = houses::on_website(&app, url).await,
            false => houses::streets(&app, &mut offered).await,
        }
        offered.retain(|(name, a)| {
            let there = |h: &House| !a.street.is_empty() && h.street == a.street;
            let same = |h: &House| h.name == *name || there(h);
            !known.iter().any(same)
        });
    }
    let mut open = Vec::new();
    if !known.is_empty() {
        for e in app.store.upcoming(Utc::now()).await? {
            if e.venue_id == id && e.houses.is_empty() && !e.private() {
                open.push((e.id, e.title, labels::date(e.start_date, app.config.tz)));
            }
        }
    }
    let floors = app.store.venues().await?.into_iter();
    let floors = floors.filter(|v| v.floor && v.part_of.as_ref() == Some(&id));
    let floors = floors.map(|v| (v.id, v.name)).collect();
    let person = Person::load(&app, me).await?;
    html(&HousesPage {
        floors,
        page: Page::new("Häuser", "szene", &person).back(format!("/ort/{id}"), venue.name.clone()),
        open,
        houses: known,
        lines: houses::lines(&offered),
        searched: q.suchen.is_some(),
        venue,
    })
}

#[derive(Deserialize)]
pub struct Lines {
    lines: String,
}

pub async fn add(
    State(app): State<App>,
    curator: Curator,
    Path(id): Path<String>,
    Form(f): Form<Lines>,
) -> Result<Redirect> {
    let venue = whole(&app, &id).await?;
    for (name, street, city) in houses::parse(&f.lines) {
        houses::add(&app, &venue, &name, &street, &city).await?;
    }
    venues::read_now(State(app), curator, Path(id)).await
}

pub async fn remove(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
) -> Result<Redirect> {
    let house = app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    let whole = house.part_of.ok_or(AppError::NotFound)?;
    let _one_at_a_time = app.reading.lock().await;
    app.store.let_house_go(&id).await?;
    Ok(Redirect::to(&format!("/ort/{whole}/haeuser")))
}

#[derive(Deserialize)]
pub struct Floors {
    /// A name. Empty: all of them.
    #[serde(default)]
    name: String,
}

/// Floors the pages of the events name get entries of their own, and no others.
pub async fn add_floors(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
    Form(f): Form<Floors>,
) -> Result<Redirect> {
    let venue = whole(&app, &id).await?;
    let _one_at_a_time = app.reading.lock().await;
    for (name, _) in app.store.stages(&id).await? {
        if f.name.is_empty() || f.name == name {
            houses::add_floor(&app, &venue, &name).await?;
        }
    }
    Ok(Redirect::to(&format!("/ort/{id}#floors")))
}

#[derive(Deserialize)]
pub struct Choice {
    /// The id of a house. Empty: in several.
    haus: String,
    /// Back to the list of the museum.
    #[serde(default)]
    liste: bool,
    /// Asked on the page *Jobs*, so back there.
    #[serde(default)]
    jobs: bool,
}

pub async fn choose(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(f): Form<Choice>,
) -> Result<Redirect> {
    let event = app.store.event(id).await?.ok_or(AppError::NotFound)?;
    let venue = app.store.venue(&event.venue_id).await?;
    let venue = venue.ok_or(AppError::NotFound)?;
    let whole = venue.part_of.unwrap_or(venue.id);
    let all = app.store.houses(&whole).await?;
    let names: Vec<&str> = all.iter().map(|h| h.name.as_str()).collect();
    let at = match all.iter().find(|h| h.id == f.haus) {
        Some(h) => Where::In(h.id.clone()),
        None if f.haus.is_empty() && names.len() == 2 => Where::Several(together(&names)),
        None if f.haus.is_empty() && names.len() > 2 => Where::Several("mehrere Häuser".into()),
        None => return Err(AppError::NotFound),
    };
    let _one_at_a_time = app.reading.lock().await;
    app.store.forget_verdict(crate::judge::HOUSE, id, 0).await?;
    app.store.put_in(id, &whole, &at, true).await?;
    if f.jobs {
        return Ok(Redirect::to("/jobs#braucht"));
    }
    Ok(Redirect::to(&match f.liste {
        true => format!("/ort/{whole}/haeuser"),
        false => format!("/event/{id}"),
    }))
}
