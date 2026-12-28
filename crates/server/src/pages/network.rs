//! The network between instances: its page for the owner, and the two addresses peers read.

use super::{html, Page};
use crate::auth::Admin;
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::{labels, network, publish, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::{Form, Json};
use chrono::Utc;
use happenings_network::{fingerprint, line, Neighbour};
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

/// An instance of the index we do not follow yet.
struct Near {
    name: String,
    address: String,
    fingerprint: String,
    venues: String,
}

#[derive(Template)]
#[template(path = "pages/network.html")]
struct NetworkPage {
    page: Page,
    sharing: bool,
    fediverse: bool,
    address: String,
    index: String,
    index_state: String,
    index_problem: bool,
    near: Vec<Near>,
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
    Admin(me): Admin,
    Query(note): Query<Note>,
) -> Result<Html<String>> {
    let person = Person::load(&app, me).await?;
    let now = Utc::now();
    let counts = app.store.peer_counts(now).await?;
    // Fresh if the index answers quickly, otherwise as of last time.
    let quickly = std::time::Duration::from_secs(3);
    let _ = tokio::time::timeout(quickly, publish::look_around(&app)).await;
    let known = app.store.peers().await?;
    let index = publish::index(&app).await?.unwrap_or_default();
    let my_key = network::identity(&app).await?.key();
    let near: Vec<Neighbour> = app
        .store
        .instance("index_near")
        .await?
        .and_then(|l| serde_json::from_str(&l).ok())
        .unwrap_or_default();
    let near = near
        .into_iter()
        .filter(|n| n.key != my_key && !known.iter().any(|p| p.key.as_ref() == Some(&n.key)))
        .take(30)
        .map(|n| Near {
            name: line(&n.name, 60).unwrap_or_else(|| "Ohne Namen".into()),
            address: format!("{index}/i/{}", n.key),
            fingerprint: fingerprint(&n.key),
            venues: labels::count(n.venues as usize, "Ort", "Orte"),
        })
        .collect();
    let state = app.store.instance("index_state").await?.unwrap_or_default();
    let peers = known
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
        page: Page::settings(&app, "Netzwerk", "netzwerk", &person).await?,
        sharing: network::sharing(&app).await?,
        fediverse: network::fediverse(&app).await?,
        address: publish::own_address(&app).await?,
        index_problem: !matches!(state.as_str(), "" | "open"),
        index_state: labels::index_state(&state, &fingerprint(&my_key)),
        index,
        near,
        fingerprint: fingerprint(&my_key),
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
    #[serde(default)]
    fediverse: Option<String>,
    /// Usually set with the rest about the instance.
    #[serde(default)]
    name: String,
    #[serde(default)]
    index: String,
}

pub async fn share(State(app): State<App>, _: Admin, Form(f): Form<ShareForm>) -> Result<Redirect> {
    let index = match f.index.trim() {
        "" => String::new(),
        i => publish::origin(i)
            .ok_or_else(|| AppError::Invalid("Der Index braucht eine Web-Adresse.".into()))?,
    };
    if publish::index(&app).await?.unwrap_or_default() != index {
        publish::leave(&app).await?;
    }
    app.store.set_instance("index", &index).await?;
    let on = if f.share.is_some() { "1" } else { "0" };
    app.store.set_instance("share", on).await?;
    let on = if f.fediverse.is_some() { "1" } else { "0" };
    app.store.set_instance("fediverse", on).await?;
    if let Some(name) = line(&f.name, 60) {
        app.store.set_instance("name", &name).await?;
    }
    // Right away, so the page can say how it went.
    publish::publish(&app).await?;
    Ok(Redirect::to("/netzwerk"))
}

#[derive(Deserialize)]
pub struct FollowForm {
    url: String,
}

pub async fn follow(
    State(app): State<App>,
    _: Admin,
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

pub async fn sync_now(State(app): State<App>, _: Admin, Path(id): Path<i64>) -> Result<Redirect> {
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

pub async fn remove(State(app): State<App>, _: Admin, Path(id): Path<i64>) -> Result<Redirect> {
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
    let body = serde_json::to_string(&publish::snapshot(&app).await?)?;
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
