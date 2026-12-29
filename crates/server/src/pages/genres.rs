//! Correcting genres of events, artists and venues, for curators (ADR 0055).

use super::events::told;
use crate::auth::Curator;
use crate::error::{AppError, Result};
use crate::taste::Trade;
use crate::App;
use askama::Template;
use axum::extract::{Path, State};
use axum::response::Redirect;
use axum::Form;
use happenings_core::genre;
use serde::Deserialize;

/// More say nothing.
const MOST: usize = 6;
const LONGEST: usize = 40;

/// The form below the genres of an event or an artist.
#[derive(Template)]
#[template(path = "components/trimming.html")]
pub struct Trimming {
    pub action: String,
    pub genres: Vec<String>,
    pub by_hand: bool,
    /// The artists an event has its genres from.
    pub of: Vec<(i64, String)>,
}

impl askama::filters::HtmlSafe for Trimming {}

impl Trimming {
    fn names(&self) -> impl Iterator<Item = &'static str> {
        genre::names()
    }
}

/// One tap: away with this one, add that one, or back to what we find out ourselves.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Tap {
    weg: String,
    dazu: String,
    zurueck: String,
}

impl Tap {
    /// The list after it. `None`: no longer by hand.
    fn on(&self, mut now: Vec<String>) -> Result<Option<Vec<String>>> {
        if !self.zurueck.is_empty() {
            return Ok(None);
        }
        let same = |a: &str, b: &str| genre::key(a) == genre::key(b);
        now.retain(|g| !same(g, &self.weg));
        if let Some(name) = self.added()? {
            if !now.iter().any(|g| same(g, &name)) {
                now.push(name);
            }
        }
        if now.len() > MOST {
            return Err(AppError::Invalid(format!(
                "Höchstens {MOST} Genres, sonst sagen sie nichts mehr."
            )));
        }
        Ok(Some(now))
    }

    /// In the name we have for it.
    fn added(&self) -> Result<Option<String>> {
        let name = self.dazu.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Ok(None);
        }
        // "Konzert" says what kind of evening it is.
        let kind = genre::known(&name).is_none() && genre::kind(&name).is_some();
        if kind || genre::key(&name).is_empty() || name.chars().count() > LONGEST {
            return Err(AppError::Invalid("Das ist kein Genre.".into()));
        }
        Ok(Some(genre::known(&name).map_or(name, str::to_owned)))
    }
}

pub async fn event(
    State(app): State<App>,
    Curator(me): Curator,
    Path(id): Path<i64>,
    Form(tap): Form<Tap>,
) -> Result<Redirect> {
    let event = app.store.event_for(id, me.id).await?;
    let event = event.ok_or(AppError::NotFound)?;
    let genres = tap.on(told(&app, &event).await?.genres)?;
    app.store.set_event_genres(id, genres.as_deref()).await?;
    Ok(Redirect::to(&format!("/event/{id}#genres")))
}

pub async fn artist(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(tap): Form<Tap>,
) -> Result<Redirect> {
    app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    let known = Trade::known(&app, Some(&[id])).await?.remove(&id);
    let genres = tap.on(known.map(|t| t.genres).unwrap_or_default())?;
    app.store.set_artist_genres(id, genres.as_deref()).await?;
    Ok(Redirect::to(&format!("/kuenstler/{id}#genres")))
}

/// Only taking away: what a venue is known for is counted from its evenings.
pub async fn venue(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
    Form(tap): Form<Tap>,
) -> Result<Redirect> {
    app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    if !tap.weg.is_empty() && tap.weg.chars().count() <= LONGEST {
        app.store.set_unfit_genre(&id, &tap.weg, true).await?;
    }
    if !tap.dazu.is_empty() {
        app.store.set_unfit_genre(&id, &tap.dazu, false).await?;
    }
    Ok(Redirect::to(&format!("/ort/{id}#genre-falsch")))
}
