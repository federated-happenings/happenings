//! For whoever runs the instance: sources, duplicates, test people, warnings.

use super::{html, Page};
use crate::auth::Owner;
use crate::error::Result;
use crate::present::Person;
use crate::{labels, App};
use askama::Template;
use axum::extract::{Path, State};
use axum::response::{Html, Redirect};
use axum::Form;
use happenings_store::DedupeDecision;
use serde::Deserialize;

struct SourceRow {
    venue: String,
    name: String,
    how: &'static str,
    state: String,
    trouble: bool,
}

struct PersonRow {
    id: i64,
    name: String,
    link: String,
    seen: String,
}

#[derive(Template)]
#[template(path = "pages/operate.html")]
struct OperatePage {
    page: Page,
    warnings: Vec<&'static str>,
    sources: Vec<SourceRow>,
    people: Vec<PersonRow>,
    decisions: Vec<(DedupeDecision, String)>,
    peers: String,
    waiting: usize,
    model: Option<String>,
    sharing: bool,
    mail: bool,
    replies: bool,
}

pub async fn show(State(app): State<App>, Owner(me): Owner) -> Result<Html<String>> {
    let venues = app.store.venues().await?;
    let sources = app
        .store
        .channels()
        .await?
        .into_iter()
        .filter(|c| c.kind != happenings_store::PEER)
        .map(|c| SourceRow {
            name: venues
                .iter()
                .find(|v| v.id == c.venue_id)
                .map(|v| v.name.clone())
                .unwrap_or_default(),
            how: c
                .extractor
                .as_deref()
                .map_or("noch nicht gelesen", labels::extractor),
            trouble: c.last_error.is_some(),
            state: match (&c.last_error, c.last_success) {
                (Some(e), _) => e.clone(),
                (None, Some(t)) => format!("gelesen {}", labels::ago(t)),
                (None, None) => "wird gleich gelesen".into(),
            },
            venue: c.venue_id,
        })
        .collect();
    let people = app
        .store
        .profiles()
        .await?
        .into_iter()
        .filter(|p| !p.is_owner)
        .map(|p| PersonRow {
            id: p.id,
            link: format!("{}/p/{}", app.config.public_url, p.secret),
            seen: p.seen_at.map_or("noch nie hier".into(), |t| {
                format!("zuletzt {}", labels::ago(t))
            }),
            name: p.name,
        })
        .collect();
    let decisions = app.store.decisions(30).await?.into_iter().map(|d| {
        let when = labels::ago(d.decided_at);
        (d, when)
    });
    let mut warnings = Vec::new();
    if app.config.admin_token.is_none() {
        warnings.push("Ohne HAPPENINGS_ADMIN_TOKEN ist jede Person, die diese Adresse erreicht, wie du angemeldet.");
    }
    if app.config.public_url.contains("localhost") {
        warnings.push("HAPPENINGS_PUBLIC_URL steht noch auf localhost. Links für andere und Kalender-Feeds funktionieren so nur auf diesem Gerät.");
    }
    let person = Person::load(&app, me).await?;
    html(&OperatePage {
        page: Page::new("Betreiben", "mehr", &person).back("/mehr", "Mehr"),
        warnings,
        sources,
        people,
        decisions: decisions.collect(),
        waiting: app
            .store
            .channels()
            .await?
            .iter()
            .filter(|c| c.kind == "web" && c.last_error.is_some())
            .count(),
        model: app.model.as_ref().map(|m| m.name.clone()),
        peers: labels::count(app.store.peers().await?.len(), "Instanz", "Instanzen"),
        sharing: crate::network::sharing(&app).await?,
        mail: app.mailer.is_some(),
        replies: app.config.imap_url.is_some(),
    })
}

#[derive(Deserialize)]
pub struct PersonForm {
    name: String,
}

pub async fn add_person(
    State(app): State<App>,
    _: Owner,
    Form(f): Form<PersonForm>,
) -> Result<Redirect> {
    let name: String = f.name.trim().chars().take(40).collect();
    app.store
        .create_profile(if name.is_empty() { "Testperson" } else { &name }, false)
        .await?;
    Ok(Redirect::to("/betreiben#personen"))
}

pub async fn remove_person(
    State(app): State<App>,
    _: Owner,
    Path(id): Path<i64>,
) -> Result<Redirect> {
    app.store.delete_profile(id).await?;
    Ok(Redirect::to("/betreiben#personen"))
}
