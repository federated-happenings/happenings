//! Which model tells what events are alike, on the page about models (ADR 0046).

use super::agents::model_address;
use crate::auth::Admin;
use crate::error::{AppError, Result};
use crate::similar::{self, Setup};
use crate::{labels, App};
use axum::extract::State;
use axum::response::Redirect;
use axum::Form;
use chrono::Utc;
use serde::Deserialize;
use url::Url;

/// For `components/similar.html`.
pub struct Comparing {
    /// Empty: none.
    pub name: String,
    pub url: String,
    /// Address of the language model, if there is one.
    pub beside: String,
    /// A key is set. It is never shown again.
    pub has_key: bool,
    pub state: String,
    pub note: String,
}

pub async fn comparing(app: &App, note: String) -> Result<Comparing> {
    let setup = similar::setup(app).await?;
    let now = similar::status(app);
    let state = match (app.similar.trouble(), now.missing) {
        (Some(why), _) => format!("{why}. Wir versuchen es alle zehn Minuten wieder."),
        (None, 0) => format!(
            "{} verglichen.",
            labels::count(now.events, "Event", "Events")
        ),
        (None, _) if now.events == 0 => "Es liest gerade die Events.".into(),
        (None, n) => format!(
            "Noch zu wenige Events zum Vergleichen, {} noch.",
            labels::count(n, "fehlt", "fehlen")
        ),
    };
    Ok(Comparing {
        url: setup
            .as_ref()
            .and_then(|s| s.url.clone())
            .unwrap_or_default(),
        has_key: setup.as_ref().is_some_and(|s| s.key.is_some()),
        name: setup.map(|s| s.model).unwrap_or_default(),
        beside: app.model().map(|m| m.address.clone()).unwrap_or_default(),
        state,
        note,
    })
}

/// Tries it out on three evenings.
pub async fn tried(app: &App) -> String {
    match similar::check(app).await {
        Ok(None) => "Gespeichert, ohne Vergleich.".into(),
        Ok(Some(true)) => "Gespeichert, das Modell vergleicht richtig.".into(),
        Ok(Some(false)) => "Gespeichert, aber im Test hielt das Modell die falschen Events für ähnlich. Nimm eins, das Deutsch kann.".into(),
        Err(e) => format!("Gespeichert, aber: {e}."),
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct CompareForm {
    name: String,
    /// Empty: where the language model is.
    url: String,
    /// Empty keeps the one we have, as long as the server stays the same.
    key: String,
    /// `off`; otherwise the fields count.
    set: String,
}

pub async fn set(
    State(app): State<App>,
    Admin(_): Admin,
    Form(f): Form<CompareForm>,
) -> Result<Redirect> {
    let model = f.name.trim().to_owned();
    let setup = if f.set == "off" {
        None
    } else if model.is_empty() {
        return Err(AppError::Invalid("Trag ein, wie das Modell heißt.".into()));
    } else {
        let url = match f.url.trim() {
            "" if app.model().is_some() => None,
            typed => Some(model_address(typed).ok_or_else(|| {
                AppError::Invalid("Die Adresse muss mit http:// oder https:// beginnen.".into())
            })?),
        };
        let server = |u: &Option<Url>| u.as_ref().map(|u| u.origin());
        let old = similar::setup(&app).await?.filter(|old| {
            let before = old.url.as_ref().and_then(|u| Url::parse(u).ok());
            server(&before) == server(&url)
        });
        let typed = Some(f.key.trim().to_owned()).filter(|k| !k.is_empty());
        Some(Setup {
            url: url.map(|u| u.to_string()),
            model,
            key: typed.or(old.and_then(|s| s.key)),
        })
    };
    similar::choose(&app, setup).await?;
    // Reading everything for the first time may take minutes.
    let later = app.clone();
    tokio::spawn(async move {
        if let Err(e) = similar::round(&later, Utc::now()).await {
            tracing::warn!("similar events: {e}");
        }
    });
    Ok(Redirect::to("/agenten?aehnlich=neu#aehnlich"))
}
