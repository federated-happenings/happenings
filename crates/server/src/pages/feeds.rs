//! Subscribable calendars. Calendar apps have no cookies, so the address carries a key.

use crate::error::{AppError, Result};
use crate::{auth, invites, labels, App};
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use happenings_core::{Answer, SchemaType};
use happenings_output_ical::calendar;
use happenings_store::{EventRow, Profile};

/// `what` is `me`, `ort/<id>`, `kuenstler/<id>` or `art/<schema type>`.
pub fn address(app: &App, p: &Profile, what: &str) -> String {
    format!(
        "{}/feeds/{}/{what}.ics",
        app.config.public_url,
        auth::feed_key(p)
    )
}

async fn person(app: &App, key: &str) -> Result<Profile> {
    app.store
        .profiles()
        .await?
        .into_iter()
        .find(|p| auth::feed_key(p) == key)
        .ok_or(AppError::NotFound)
}

fn stem(file: &str) -> Result<&str> {
    file.strip_suffix(".ics").ok_or(AppError::NotFound)
}

async fn feed(
    app: &App,
    p: &Profile,
    name: &str,
    keep: impl Fn(&EventRow) -> Option<bool>,
) -> Result<Response> {
    let venues = app.store.venues_for(Some(p.id)).await?;
    let items: Vec<_> = app
        .store
        .upcoming_for(Utc::now(), Some(p.id))
        .await?
        .iter()
        .filter_map(|e| {
            let tentative = keep(e)?;
            let venue = venues
                .iter()
                .find(|v| v.id == e.venue_id)
                .cloned()
                .unwrap_or_default();
            let mut item = invites::item(app, e, &venue);
            item.tentative = tentative;
            Some(item)
        })
        .collect();
    let text = calendar(name, None, &items, Utc::now());
    Ok((
        [(header::CONTENT_TYPE, "text/calendar; charset=utf-8")],
        text,
    )
        .into_response())
}

pub async fn me(
    State(app): State<App>,
    Path((key, file)): Path<(String, String)>,
) -> Result<Response> {
    if stem(&file)? != "me" {
        return Err(AppError::NotFound);
    }
    let p = person(&app, &key).await?;
    let answers = app.store.answers(p.id).await?;
    feed(&app, &p, "happenings", |e| match answers.get(&e.id) {
        Some(Answer::Yes) => Some(false),
        Some(Answer::Maybe) => Some(true),
        _ => None,
    })
    .await
}

pub async fn venue(
    State(app): State<App>,
    Path((key, file)): Path<(String, String)>,
) -> Result<Response> {
    let p = person(&app, &key).await?;
    let id = stem(&file)?;
    let v = app.store.venue(id).await?.ok_or(AppError::NotFound)?;
    feed(&app, &p, &v.name, |e| (e.venue_id == id).then_some(false)).await
}

pub async fn artist(
    State(app): State<App>,
    Path((key, file)): Path<(String, String)>,
) -> Result<Response> {
    let p = person(&app, &key).await?;
    let id: i64 = stem(&file)?.parse().map_err(|_| AppError::NotFound)?;
    let a = app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    feed(&app, &p, &a.name, |e| {
        e.artists.iter().any(|x| x.id == id).then_some(false)
    })
    .await
}

pub async fn kind(
    State(app): State<App>,
    Path((key, file)): Path<(String, String)>,
) -> Result<Response> {
    let p = person(&app, &key).await?;
    let t: SchemaType = stem(&file)?.parse().map_err(|()| AppError::NotFound)?;
    feed(&app, &p, labels::kind(t), |e| {
        (e.kind() == t).then_some(false)
    })
    .await
}
