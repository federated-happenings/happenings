//! What somebody does not want to see any more: words in titles, at one venue or everywhere.

use super::return_path;
use crate::auth::Me;
use crate::error::{AppError, Result};
use crate::present::{Person, World};
use crate::App;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Redirect;
use axum::Form;
use happenings_core::repeats::{self, Repeats};
use happenings_store::{EventRow, Mute};
use serde::Deserialize;

/// Comes so often that a venue's page offers to hide it.
const OFTEN: usize = crate::series::DATES;

/// Where everything hidden is listed.
const LIST: &str = "/einstellungen/wand#ausgeblendet";

/// One line about something hidden.
pub struct Hidden {
    pub id: i64,
    pub words: String,
    /// Empty: everywhere.
    pub venue: String,
    pub venue_id: String,
    /// How many upcoming events it hides.
    pub events: usize,
}

pub fn hidden(world: &World, person: &Person) -> Vec<Hidden> {
    let line = |m: &Mute| Hidden {
        id: m.id,
        words: m.words.clone(),
        venue: m
            .venue_id
            .as_deref()
            .and_then(|v| world.venue(v))
            .map(|v| v.name.clone())
            .unwrap_or_default(),
        venue_id: m.venue_id.clone().unwrap_or_default(),
        events: world.events.iter().filter(|e| m.hides(e)).count(),
    };
    person.mutes.iter().map(line).collect()
}

/// The words by which an event of this venue would be hidden.
pub fn suggestion(world: &World, e: &EventRow) -> String {
    let here = world.events.iter().filter(|x| x.venue_id == e.venue_id);
    Repeats::new(here.map(|x| x.title.as_str()))
        .series(&e.title)
        .0
}

/// What a venue offers again and again and this person has not hidden: words and how often.
pub fn often(events: &[&EventRow], person: &Person) -> Vec<(String, usize)> {
    let repeats = Repeats::new(events.iter().map(|e| e.title.as_str()));
    let mut all: Vec<(String, usize)> = Vec::new();
    for e in events.iter().filter(|e| person.muted(e).is_none()) {
        let (words, n) = repeats.series(&e.title);
        if n >= OFTEN && !all.iter().any(|(w, _)| repeats::names(w, &words)) {
            all.push((words, n));
        }
    }
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    all.truncate(12);
    all
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct MuteForm {
    words: String,
    /// Empty: everywhere.
    venue: String,
}

pub async fn add(
    State(app): State<App>,
    Me(me): Me,
    headers: HeaderMap,
    Form(f): Form<MuteForm>,
) -> Result<Redirect> {
    let words: String = f.words.trim().chars().take(120).collect();
    if happenings_core::choice::plain(&words).chars().count() < 3 {
        return Err(AppError::Invalid(
            "Schreib mindestens drei Buchstaben, sonst verschwindet zu viel.".into(),
        ));
    }
    let venue = Some(f.venue.as_str()).filter(|v| !v.is_empty());
    if let Some(id) = venue {
        let known = app.store.venue_for(id, me.id).await?;
        known.ok_or(AppError::NotFound)?;
    }
    app.store.mute(me.id, venue, &words).await?;
    let back = return_path(&headers, LIST);
    let to = match venue {
        None if back.starts_with("/einstellungen") => LIST.to_owned(),
        Some(id) if back.starts_with("/ort/") => format!("/ort/{id}#wiederholt"),
        _ => back,
    };
    Ok(Redirect::to(&to))
}

#[derive(Debug, Deserialize)]
pub struct ChangeForm {
    /// `weg` or `ueberall`
    to: String,
}

pub async fn change(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Form(f): Form<ChangeForm>,
) -> Result<Redirect> {
    match f.to.as_str() {
        "weg" => app.store.unmute(me.id, id).await?,
        "ueberall" => app.store.mute_everywhere(me.id, id).await?,
        _ => return Err(AppError::NotFound),
    }
    let back = return_path(&headers, LIST);
    Ok(Redirect::to(match back.starts_with("/einstellungen") {
        true => LIST,
        false => &back,
    }))
}

/// The button on an event. We work out the words, people can correct them afterwards.
pub async fn hide(State(app): State<App>, Me(me): Me, Path(id): Path<i64>) -> Result<Redirect> {
    let event = app
        .store
        .event_for(id, me.id)
        .await?
        .ok_or(AppError::NotFound)?;
    let world = World::load(&app, Some(me.id)).await?;
    let words = suggestion(&world, &event);
    app.store.mute(me.id, Some(&event.venue_id), &words).await?;
    Ok(Redirect::to(&format!("/event/{id}#ausgeblendet")))
}
