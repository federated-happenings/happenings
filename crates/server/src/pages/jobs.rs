//! What is being read right now, what waits and what went wrong.

use super::{html, Page};
use crate::auth::Curator;
use crate::error::Result;
use crate::present::Person;
use crate::{agent, labels, App};
use askama::Template;
use axum::extract::{Path, State};
use axum::response::{Html, Redirect};
use chrono::Utc;
use happenings_store::Job;
use std::collections::HashMap;

/// Rows of one kind on the page.
const ROWS: usize = 30;

struct Row {
    href: String,
    name: String,
    /// Date and venue.
    place: String,
    state: String,
    /// Can be started again.
    event: Option<i64>,
}

#[derive(Template)]
#[template(path = "pages/jobs.html")]
struct JobsPage {
    page: Page,
    running: Vec<Row>,
    waiting: Vec<Row>,
    failed: Vec<Row>,
    done: Vec<Row>,
    /// Label and number.
    counts: [(&'static str, usize); 4],
    percent: usize,
    more: usize,
    has_model: bool,
    used: u32,
    limit: u32,
}

pub async fn show(State(app): State<App>, Curator(me): Curator) -> Result<Html<String>> {
    let person = Person::load(&app, me).await?;
    let tz = app.config.tz;
    let model = app.model();
    let row = |j: &Job, state: String, again: bool| Row {
        href: format!("/event/{}", j.event_id),
        name: j.title.clone(),
        place: format!("{}, {}", labels::date(j.start_date, tz), j.venue),
        state,
        event: again.then_some(j.event_id),
    };

    // Venues first: they bring the events.
    let mut running = Vec::new();
    let reading: HashMap<i64, _> = app.progress.running().into_iter().collect();
    if !reading.is_empty() {
        for c in app.store.channels().await? {
            let Some(step) = reading.get(&c.id) else {
                continue;
            };
            let venue = app.store.venue(&c.venue_id).await?.unwrap_or_default();
            running.push(Row {
                href: format!("/ort/{}", venue.id),
                name: venue.name,
                place: "Programm".into(),
                state: labels::step(*step),
                event: None,
            });
        }
    }
    let busy: HashMap<i64, _> = app.researching.running().into_iter().collect();
    let jobs = app.store.jobs(Utc::now()).await?;
    let (now, rest): (Vec<Job>, Vec<Job>) = jobs
        .into_iter()
        .partition(|j| busy.contains_key(&j.event_id));
    running.extend(
        now.iter()
            .map(|j| row(j, labels::detail_step(busy[&j.event_id]).into(), false)),
    );
    let of = |state: &str| -> Vec<&Job> { rest.iter().filter(|j| j.state == state).collect() };
    let (waiting, failed, mut done) = (of("waiting"), of("failed"), of("done"));
    done.sort_by_key(|j| std::cmp::Reverse(j.changed_at));
    let all = now.len() + rest.len();
    html(&JobsPage {
        page: Page::new("Jobs", "jobs", &person),
        counts: [
            ("Läuft", running.len()),
            ("Wartet", waiting.len()),
            ("Fertig", done.len()),
            ("Fehler", failed.len()),
        ],
        percent: (done.len() + failed.len()) * 100 / all.max(1),
        more: waiting.len().saturating_sub(ROWS),
        waiting: waiting
            .iter()
            .take(ROWS)
            .map(|j| row(j, j.note.clone(), false))
            .collect(),
        failed: failed
            .iter()
            .take(ROWS)
            .map(|j| row(j, j.note.clone(), true))
            .collect(),
        done: done
            .iter()
            .take(ROWS)
            .map(|j| {
                let mut state = j.changed_at.map(labels::ago).unwrap_or_default();
                if let Some(via) = &j.via {
                    state.push_str(&format!(", schon bekannt von {via}"));
                }
                if !j.note.is_empty() {
                    state.push_str(&format!(". {}", j.note));
                }
                row(j, state, false)
            })
            .collect(),
        running,
        has_model: model.is_some(),
        used: agent::used_today(&app).await?,
        limit: model.as_ref().map_or(0, |m| m.limit),
    })
}

/// Everything that waits or failed, at once.
pub async fn again(State(app): State<App>, _: Curator) -> Result<Redirect> {
    app.store.research_again(None).await?;
    Ok(Redirect::to("/jobs"))
}

pub async fn once_more(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
) -> Result<Redirect> {
    app.store.research_again(Some(id)).await?;
    Ok(Redirect::to("/jobs"))
}
