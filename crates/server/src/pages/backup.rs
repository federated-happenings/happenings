//! Copies of the database on another disk, for whoever runs the instance (ADR 0058).

use super::me::Saved;
use super::{html, Page};
use crate::auth::Admin;
use crate::backups::{self, BackupError, Status, CHOICES};
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::{labels, App};
use askama::Template;
use axum::extract::{Query, State};
use axum::response::{Html, Redirect};
use axum::Form;
use chrono::Utc;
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
    Query(q): Query<Saved>,
) -> Result<Html<String>> {
    let person = Person::load(&app, me).await?;
    let s = backups::status(&app).await?;
    let copies = s.copies.iter().take(SHOWN).map(|c| {
        let when = labels::moment(c.at, false, app.config.tz);
        (when, size(c.bytes))
    });
    html(&BackupPage {
        page: Page::settings(&app, "Sicherung", "sicherung", &person).await?,
        copies: copies.collect(),
        more: s.copies.len().saturating_sub(SHOWN),
        choices: CHOICES,
        s,
        saved: q.gespeichert.is_some(),
    })
}

/// How it stands, in the list of the settings.
pub async fn about(app: &App) -> Result<String> {
    let s = backups::status(app).await?;
    Ok(match (s.keep, s.trouble, s.copies.first()) {
        (None, ..) => "Aus".into(),
        _ if backups::late(app, Utc::now()).await? => "Keine neue Kopie".into(),
        (_, Some(_), _) => "Klappt gerade nicht".into(),
        (_, _, Some(c)) => format!("Kopie {}", labels::ago(c.at)),
        _ => "An".into(),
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
