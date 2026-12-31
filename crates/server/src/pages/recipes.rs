//! The recipe a model proposes for a source: its test run, and yes or no (ADR 0041).

use super::{html, venues, Page};
use crate::auth::Curator;
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::{labels, recipes, App};
use askama::Template;
use axum::extract::{Path, State};
use axum::response::{Html, Redirect};
use axum::Form;
use happenings_store::{Channel, ChannelRecipe};
use serde::Deserialize;

/// An event the test run found.
struct Found {
    title: String,
    when: String,
    /// Kind, price and people, as far as they were found.
    more: String,
    cancelled: bool,
}

#[derive(Template)]
#[template(path = "pages/recipe.html")]
struct RecipePage {
    page: Page,
    recipe: ChannelRecipe,
    found: Vec<Found>,
    count: String,
    lost: Vec<String>,
    /// The recipe itself: the proposal, or else the one in use.
    text: String,
    has_model: bool,
}

async fn source(app: &App, venue: &str, id: i64) -> Result<Channel> {
    let channel = app.store.channel(id).await?;
    channel
        .filter(|c| c.venue_id == venue && c.is_own())
        .ok_or(AppError::NotFound)
}

pub async fn show(
    State(app): State<App>,
    Curator(me): Curator,
    Path((id, channel)): Path<(String, i64)>,
) -> Result<Html<String>> {
    source(&app, &id, channel).await?;
    let recipe = app.store.recipe(channel).await?;
    let recipe = recipe.ok_or(AppError::NotFound)?;
    let venue = app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    let person = Person::load(&app, me).await?;
    let found: Vec<Found> = recipe
        .found()
        .into_iter()
        .map(|c| {
            let mut more = vec![labels::kind(c.schema_type).to_owned()];
            more.extend(c.price.clone());
            more.extend((!c.performers.is_empty()).then(|| c.performers.join(", ")));
            more.retain(|m| !m.is_empty());
            Found {
                when: recipes::moment(&app, c.start_date, c.all_day),
                more: more.join(", "),
                cancelled: c.status == happenings_core::EventStatus::Cancelled,
                title: c.title,
            }
        })
        .collect();
    html(&RecipePage {
        page: Page::new("Rezept", "szene", &person).back(format!("/ort/{id}"), venue.name),
        count: labels::count(found.len(), "Event", "Events"),
        found,
        lost: recipe.lost(),
        text: recipe
            .proposal
            .clone()
            .or(recipe.used.clone())
            .unwrap_or_default(),
        has_model: app.model().is_some(),
        recipe,
    })
}

#[derive(Deserialize)]
pub struct Decision {
    /// `ja`, `nein`, `neu` (propose another one) or `aus` (do not use it any more).
    was: String,
}

pub async fn decide(
    State(app): State<App>,
    curator: Curator,
    Path((id, channel)): Path<(String, i64)>,
    Form(f): Form<Decision>,
) -> Result<Redirect> {
    source(&app, &id, channel).await?;
    let old = app.store.recipe(channel).await?;
    let old = old.ok_or(AppError::NotFound)?;
    let blank = ChannelRecipe {
        channel_id: channel,
        used: old.used.clone(),
        ..ChannelRecipe::default()
    };
    let new = match f.was.as_str() {
        "ja" if old.proposal.is_some() => ChannelRecipe {
            used: old.proposal,
            model: old.model,
            ..blank
        },
        "nein" => ChannelRecipe {
            state: "refused".into(),
            ..blank
        },
        "neu" => ChannelRecipe {
            state: "again".into(),
            ..blank
        },
        // Nobody wants the next one at once.
        "aus" => ChannelRecipe {
            state: "refused".into(),
            used: None,
            ..blank
        },
        _ => return Err(AppError::NotFound),
    };
    let changed = new.used != old.used;
    app.store
        .forget_verdict(crate::judge::RECIPE, channel, 0)
        .await?;
    app.store.save_recipe(&new).await?;
    match changed {
        true => venues::read_now(State(app), curator, Path(id)).await,
        false => Ok(Redirect::to(&format!("/ort/{id}/rezept/{channel}"))),
    }
}
