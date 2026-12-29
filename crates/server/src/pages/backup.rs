//! Copies of the database on another disk, in a cloud and on other computers, for whoever runs the instance (ADR 0058).

use super::me::Saved;
use super::{html, Page};
use crate::auth::{self, Admin, Key};
use crate::backups::{self, BackupError, Status, CHOICES};
use crate::elsewhere::{self, ElsewhereError};
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::{labels, App};
use askama::Template;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use chrono::Utc;
use happenings_store::Profile;
use serde::Deserialize;

/// So many are listed. The others are only more of the same.
const SHOWN: usize = 5;

/// The admin can do something about it.
fn told(e: BackupError) -> AppError {
    match e {
        BackupError::Store(e) => e.into(),
        e => AppError::Invalid(format!("{e}.").replace("?.", "?")),
    }
}

fn told_elsewhere(e: ElsewhereError) -> AppError {
    match e {
        ElsewhereError::Store(e) => e.into(),
        e => AppError::Invalid(format!("{e}.")),
    }
}

/// What is shown once and never again.
enum Once {
    Key(String),
    Link(String),
}

#[derive(Template)]
#[template(path = "pages/backup.html")]
struct BackupPage {
    page: Page,
    s: Status,
    choices: [usize; 3],
    /// (when, how large)
    copies: Vec<(String, String)>,
    /// "und 9 ältere"
    more: usize,
    saved: bool,
    out: elsewhere::Status,
    /// Signed in just now, so everything here can be changed.
    fresh: bool,
    minutes: i64,
    key_since: Option<String>,
    /// When the cloud got its last copy and when another computer did.
    sent: Option<String>,
    fetched: Option<String>,
    kept: usize,
    new_key: Option<String>,
    new_link: Option<String>,
}

/// "4,2 MB"
fn size(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        mb if mb < 0.1 => "unter 0,1 MB".into(),
        mb if mb < 1000.0 => format!("{mb:.1} MB").replace('.', ","),
        mb => format!("{:.1} GB", mb / 1000.0).replace('.', ","),
    }
}

pub async fn show(
    State(app): State<App>,
    Admin(me): Admin,
    key: Key,
    Query(q): Query<Saved>,
) -> Result<Html<String>> {
    let fresh = auth::is_fresh(&app, &key).await?;
    page(&app, me, fresh, q.gespeichert.is_some(), None).await
}

async fn page(
    app: &App,
    me: Profile,
    fresh: bool,
    saved: bool,
    once: Option<Once>,
) -> Result<Html<String>> {
    let person = Person::load(app, me).await?;
    let s = backups::status(app).await?;
    let out = elsewhere::status(app).await?;
    let when = |at| labels::moment(at, false, app.config.tz);
    let copies = s.copies.iter().take(SHOWN);
    let (new_key, new_link) = match once {
        Some(Once::Key(key)) => (Some(key), None),
        Some(Once::Link(link)) => (None, Some(link)),
        None => (None, None),
    };
    html(&BackupPage {
        page: Page::settings(app, "Sicherung", "sicherung", &person).await?,
        copies: copies.map(|c| (when(c.at), size(c.bytes))).collect(),
        more: s.copies.len().saturating_sub(SHOWN),
        choices: CHOICES,
        s,
        saved,
        sent: out.cloud.as_ref().and_then(|c| c.last).map(when),
        fetched: out.fetched.map(when),
        kept: elsewhere::KEPT,
        fresh,
        minutes: auth::FRESH_MINUTES,
        key_since: out.key_since.map(when),
        out,
        new_key,
        new_link,
    })
}

