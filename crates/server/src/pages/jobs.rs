//! What is being read right now, what waits and what went wrong.

use super::{html, Page};
use crate::auth::Curator;
use crate::error::Result;
use crate::present::Person;
use crate::reader::ReadError;
use crate::{agent, labels, App};
use askama::Template;
use axum::extract::{Path, State};
use axum::response::{Html, Redirect};
use chrono::Utc;
use happenings_store::{EventRow, Job};
use std::collections::HashMap;

/// Rows of one kind on the page.
const ROWS: usize = 30;
/// Nothing can be done about what waits, so the next ones are enough.
const WAITING: usize = 10;

struct Row {
    href: String,
    name: String,
    /// Date and venue.
    place: String,
    state: String,
    /// Where to start it again.
    again: Option<String>,
}

/// Two events that may be one.
struct Double {
    sides: [Side; 2],
    state: String,
}

struct Side {
    id: i64,
    title: String,
    /// Date, time and venue.
    place: String,
}

#[derive(Template)]
#[template(path = "pages/jobs.html")]
struct JobsPage {
    page: Page,
    running: Vec<Row>,
    waiting: Vec<Row>,
    failed: Vec<Row>,
    done: Vec<Row>,
    /// Artists nobody could tell from their namesakes.
    unclear: Vec<Row>,
    /// Artists the web may know.
    profiles: Vec<Row>,
    doubles: Vec<Double>,
    /// Venues that could do without the model.
    recipes: Vec<Row>,
    /// How many artists are known, unclear and not to be found.
    artists: String,
    /// Something may change soon.
    live: bool,
    /// Label and number.
    counts: [(&'static str, usize); 4],
    percent: usize,
    /// Nothing was ever done here, so there is nothing to count.
    idle: bool,
    /// Why all of them wait, if it is the same for each.
    why: String,
    more: usize,
    has_model: bool,
    /// How many questions were asked, and how many may be.
    questions: String,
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
        again: again.then(|| format!("/jobs/{}/nochmal", j.event_id)),
    };

    // Venues first: they bring the events.
    let mut running = Vec::new();
    let reading: HashMap<i64, _> = app.progress.running().into_iter().collect();
    let (mut queued, mut broken) = (Vec::new(), Vec::new());
    for c in app.store.channels().await? {
        let step = reading.get(&c.id);
        let asked = ReadError::Asked.to_string();
        let problem = c.last_error.as_ref().filter(|e| **e != asked);
        let problem = problem.or(c.doubt.as_ref());
        let new = c.last_run.is_none();
        if step.is_none() && (!c.enabled || !c.is_own() || (!new && problem.is_none())) {
            continue;
        }
        let venue = app.store.venue(&c.venue_id).await?.unwrap_or_default();
        let mut row = Row {
            href: format!("/ort/{}", venue.id),
            name: venue.name,
            place: "Programm".into(),
            state: String::new(),
            again: None,
        };
        match (step, problem) {
            (Some(step), _) => {
                row.state = labels::step(*step);
                running.push(row);
            }
            (None, Some(problem)) if !new => {
                row.state = problem.clone();
                // Reading it again answers no question.
                let again = c.doubt.is_none();
                row.again = again.then(|| format!("/ort/{}/lesen", venue.id));
                broken.push(row);
            }
            _ => queued.push(row),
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
    let matches = app.store.matches().await?;
    let number = |state: &str| matches.iter().filter(|(_, m)| m.state == state).count();
    let artists = match app.config.musicbrainz_url {
        Some(_) if !matches.is_empty() => format!(
            "{} erkannt, {} unklar, {} nicht gefunden.",
            number("done"),
            number("open"),
            number("none")
        ),
        _ => String::new(),
    };
    let unclear = matches
        .iter()
        .filter(|(_, m)| m.state == "open")
        .take(ROWS)
        .map(|(name, m)| Row {
            href: format!("/kuenstler/{}#wer", m.artist_id),
            name: name.clone(),
            place: match m.choices().as_slice() {
                [one] => format!("Ist es {}?", or_name(one)),
                many => format!("{} mit diesem Namen", many.len()),
            },
            state: String::new(),
            again: None,
        })
        .collect();
    let profiles = app.store.open_profiles().await?;
    let profiles = profiles
        .into_iter()
        .take(ROWS)
        .map(|(id, name, what)| Row {
            href: format!("/kuenstler/{id}#profil"),
            name,
            place: match what.is_empty() {
                true => "Ist es diese Person?".into(),
                false => format!("Ist es {what}?"),
            },
            state: String::new(),
            again: None,
        })
        .collect();
    let mut recipes = Vec::new();
    for r in app.store.open_recipes().await?.iter().take(ROWS) {
        let Some(c) = app.store.channel(r.channel_id).await? else {
            continue;
        };
        let venue = app.store.venue(&c.venue_id).await?.unwrap_or_default();
        recipes.push(Row {
            href: format!("/ort/{}/rezept/{}", venue.id, c.id),
            name: venue.name,
            place: labels::count(r.found().len(), "Event gefunden", "Events gefunden"),
            state: String::new(),
            again: None,
        });
    }
    let mut doubles = Vec::new();
    for p in app.store.open_pairs().await? {
        if doubles.len() == ROWS {
            break;
        }
        let (Some(a), Some(b)) = (app.store.event(p.a).await?, app.store.event(p.b).await?) else {
            continue;
        };
        let mut places = [String::new(), String::new()];
        for (e, place) in [&a, &b].into_iter().zip(&mut places) {
            let venue = app.store.venue(&e.venue_id).await?.unwrap_or_default();
            let time = match e.all_day {
                true => String::new(),
                false => format!(", {}", labels::time(e.start_date, tz)),
            };
            *place = format!("{}{time}, {}", labels::date(e.start_date, tz), venue.name);
        }
        let [of_a, of_b] = places;
        let side = |e: EventRow, place| Side {
            id: e.id,
            title: e.title,
            place,
        };
        doubles.push(Double {
            state: match (&*p.state, &model) {
                ("open", Some(_)) => "Das Sprachmodell vergleicht sie noch.".into(),
                ("open", None) => String::new(),
                _ if p.note.is_empty() => "Das Sprachmodell ist nicht sicher.".into(),
                _ => format!("Das Sprachmodell ist nicht sicher: {}", p.note),
            },
            sides: [side(a, of_a), side(b, of_b)],
        });
    }
    let of = |state: &str| -> Vec<&Job> { rest.iter().filter(|j| j.state == state).collect() };
    let (waiting, failed, mut done) = (of("waiting"), of("failed"), of("done"));
    done.sort_by_key(|j| std::cmp::Reverse(j.changed_at));
    let all = now.len() + rest.len();
    let why = match waiting.split_first() {
        Some((first, others)) if others.iter().all(|j| j.note == first.note) => first.note.clone(),
        _ => String::new(),
    };
    let looking = app.config.musicbrainz_url.is_some()
        && !app.store.due_matches(Utc::now()).await?.is_empty();
    let questions = match &model {
        Some(m) => {
            let asked = agent::asked(&app).await?;
            let week = m.week.map_or(String::new(), |w| {
                format!(", diese Woche {} von {w}", asked.week)
            });
            format!(
                "Heute {} von {} Fragen ans Sprachmodell{week}.",
                asked.today, m.limit
            )
        }
        None => String::new(),
    };
    html(&JobsPage {
        live: looking || !running.is_empty() || !waiting.is_empty() || !queued.is_empty(),
        page: Page::new("Jobs", "jobs", &person),
        counts: [
            ("Läuft", running.len()),
            ("Wartet", waiting.len() + queued.len()),
            ("Fertig", done.len()),
            ("Fehler", failed.len() + broken.len()),
        ],
        percent: (done.len() + failed.len()) * 100 / all.max(1),
        more: (waiting.len() + queued.len()).saturating_sub(WAITING),
        idle: all + running.len() + queued.len() + broken.len() == 0,
        waiting: queued
            .into_iter()
            .chain(waiting.iter().map(|j| {
                let state = if why.is_empty() { &j.note } else { "" };
                row(j, state.into(), false)
            }))
            .take(WAITING)
            .collect(),
        failed: broken
            .into_iter()
            .chain(failed.iter().map(|j| row(j, j.note.clone(), true)))
            .take(ROWS)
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
        why,
        unclear,
        profiles,
        doubles,
        recipes,
        artists,
        has_model: model.is_some(),
        questions,
    })
}

fn or_name(n: &happenings_store::Namesake) -> &str {
    if n.about.is_empty() {
        &n.name
    } else {
        &n.about
    }
}

/// Everything that waits or failed, at once.
pub async fn again(State(app): State<App>, _: Curator) -> Result<Redirect> {
    app.store.hurry_failed().await?;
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
