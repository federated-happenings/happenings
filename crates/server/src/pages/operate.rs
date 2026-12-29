//! For whoever runs the instance: what it is and who answers for it, pictures
//! and duplicates.

use super::me::Saved;
use super::{html, Page};
use crate::auth::Admin;
use crate::community::Community;
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::{desk, door, labels, listens, network, publish, App};
use askama::Template;
use axum::extract::{Query, State};
use axum::response::{Html, Redirect};
use axum::Form;
use happenings_network::line;
use happenings_store::DedupeDecision;
use serde::Deserialize;

#[derive(Template)]
#[template(path = "pages/operate.html")]
struct OperatePage {
    page: Page,
    warnings: Vec<&'static str>,
    name: String,
    c: Community,
    mail: bool,
    replies: bool,
    /// Whether there is a key. `None`: Last.fm is off.
    lastfm: Option<bool>,
    saved: bool,
}

pub async fn show(
    State(app): State<App>,
    Admin(me): Admin,
    Query(q): Query<Saved>,
) -> Result<Html<String>> {
    let mut warnings = Vec::new();
    if app.config.admin_token.is_none() {
        warnings.push("Ohne HAPPENINGS_ADMIN_TOKEN ist jede Person, die diese Adresse erreicht, wie du angemeldet.");
    }
    if app
        .config
        .admin_token
        .as_deref()
        .is_some_and(door::is_short)
    {
        warnings.push("HAPPENINGS_ADMIN_TOKEN ist kurz und lässt sich vielleicht erraten. Nimm einen langen, zum Beispiel aus: openssl rand -hex 24");
    }
    if desk::key(&app).await?.is_some_and(|k| door::is_short(&k)) {
        warnings.push("Der Schlüssel für Agenten ist kurz und lässt sich vielleicht erraten. Mach unter Sprachmodell einen neuen.");
    }
    if app.config.public_url.contains("localhost") {
        warnings.push("HAPPENINGS_PUBLIC_URL steht noch auf localhost. Links für andere und Kalender-Feeds funktionieren so nur auf diesem Gerät.");
    }
    let person = Person::load(&app, me).await?;
    html(&OperatePage {
        page: Page::settings(&app, "Instanz", "betreiben", &person).await?,
        warnings,
        name: network::name(&app).await?,
        c: Community::load(&app).await?,
        mail: app.mailer.is_some(),
        replies: app.config.imap_url.is_some(),
        lastfm: match app.config.lastfm_url {
            Some(_) => Some(listens::key(&app).await?.is_some()),
            None => None,
        },
        saved: q.gespeichert.is_some(),
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct AboutForm {
    name: String,
    operator: String,
    contact: String,
    rules: String,
}

/// What everybody may read about the instance.
pub async fn save(State(app): State<App>, _: Admin, Form(f): Form<AboutForm>) -> Result<Redirect> {
    let short = |s: String, n: usize| -> String { s.trim().chars().take(n).collect() };
    let before = Community::load(&app).await?;
    let ready = before.missing(&app).is_empty();
    let c = Community {
        signup: before.signup,
        operator: short(f.operator, 500),
        contact: short(f.contact, 200),
        rules: short(f.rules, 5000),
    };
    // Whoever lets people in stays reachable for them.
    if let (true, Some(m)) = (ready, c.missing(&app).first()) {
        return Err(AppError::Invalid((*m).into()));
    }
    c.save(&app).await?;
    if let Some(name) = line(&f.name, 60) {
        if name != network::name(&app).await? {
            app.store.set_instance("name", &name).await?;
            // Others see the name, too.
            publish::publish(&app).await?;
        }
    }
    Ok(Redirect::to("/betreiben?gespeichert=1"))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct LastFmForm {
    key: String,
}

/// An empty key removes it.
pub async fn lastfm(
    State(app): State<App>,
    _: Admin,
    Form(f): Form<LastFmForm>,
) -> Result<Redirect> {
    let key = Some(f.key.trim()).filter(|k| !k.is_empty());
    // They are hexadecimal digits. Anything else was copied wrongly.
    if key.is_some_and(|k| !k.chars().all(|c| c.is_ascii_alphanumeric())) {
        return Err(AppError::Invalid(
            "Der Schlüssel besteht nur aus Buchstaben und Ziffern.".into(),
        ));
    }
    listens::set_key(&app, key).await?;
    Ok(Redirect::to("/betreiben?gespeichert=1#lastfm"))
}

#[derive(Template)]
#[template(path = "pages/sources.html")]
struct SourcesPage {
    page: Page,
    decisions: Vec<(DedupeDecision, String)>,
    /// Exhibitions with a picture from their page (ADR 0035).
    pictures: bool,
    shown: usize,
}

pub async fn sources(State(app): State<App>, Admin(me): Admin) -> Result<Html<String>> {
    let decisions = app.store.decisions(30).await?.into_iter().map(|d| {
        let when = labels::ago(d.decided_at);
        (d, when)
    });
    let person = Person::load(&app, me).await?;
    let previews = app.store.previews(None).await?;
    html(&SourcesPage {
        page: Page::settings(&app, "Bilder, Doppelte", "quellen", &person).await?,
        decisions: decisions.collect(),
        pictures: crate::preview::pictures(&app).await?,
        shown: previews
            .values()
            .filter(|p| !p.picture_from.is_empty())
            .count(),
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct PicturesForm {
    on: u8,
}

/// Shows the pictures exhibitions offer, or deletes all of them.
pub async fn pictures(
    State(app): State<App>,
    _: Admin,
    Form(f): Form<PicturesForm>,
) -> Result<Redirect> {
    crate::preview::set_pictures(&app, f.on == 1).await?;
    Ok(Redirect::to("/quellen#bilder"))
}
