//! Circles: groups by invitation, with events only they see (ADR 0051).

use super::{html, Page};
use crate::auth::Me;
use crate::error::{AppError, Result};
use crate::present::{Line, Person, Presenter, World};
use crate::App;
use askama::Template;
use axum::extract::{Path, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use happenings_store::{Circle, EventRow, Member};
use serde::Deserialize;

/// So many circles one person may be in, and so many people in one circle.
const MOST: usize = 50;
const MOST_MEMBERS: usize = 500;

#[derive(Deserialize)]
pub struct NameForm {
    name: String,
}

pub async fn begin(
    State(app): State<App>,
    Me(me): Me,
    Form(f): Form<NameForm>,
) -> Result<Redirect> {
    let name: String = f.name.trim().chars().filter(|c| !c.is_control()).collect();
    let name: String = name.chars().take(40).collect();
    if name.is_empty() {
        return Err(AppError::Invalid("Wie heißt der Kreis?".into()));
    }
    not_too_many(&app, me.id).await?;
    let id = app.store.add_circle(me.id, &name).await?;
    Ok(Redirect::to(&format!("/kreise/{id}")))
}

async fn not_too_many(app: &App, me: i64) -> Result<()> {
    match app.store.circles(me).await?.len() < MOST {
        true => Ok(()),
        false => Err(AppError::Invalid(
            "Mehr als fünfzig Kreise gehen nicht. Verlass zuerst einen.".into(),
        )),
    }
}

/// For those outside it is not there.
async fn mine(app: &App, id: i64, me: i64) -> Result<Circle> {
    app.store.circle(id, me).await?.ok_or(AppError::NotFound)
}

#[derive(Template)]
#[template(path = "pages/circle.html")]
struct CirclePage {
    page: Page,
    c: Circle,
    members: Vec<Member>,
    me: i64,
    /// Looks after it.
    leads: bool,
    link: String,
    lines: Vec<Line>,
}

pub async fn show(State(app): State<App>, Me(me): Me, Path(id): Path<i64>) -> Result<Html<String>> {
    let c = mine(&app, id, me.id).await?;
    let world = World::load(&app, Some(me.id)).await?;
    let person = Person::load(&app, me).await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: None,
    };
    let theirs = |e: &&EventRow| e.circle_id == Some(id);
    let lines = show.by_day(world.events.iter().filter(theirs));
    let page = Page::settings(&app, c.name.clone(), "freunde", &person).await?;
    html(&CirclePage {
        page: page.back("/freunde", "Leute und Kreise"),
        members: app.store.circle_members(id).await?,
        me: person.profile.id,
        leads: c.profile_id == person.profile.id,
        link: format!("{}/kreise/beitreten/{}", app.config.public_url, c.code),
        lines,
        c,
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ChangeForm {
    /// `zeigen` (with `an`), `verlassen`, and for whoever looks after it `entfernen` (with
    /// `id`), `neuer-link` and `aufloesen`.
    was: String,
    an: Option<String>,
    id: i64,
}

pub async fn change(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    Form(f): Form<ChangeForm>,
) -> Result<Redirect> {
    let c = mine(&app, id, me.id).await?;
    let here = Redirect::to(&format!("/kreise/{id}"));
    let store = &app.store;
    match f.was.as_str() {
        "zeigen" => store.show_to_circle(id, me.id, f.an.is_some()).await?,
        "verlassen" => {
            store.leave_circle(id, me.id).await?;
            return Ok(Redirect::to("/freunde#kreise"));
        }
        _ if c.profile_id != me.id => {
            return Err(AppError::Invalid(
                "Das kann nur, wer sich um den Kreis kümmert.".into(),
            ))
        }
        "entfernen" if f.id != me.id => {
            store.leave_circle(id, f.id).await?;
            // They still have the link.
            store.renew_circle_link(id).await?;
        }
        "neuer-link" => store.renew_circle_link(id).await?,
        "aufloesen" => {
            store.close_circle(id).await?;
            return Ok(Redirect::to("/freunde#kreise"));
        }
        _ => return Err(AppError::Invalid("Das kenne ich nicht.".into())),
    }
    Ok(here)
}

#[derive(Template)]
#[template(path = "pages/circle_door.html")]
struct DoorPage {
    page: Page,
    name: String,
    by: String,
    code: String,
}

/// Only asks: whoever joins is seen by the others.
pub async fn door(
    State(app): State<App>,
    Me(me): Me,
    Path(code): Path<String>,
) -> Result<Response> {
    let found = app.store.circle_by_code(&code).await?;
    let (id, name, by) = found.ok_or_else(gone)?;
    if app.store.circle(id, me.id).await?.is_some() {
        return Ok(Redirect::to(&format!("/kreise/{id}")).into_response());
    }
    let person = Person::load(&app, me).await?;
    let page = DoorPage {
        page: Page::new(name.clone(), "", &person).back("/", "Aktuell"),
        name,
        by,
        code,
    };
    Ok(html(&page)?.into_response())
}

fn gone() -> AppError {
    AppError::Invalid("Dieser Link gilt nicht mehr. Lass dir einen neuen schicken.".into())
}

pub async fn join(
    State(app): State<App>,
    Me(me): Me,
    Path(code): Path<String>,
) -> Result<Redirect> {
    let found = app.store.circle_by_code(&code).await?;
    let (id, ..) = found.ok_or_else(gone)?;
    not_too_many(&app, me.id).await?;
    if app.store.circle_members(id).await?.len() >= MOST_MEMBERS {
        return Err(AppError::Invalid("Dieser Kreis ist voll.".into()));
    }
    app.store.join_circle(id, me.id).await?;
    Ok(Redirect::to(&format!("/kreise/{id}")))
}
