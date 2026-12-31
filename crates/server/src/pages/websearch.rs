//! Which search engine we ask, on the page about agents (ADR 0034).

use crate::auth::Admin;
use crate::error::{AppError, Result};
use crate::search::{self, Kind, Setup, BRAVE};
use crate::App;
use axum::extract::State;
use axum::response::Redirect;
use axum::Form;
use serde::Deserialize;
use url::Url;

/// For `components/websearch.html`.
pub struct Engine {
    pub searxng: bool,
    pub brave: bool,
    pub url: String,
    /// A key is set. It is never shown again.
    pub has_key: bool,
    pub wikipedia: bool,
    pub note: String,
}

pub async fn engine(app: &App, note: String) -> Result<Engine> {
    let setup = search::setup(app).await?;
    let is = |k: Kind| setup.as_ref().is_some_and(|s| s.kind == k);
    Ok(Engine {
        searxng: is(Kind::Searxng),
        brave: is(Kind::Brave),
        has_key: setup.as_ref().is_some_and(|s| s.key.is_some()),
        url: match &setup {
            Some(s) if s.kind == Kind::Searxng => s.url.clone(),
            _ => String::new(),
        },
        wikipedia: app.config.wikipedia_url.is_some(),
        note,
    })
}

/// Asks for something everybody knows.
pub async fn found(app: &App) -> String {
    if !search::ready(app).await {
        return "Gespeichert, ohne Suchdienst.".into();
    }
    match search::ask(app, search::KNOWN).await.map(|(hits, _)| hits) {
        Ok(hits) if hits.is_empty() => {
            "Der Suchdienst antwortet, findet aber nichts. Bei SearXNG sind vielleicht die Suchmaschinen gesperrt.".into()
        }
        Ok(hits) => format!("Gespeichert, die Suche geht. Erster Treffer: {}", hits[0].title),
        Err(e) => format!("Gespeichert, aber: {e}."),
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct EngineForm {
    /// `searxng`, `brave` or nothing.
    kind: String,
    url: String,
    /// Empty keeps the one we have.
    key: String,
}

pub async fn set(
    State(app): State<App>,
    Admin(_): Admin,
    Form(f): Form<EngineForm>,
) -> Result<Redirect> {
    let setup = match f.kind.as_str() {
        "searxng" => {
            let url = Url::parse(f.url.trim())
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
                .ok_or_else(|| {
                    AppError::Invalid(
                        "Die Adresse von SearXNG muss mit http:// oder https:// beginnen.".into(),
                    )
                })?;
            let url = url.as_str().trim_end_matches('/');
            Some(Setup {
                kind: Kind::Searxng,
                url: url.strip_suffix("/search").unwrap_or(url).into(),
                key: None,
            })
        }
        "brave" => {
            let old = search::setup(&app).await?;
            let old = old.filter(|s| s.kind == Kind::Brave).and_then(|s| s.key);
            let key = Some(f.key.trim().to_owned())
                .filter(|k| !k.is_empty())
                .or(old)
                .ok_or_else(|| AppError::Invalid("Brave braucht einen Schlüssel.".into()))?;
            Some(Setup {
                kind: Kind::Brave,
                url: BRAVE.into(),
                key: Some(key),
            })
        }
        _ => None,
    };
    search::choose(&app, setup).await?;
    Ok(Redirect::to("/agenten?suche=neu#suche"))
}
