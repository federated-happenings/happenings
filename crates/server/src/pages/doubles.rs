//! Making one event of two and two of one, for those who look after the venues.

use crate::auth::Curator;
use crate::error::{AppError, Result};
use crate::{doubles, App};
use axum::extract::{Path, State};
use axum::response::Redirect;
use axum::Form;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Decision {
    a: i64,
    b: i64,
    /// `eins` or `zwei`.
    was: String,
    /// Asked on the page *Jobs*, so back there.
    #[serde(default)]
    jobs: bool,
}

pub async fn decide(
    State(app): State<App>,
    _: Curator,
    Form(f): Form<Decision>,
) -> Result<Redirect> {
    let left = if f.was == "eins" {
        doubles::unite(&app, f.a, f.b).await?
    } else {
        doubles::keep_apart(&app, f.a, f.b).await?;
        Some(f.a)
    };
    Ok(match (f.jobs, left) {
        (true, _) => Redirect::to("/jobs#doppelt"),
        (false, Some(id)) => Redirect::to(&format!("/event/{id}#quelle")),
        (false, None) => return Err(AppError::NotFound),
    })
}

#[derive(Deserialize)]
pub struct Source {
    quelle: i64,
}

pub async fn separate(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(f): Form<Source>,
) -> Result<Redirect> {
    let new = doubles::separate(&app, id, f.quelle).await?;
    let new = new.ok_or(AppError::NotFound)?;
    Ok(Redirect::to(&format!("/event/{new}")))
}
