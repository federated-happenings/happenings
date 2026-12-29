//! Subscribable calendars. Calendar apps have no cookies, so the address carries a key.

use crate::error::{AppError, Result};
use crate::present::Person;
use crate::{auth, invites, labels, reminders, App};
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use chrono::{Duration, Utc};
use happenings_core::choice::plain;
use happenings_core::repeats::names;
use happenings_core::{Answer, SchemaType};
use happenings_output_ical::{calendar, Item};
use happenings_store::{EventRow, Profile};

/// `what` is `me`, `ort/<id>`, `ort/<id>/reihe/<words>`, `kuenstler/<id>` or `art/<schema type>`.
pub fn address(app: &App, p: &Profile, what: &str) -> String {
    format!(
        "{}/feeds/{}/{what}.ics",
        app.config.public_url,
        auth::feed_key(p)
    )
}

async fn person(app: &App, key: &str) -> Result<Profile> {
    app.store
        .profiles()
        .await?
        .into_iter()
        .find(|p| auth::feed_key(p) == key)
        .ok_or(AppError::NotFound)
}

fn stem(file: &str) -> Result<&str> {
    file.strip_suffix(".ics").ok_or(AppError::NotFound)
}

async fn feed(
    app: &App,
    p: &Profile,
    name: &str,
    more: Vec<Item>,
    keep: impl Fn(&EventRow) -> Option<bool>,
) -> Result<Response> {
    let venues = app.store.venues_for(Some(p.id)).await?;
    let mut items: Vec<_> = app
        .store
        .upcoming_for(Utc::now(), Some(p.id))
        .await?
        .iter()
        .filter_map(|e| {
            let tentative = keep(e)?;
            let venue = venues
                .iter()
                .find(|v| v.id == e.venue_id)
                .cloned()
                .unwrap_or_default();
            let mut item = invites::item(app, e, &venue);
            item.tentative = tentative;
            Some(item)
        })
        .collect();
    items.extend(more);
    let text = calendar(name, None, &items, Utc::now());
    Ok((
        [(header::CONTENT_TYPE, "text/calendar; charset=utf-8")],
        text,
    )
        .into_response())
}

/// A day two weeks before an exhibition they want to see closes. Calendars ask rarely, so it is
/// there from the start.
fn closing(app: &App, person: &Person, e: &EventRow) -> Option<Item> {
    let tz = app.config.tz;
    let last = reminders::last_day(e, tz);
    let day = reminders::first_call(last);
    let opens = e.start_date.with_timezone(&tz).date_naive();
    let wants = matches!(person.answer(e.id), Answer::Yes | Answer::Maybe);
    let run = e.kind() == SchemaType::ExhibitionEvent && e.is_run() && !e.cancelled();
    // A short one closes before anybody has to be reminded of it.
    if !wants || !run || person.seen.contains_key(&e.id) || day <= opens {
        return None;
    }
    let start = day.and_time(chrono::NaiveTime::MIN).and_utc();
    Some(Item {
        uid: format!("closing-{}@happenings", e.id),
        sequence: 0,
        title: format!("{}: nur noch bis {}", e.title, last.format("%-d.%-m.")),
        start,
        end: start + Duration::hours(24),
        days: Some((day, day)),
        location: String::new(),
        description: String::new(),
        url: Some(format!("{}/event/{}", app.config.public_url, e.id)),
        cancelled: false,
        tentative: false,
        extra: Vec::new(),
    })
}

/// What they should not miss: sales until they have a ticket, and exhibitions about to close.
async fn calls(app: &App, p: &Profile) -> Result<Vec<Item>> {
    if !p.settings.remind {
        return Ok(Vec::new());
    }
    let now = Utc::now();
    let person = Person::load(app, p.clone()).await?;
    let events = app.store.upcoming_for(now, Some(p.id)).await?;
    let mut out = Vec::new();
    for e in &events {
        out.extend(closing(app, &person, e));
        if person.sale(e, now).is_none() {
            continue;
        }
        for s in e.sales.iter().filter(|s| !s.over(now)) {
            let day = s.start.with_timezone(&app.config.tz).date_naive();
            let name = Some(s.label.as_str()).filter(|l| !l.is_empty());
            out.push(Item {
                uid: format!("sale-{}-{}@happenings", e.id, s.start.timestamp()),
                sequence: 0,
                title: format!("{}: {}", e.title, name.unwrap_or("Vorverkauf")),
                start: s.start,
                end: s.start + Duration::minutes(30),
                days: s.all_day.then_some((day, day)),
                location: String::new(),
                description: s.note.clone().unwrap_or_default(),
                url: e.ticket_url.clone().or_else(|| e.url.clone()),
                cancelled: false,
                tentative: false,
                extra: Vec::new(),
            });
        }
    }
    Ok(out)
}

pub async fn me(
    State(app): State<App>,
    Path((key, file)): Path<(String, String)>,
) -> Result<Response> {
    if stem(&file)? != "me" {
        return Err(AppError::NotFound);
    }
    let p = person(&app, &key).await?;
    let answers = app.store.answers(p.id).await?;
    let calls = calls(&app, &p).await?;
    feed(&app, &p, "happenings", calls, |e| {
        match answers.get(&e.id) {
            Some(Answer::Yes) => Some(false),
            Some(Answer::Maybe) => Some(true),
            _ => None,
        }
    })
    .await
}

pub async fn venue(
    State(app): State<App>,
    Path((key, file)): Path<(String, String)>,
) -> Result<Response> {
    let p = person(&app, &key).await?;
    let id = stem(&file)?;
    let v = app.store.venue(id).await?.ok_or(AppError::NotFound)?;
    feed(&app, &p, &v.name, Vec::new(), |e| {
        e.belongs_to(id).then_some(false)
    })
    .await
}

pub async fn series(
    State(app): State<App>,
    Path((key, venue, file)): Path<(String, String, String)>,
) -> Result<Response> {
    let p = person(&app, &key).await?;
    let words = plain(stem(&file)?);
    let name = super::series::name(&app, p.id, &venue, &words).await?;
    feed(&app, &p, &name, Vec::new(), |e| {
        (e.belongs_to(&venue) && names(&e.title, &words)).then_some(false)
    })
    .await
}

pub async fn artist(
    State(app): State<App>,
    Path((key, file)): Path<(String, String)>,
) -> Result<Response> {
    let p = person(&app, &key).await?;
    let id: i64 = stem(&file)?.parse().map_err(|_| AppError::NotFound)?;
    let a = app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    feed(&app, &p, &a.name, Vec::new(), |e| {
        e.artists.iter().any(|x| x.id == id).then_some(false)
    })
    .await
}

pub async fn kind(
    State(app): State<App>,
    Path((key, file)): Path<(String, String)>,
) -> Result<Response> {
    let p = person(&app, &key).await?;
    let t: SchemaType = stem(&file)?.parse().map_err(|()| AppError::NotFound)?;
    feed(&app, &p, labels::kind(t), Vec::new(), |e| {
        (e.kind() == t).then_some(false)
    })
    .await
}
