//! Notifications: which devices show them, and about what (ADR 0060).

use super::me::Saved;
use super::{html, Page};
use crate::auth::{self, Key, Me};
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::push::{self, Notice};
use crate::{labels, App};
use askama::Template;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::{Form, Json};
use chrono::Utc;
use happenings_output_push::Reader;
use happenings_store::{PushAbout, PushDevice};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

const MOST_DEVICES: usize = 12;
const HOUR: Duration = Duration::from_secs(3600);

struct Device {
    id: i64,
    name: String,
    /// By this the script finds the browser it runs in. The address itself is a secret.
    key: String,
    about: String,
}

#[derive(Template)]
#[template(path = "pages/push.html")]
struct PushPage {
    page: Page,
    about: PushAbout,
    devices: Vec<Device>,
    /// What browsers need to take messages from us.
    key: String,
    /// Our address, if notifications work there.
    secure: Option<String>,
    saved: bool,
    tried: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Tried {
    probe: Option<u8>,
}

pub async fn show(
    State(app): State<App>,
    Me(me): Me,
    Query(q): Query<Saved>,
    Query(t): Query<Tried>,
) -> Result<Html<String>> {
    let devices = app.store.push_devices(Some(me.id)).await?;
    let person = Person::load(&app, me).await?;
    let url = &app.config.public_url;
    let devices = devices.into_iter().map(|d| Device {
        id: d.id,
        key: auth::digest(&d.endpoint),
        about: match d.failing_since {
            Some(t) => format!("Kommt nicht an, zuerst {}", labels::ago(t)),
            None => format!("Eingeschaltet {}", labels::ago(d.created_at)),
        },
        name: d.device,
    });
    html(&PushPage {
        page: Page::settings(&app, "Mitteilungen", "mitteilungen", &person).await?,
        devices: devices.collect(),
        about: person.profile.settings.push.clone(),
        key: push::sender(&app).await?.key(),
        secure: url
            .starts_with("https://")
            .then(|| format!("{url}/mitteilungen")),
        saved: q.gespeichert.is_some(),
        tried: t.probe.map(|n| n == 1),
    })
}

/// How it stands, in the list of the settings.
pub async fn about(app: &App, me: i64) -> Result<String> {
    Ok(match app.store.push_devices(Some(me)).await?.len() {
        0 => "Aus".into(),
        n => format!("Auf {}", labels::count(n, "Gerät", "Geräten")),
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct AboutForm {
    sales: Option<String>,
    changes: Option<String>,
    friends: Option<String>,
    more: Option<String>,
}

pub async fn choose(
    State(app): State<App>,
    Me(mut me): Me,
    Form(f): Form<AboutForm>,
) -> Result<Redirect> {
    me.settings.push = PushAbout {
        sales: f.sales.is_some(),
        changes: f.changes.is_some(),
        friends: f.friends.is_some(),
        more: f.more.is_some(),
    };
    app.store.save_settings(me.id, &me.settings).await?;
    Ok(Redirect::to("/mitteilungen?gespeichert=1"))
}

fn sample() -> Notice {
    Notice {
        title: "Mitteilungen sind an".into(),
        body: "So meldet sich happenings, wenn es etwas Neues gibt.".into(),
        path: "/mitteilungen".into(),
        tag: "sample".into(),
        urgent: true,
        after: Vec::new(),
    }
}

/// What a browser says about itself.
#[derive(Deserialize)]
pub struct Subscription {
    endpoint: String,
    keys: Keys,
    /// Its address until now, if the push service gave it a new one.
    #[serde(default)]
    before: Option<String>,
}

#[derive(Deserialize)]
struct Keys {
    p256dh: String,
    auth: String,
}

/// What the script gets when something is wrong: words to show.
fn no(words: &str) -> Response {
    let body = Json(json!({"problem": words}));
    (StatusCode::UNPROCESSABLE_ENTITY, body).into_response()
}

pub async fn add(
    State(app): State<App>,
    Me(me): Me,
    Key(cookie): Key,
    headers: HeaderMap,
    Json(s): Json<Subscription>,
) -> Result<Response> {
    if !app.limits.allow(&format!("push {}", me.id), 20, HOUR) {
        return Ok(no(
            "Das war oft hintereinander. Versuch es später noch einmal.",
        ));
    }
    if push::service(&app, &s.endpoint).is_none() {
        return Ok(no(
            "Den Mitteilungsdienst dieses Browsers kennt happenings nicht.",
        ));
    }
    if Reader::new(&s.keys.p256dh, &s.keys.auth).is_err() {
        return Ok(no("Dieser Browser ist dafür zu alt."));
    }
    if let Some(before) = &s.before {
        app.store.forget_push_address(me.id, before).await?;
    }
    let known = app.store.push_devices(Some(me.id)).await?;
    if known.len() >= MOST_DEVICES && !known.iter().any(|d| d.endpoint == s.endpoint) {
        return Ok(no(
            "Das sind schon sehr viele Geräte. Entferne zuerst eins.",
        ));
    }
    let device = PushDevice {
        id: 0,
        profile_id: me.id,
        endpoint: s.endpoint.clone(),
        p256dh: s.keys.p256dh,
        auth: s.keys.auth,
        device: auth::device(&headers),
        created_at: Utc::now(),
        failing_since: None,
    };
    let cookie = auth::digest(&cookie);
    app.store.add_push_device(&cookie, &device).await?;
    // A new address is no reason to disturb anybody.
    if s.before.is_none() {
        let all = app.store.push_devices(Some(me.id)).await?;
        let new = all.iter().find(|d| d.endpoint == s.endpoint);
        let new = new.ok_or(AppError::NotFound)?;
        if let Err(e) = push::send(&app, new, &sample()).await {
            tracing::warn!("first notification: {e}");
            return Ok(no(
                "Der Mitteilungsdienst deines Browsers antwortet nicht. Wir versuchen es weiter.",
            ));
        }
    }
    Ok(Json(json!({"ok": true})).into_response())
}

#[derive(Deserialize)]
pub struct IdForm {
    id: i64,
}

pub async fn remove(State(app): State<App>, Me(me): Me, Form(f): Form<IdForm>) -> Result<Redirect> {
    app.store.remove_push_device(me.id, f.id).await?;
    Ok(Redirect::to("/mitteilungen?gespeichert=1"))
}

/// Sends one to all devices of this person.
pub async fn sample_now(State(app): State<App>, Me(me): Me) -> Result<Redirect> {
    if !app.limits.allow(&format!("push {}", me.id), 20, HOUR) {
        return Err(super::join::too_often());
    }
    let mut well = true;
    for d in app.store.push_devices(Some(me.id)).await? {
        if let Err(e) = push::send(&app, &d, &sample()).await {
            tracing::warn!("sample for {}: {e}", d.device);
            well = false;
        }
    }
    let well = u8::from(well);
    Ok(Redirect::to(&format!("/mitteilungen?probe={well}#geraete")))
}
