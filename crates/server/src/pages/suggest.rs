//! Members suggest venues, curators check them.

use super::{html, Page};
use crate::auth::{Curator, Me};
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::{labels, recognise, App};
use askama::Template;
use axum::extract::{Path, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use happenings_store::{Profile, Suggestion};
use serde::Deserialize;

/// More than this at once is not a suggestion but a list.
const OPEN: usize = 10;

struct Wish {
    s: Suggestion,
    /// Without https://, short enough to read.
    site: String,
    when: String,
    /// Address of the form with everything filled in.
    check: String,
}

impl From<Suggestion> for Wish {
    fn from(s: Suggestion) -> Self {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("url", &s.url)
            .append_pair("vorschlag", &s.id.to_string())
            .finish();
        Wish {
            site: s
                .url
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_end_matches('/')
                .into(),
            when: labels::ago(s.created_at),
            check: format!("/orte/neu?{query}"),
            s,
        }
    }
}

#[derive(Template)]
#[template(path = "pages/suggest.html")]
struct SuggestPage {
    page: Page,
    url: String,
    /// Why this address is no venue.
    problem: &'static str,
    mine: Vec<Wish>,
}

/// Nobody has to check what the address gives away.
fn odd(url: &url::Url) -> Option<&'static str> {
    if recognise::is_profile(url) {
        return Some("Das ist ein Profil. Profile lesen wir nicht. Nimm die eigene Website.");
    }
    recognise::by_address(url).as_ref().map(labels::doubt)
}

/// What members see instead of the form for adding a venue.
pub async fn form(app: &App, me: Profile, url: String) -> Result<Html<String>> {
    let mine = app.store.suggestions(Some(me.id)).await?;
    let person = Person::load(app, me).await?;
    let problem = crate::reader::parse_address(&url)
        .ok()
        .and_then(|u| odd(&u));
    html(&SuggestPage {
        problem: problem.unwrap_or_default(),
        page: Page::new("Ort vorschlagen", "szene", &person).back("/orte", "Orte"),
        url,
        mine: mine.into_iter().map(Wish::from).collect(),
    })
}

#[derive(Deserialize)]
pub struct SuggestForm {
    url: String,
    #[serde(default)]
    note: String,
}

pub async fn suggest(
    State(app): State<App>,
    Me(me): Me,
    Form(f): Form<SuggestForm>,
) -> Result<Response> {
    let url = crate::reader::parse_address(&f.url).map_err(|e| AppError::Invalid(e.to_string()))?;
    if odd(&url).is_some() {
        return Ok(form(&app, me, url.into()).await?.into_response());
    }
    let url = url.to_string();
    let mine = app.store.suggestions(Some(me.id)).await?;
    if mine.iter().filter(|s| s.state == "open").count() >= OPEN {
        return Err(AppError::Invalid(format!(
            "Du hast schon {OPEN} offene Vorschläge. Warte, bis jemand sie angesehen hat."
        )));
    }
    if let Some(v) = app
        .store
        .venues()
        .await?
        .into_iter()
        .find(|v| v.url.as_deref() == Some(&url))
    {
        // Already here: that is even better than a suggestion.
        return Ok(Redirect::to(&format!("/ort/{}", v.id)).into_response());
    }
    if !mine.iter().any(|s| s.url == url && s.state == "open") {
        let note: String = f.note.trim().chars().take(300).collect();
        app.store.suggest(me.id, &url, &note).await?;
    }
    Ok(Redirect::to("/orte/neu").into_response())
}

#[derive(Template)]
#[template(path = "pages/suggestions.html")]
struct SuggestionsPage {
    page: Page,
    wishes: Vec<Wish>,
}

pub async fn list(State(app): State<App>, Curator(me): Curator) -> Result<Html<String>> {
    let open = app.store.suggestions(None).await?;
    let person = Person::load(&app, me).await?;
    html(&SuggestionsPage {
        page: Page::scene(&app, "Vorschläge", "vorschlaege", &person).await?,
        wishes: open.into_iter().map(Wish::from).collect(),
    })
}

pub async fn decline(State(app): State<App>, _: Curator, Path(id): Path<i64>) -> Result<Redirect> {
    app.store.decline_suggestion(id).await?;
    Ok(Redirect::to("/orte/vorschlaege"))
}
