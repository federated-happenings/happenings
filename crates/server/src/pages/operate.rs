//! For whoever runs the instance: sources, duplicates, warnings.

use super::{html, Page};
use crate::auth::Admin;
use crate::error::Result;
use crate::present::Person;
use crate::{labels, App};
use askama::Template;
use axum::extract::State;
use axum::response::{Html, Redirect};
use axum::Form;
use happenings_store::DedupeDecision;

struct SourceRow {
    venue: String,
    name: String,
    how: &'static str,
    state: String,
    trouble: bool,
}

#[derive(Template)]
#[template(path = "pages/operate.html")]
struct OperatePage {
    page: Page,
    warnings: Vec<&'static str>,
    sources: Vec<SourceRow>,
    people: String,
    decisions: Vec<(DedupeDecision, String)>,
    peers: String,
    waiting: usize,
    model: Option<String>,
    sharing: bool,
    mail: bool,
    replies: bool,
    plugins: usize,
    /// Exhibitions with a picture from their page (ADR 0035).
    pictures: bool,
    shown: usize,
}

impl OperatePage {
    fn stuck(&self) -> bool {
        self.sources.iter().any(|s| s.trouble)
    }
}

pub async fn show(State(app): State<App>, Admin(me): Admin) -> Result<Html<String>> {
    let venues = app.store.venues().await?;
    let sources = app
        .store
        .channels()
        .await?
        .into_iter()
        .filter(|c| c.is_own())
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
    let previews = app.store.previews(None).await?;
    html(&OperatePage {
        pictures: crate::preview::pictures(&app).await?,
        shown: previews
            .values()
            .filter(|p| !p.picture_from.is_empty())
            .count(),
        page: Page::settings("Betreiben", "betreiben", &person),
        warnings,
        sources,
        people: labels::count(
            app.store.profiles().await?.len(),
            "Mensch ist",
            "Menschen sind",
        ),
        decisions: decisions.collect(),
        waiting: app
            .store
            .channels()
            .await?
            .iter()
            .filter(|c| c.kind == "web" && c.last_error.is_some())
            .count(),
        model: app.model().as_ref().map(|m| m.name.clone()),
        peers: labels::count(app.store.peers().await?.len(), "Instanz", "Instanzen"),
        sharing: crate::network::sharing(&app).await?,
        plugins: app.store.plugins().await?.len(),
        mail: app.mailer.is_some(),
        replies: app.config.imap_url.is_some(),
    })
}

/// Shows the pictures exhibitions offer, or deletes all of them.
pub async fn pictures(
    State(app): State<App>,
    _: Admin,
    Form(f): Form<super::events::FollowForm>,
) -> Result<Redirect> {
    crate::preview::set_pictures(&app, f.on == 1).await?;
    Ok(Redirect::to("/betreiben#bilder"))
}