/// How it stands, in the list of the settings.
pub async fn about(app: &App) -> Result<String> {
    let s = backups::status(app).await?;
    let out = elsewhere::status(app).await?;
    let newest = s.copies.first().filter(|_| s.keep.is_some()).map(|c| c.at);
    let newest = [newest, out.cloud.as_ref().and_then(|c| c.last), out.fetched];
    let trouble = s.trouble.is_some() || out.cloud.as_ref().is_some_and(|c| c.trouble.is_some());
    Ok(if s.keep.is_none() && out.cloud.is_none() && !out.link {
        "Aus".into()
    } else if backups::late(app, Utc::now()).await? {
        "Keine neue Kopie".into()
    } else if trouble {
        "Klappt gerade nicht".into()
    } else if let Some(at) = newest.into_iter().flatten().max() {
        format!("Kopie {}", labels::ago(at))
    } else {
        "An".into()
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct KeepForm {
    /// How many copies; 0 is off.
    behalten: usize,
}

pub async fn choose(State(app): State<App>, _: Admin, Form(f): Form<KeepForm>) -> Result<Redirect> {
    if f.behalten != 0 && !CHOICES.contains(&f.behalten) {
        return Err(AppError::Invalid("Diese Auswahl kenne ich nicht.".into()));
    }
    backups::choose(&app, Some(f.behalten).filter(|n| *n > 0))
        .await
        .map_err(told)?;
    Ok(Redirect::to("/sicherung?gespeichert=1"))
}

pub async fn now(State(app): State<App>, _: Admin) -> Result<Redirect> {
    match backups::run(&app).await {
        Err(BackupError::Store(e)) => return Err(e.into()),
        // The page says what is wrong.
        Err(e) => tracing::warn!("copy of the database: {e}"),
        Ok(()) => {}
    }
    Ok(Redirect::to("/sicherung"))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct KeyForm {
    /// Take a new one although there is one.
    neu: Option<u8>,
}

/// The key is in this answer only.
pub async fn new_key(
    State(app): State<App>,
    Admin(me): Admin,
    device: Key,
    Form(f): Form<KeyForm>,
) -> Result<Response> {
    auth::fresh(&app, &device).await?;
    let known = elsewhere::status(&app).await?.key;
    // Loading the answer again must not replace a key somebody has just written down.
    if known && f.neu.is_none() {
        return Ok(Redirect::to("/sicherung").into_response());
    }
    let key = elsewhere::new_key(&app).await.map_err(told_elsewhere)?;
    let page = page(&app, me, true, false, Some(Once::Key(key))).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], page).into_response())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct CloudForm {
    url: String,
    user: String,
    password: String,
}

pub async fn connect(
    State(app): State<App>,
    _: Admin,
    device: Key,
    Form(f): Form<CloudForm>,
) -> Result<Redirect> {
    auth::fresh(&app, &device).await?;
    elsewhere::connect(&app, &f.url, f.user.trim(), &f.password)
        .await
        .map_err(told_elsewhere)?;
    Ok(Redirect::to("/sicherung#cloud"))
}

pub async fn upload(State(app): State<App>, _: Admin) -> Redirect {
    elsewhere::upload_now(&app);
    Redirect::to("/sicherung#cloud")
}

pub async fn disconnect(State(app): State<App>, _: Admin) -> Result<Redirect> {
    elsewhere::disconnect(&app).await?;
    Ok(Redirect::to("/sicherung"))
}

/// The link is in this answer only.
pub async fn new_link(State(app): State<App>, Admin(me): Admin, device: Key) -> Result<Response> {
    auth::fresh(&app, &device).await?;
    let link = elsewhere::new_link(&app).await.map_err(told_elsewhere)?;
    let page = page(&app, me, true, false, Some(Once::Link(link))).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], page).into_response())
}

pub async fn no_link(State(app): State<App>, _: Admin) -> Result<Redirect> {
    elsewhere::no_link(&app).await?;
    Ok(Redirect::to("/sicherung"))
}

pub async fn download(State(app): State<App>, _: Admin) -> Result<Response> {
    sealed(&app, || ()).await
}

/// For a computer that has the link and nothing else.
pub async fn fetch(State(app): State<App>, Path(token): Path<String>) -> Result<Response> {
    if !elsewhere::opens(&app, &token).await? {
        return Err(AppError::NotFound);
    }
    let of = app.clone();
    let done = move || {
        tokio::spawn(async move {
            if let Err(e) = elsewhere::fetched(&of).await {
                tracing::warn!("a copy was fetched, but not noted: {e}");
            }
        });
    };
    sealed(&app, done).await
}

async fn sealed(app: &App, done: impl FnOnce() + Send + 'static) -> Result<Response> {
    let copy = elsewhere::seal(app).await.map_err(told_elsewhere)?;
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
        (header::CONTENT_LENGTH, copy.bytes.to_string()),
        (header::CACHE_CONTROL, "no-store".to_owned()),
        (
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", copy.name),
        ),
    ];
    Ok((headers, Body::from_stream(copy.stream(done))).into_response())
}
