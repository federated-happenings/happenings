//! The network between instances: its page for the owner, and the two addresses peers read.

use super::{html, Page};
use crate::auth::Owner;
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::{labels, network, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::{Form, Json};
use chrono::Utc;
use happenings_network::{fingerprint, line};
use serde::Deserialize;

struct PeerRow {
    id: i64,
    name: String,
    url: String,
    fingerprint: String,
    events: String,
    state: String,
    problem: Option<String>,
}

#[derive(Template)]
#[template(path = "pages/network.html")]
struct NetworkPage {
    page: Page,
    sharing: bool,
    name: String,
    address: String,
    fingerprint: String,
    shared: String,
    peers: Vec<PeerRow>,
    note: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Note {
    neu: Option<usize>,
}

pub async fn show(
    State(app): State<App>,
    Owner(me): Owner,
    Query(note): Query<Note>,
) -> Result<Html<String>> {
    let person = Person::load(&app, me).await?;
    let now = Utc::now();
    let counts = app.store.peer_counts(now).await?;
    let peers = app
        .store
        .peers()
        .await?
        .into_iter()
        .map(|p| {
            let n = counts.iter().find(|c| c.0 == p.url).map_or(0, |c| c.1);
            PeerRow {
                id: p.id,
                name: if p.name.is_empty() {
                    p.url.clone()
                } else {
                    p.name
                },
                fingerprint: p.key.as_deref().map(fingerprint).unwrap_or_default(),
                events: labels::count(n as usize, "Event", "Events"),
                state: p.last_success.map_or("noch nie erreicht".into(), |t| {
                    format!("abgeglichen {}", labels::ago(t))
                }),
                problem: p.last_error,
                url: p.url,
            }
        })
        .collect();
    let shared = app.store.shared_events(now).await?.len();
    html(&NetworkPage {
        page: Page::new("Netzwerk", "mehr", &person).back("/betreiben", "Betreiben"),
        sharing: network::sharing(&app).await?,
        name: network::name(&app).await?,
        address: app.config.public_url.clone(),
        fingerprint: fingerprint(&network::identity(&app).await?.key()),
        shared: labels::count(shared, "Event", "Events"),
        peers,
        note: note
            .neu
            .map(|n| match n {
                0 => "Abgeglichen, nichts Neues".into(),
                n => format!("{} dazugekommen", labels::count(n, "Event", "Events")),
            })
            .unwrap_or_default(),
    })
}

#[derive(Deserialize)]
pub struct ShareForm {
    #[serde(default)]
    share: Option<String>,
    name: String,
}

pub async fn share(State(app): State<App>, _: Owner, Form(f): Form<ShareForm>) -> Result<Redirect> {
    let on = if f.share.is_some() { "1" } else { "0" };
    app.store.set_instance("share", on).await?;
    if let Some(name) = line(&f.name, 60) {
        app.store.set_instance("name", &name).await?;
    }
    Ok(Redirect::to("/netzwerk"))
}

#[derive(Deserialize)]
pub struct FollowForm {
    url: String,
}

pub async fn follow(
    State(app): State<App>,
    _: Owner,
    Form(f): Form<FollowForm>,
) -> Result<Redirect> {
    let invalid = |e: network::SyncError| AppError::Invalid(e.to_string());
    let peer = network::follow(&app, &f.url).await.map_err(invalid)?;
    let first = peer.key.is_none();
    match network::sync(&app, &peer, true).await {
        Ok(t) => Ok(Redirect::to(&format!("/netzwerk?neu={}", t.new))),
        Err(e) => {
            // A typo should not stay in the list.
            if first {
                app.store.remove_peer(peer.id).await?;
            }
            Err(invalid(e))
        }
    }
}

pub async fn sync_now(State(app): State<App>, _: Owner, Path(id): Path<i64>) -> Result<Redirect> {
    let peers = app.store.peers().await?;
    let peer = peers
        .into_iter()
        .find(|p| p.id == id)
        .ok_or(AppError::NotFound)?;
    // A problem shows up in the list.
    Ok(match network::sync(&app, &peer, true).await {
        Ok(t) => Redirect::to(&format!("/netzwerk?neu={}", t.new)),
        Err(_) => Redirect::to("/netzwerk"),
    })
}

pub async fn remove(State(app): State<App>, _: Owner, Path(id): Path<i64>) -> Result<Redirect> {
    app.store.remove_peer(id).await?;
    Ok(Redirect::to("/netzwerk"))
}

// Open to everyone, but only while sharing is on.

pub async fn card(State(app): State<App>) -> Result<Response> {
    if !network::sharing(&app).await? {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    Ok(Json(network::card(&app).await?).into_response())
}

pub async fn records(State(app): State<App>, headers: HeaderMap) -> Result<Response> {
    if !network::sharing(&app).await? {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    let body = serde_json::to_string(&network::snapshot(&app).await?)?;
    let tag = network::etag(&body);
    let known = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok());
    if known == Some(tag.as_str()) {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    Ok((
        [
            (header::CONTENT_TYPE, "application/json".to_owned()),
            (header::ETAG, tag),
        ],
        body,
    )
        .into_response())
}
