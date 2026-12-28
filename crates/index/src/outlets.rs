//! Telling other networks what is on (ADR 0049). What is new, has changed or is withdrawn is
//! worked out here, the same for all; how a network hears of it is up to its outlet.

use crate::event::{self, Found};
use crate::store::{Told, PER_DAY};
use crate::{page, App, Inner, Result};
use askama::Template;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use chrono::{DateTime, Utc};
use happenings_core::EventStatus;
use happenings_network::{Body, Venue};
use happenings_outlet::{Answer, Calendar, News, Notice, Outlet, Shelf};
use happenings_poster::words;
use serde::Deserialize;

/// How often we look for news.
const PAUSE: std::time::Duration = std::time::Duration::from_secs(60);
const BATCH: i64 = 200;

pub fn start(app: App) {
    for outlet in &app.settings.outlets {
        outlet.start();
    }
    tokio::spawn(async move {
        loop {
            for outlet in &app.settings.outlets {
                if let Err(e) = tell(&app, outlet.as_ref(), Utc::now()).await {
                    tracing::error!("{}: {e:#}", outlet.network());
                }
            }
            tokio::time::sleep(PAUSE).await;
        }
    });
}

pub(crate) async fn tell(
    app: &Inner,
    outlet: &dyn Outlet,
    now: DateTime<Utc>,
) -> anyhow::Result<()> {
    announce(app, outlet, now).await?;
    withdraw(app, outlet, now).await?;
    for calendar in app.store.farewells(outlet.network(), now).await? {
        let news = News::Closed {
            calendar: &calendar,
        };
        outlet.tell(news, now).await?;
        app.store.farewell_said(outlet.network(), &calendar).await?;
    }
    Ok(())
}

/// "event/7" → "7", if it fits into an address.
fn short(id: &str) -> Option<&str> {
    let id = id.strip_prefix("event/")?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    (!id.is_empty() && id.bytes().all(plain)).then_some(id)
}

fn address(app: &Inner, t: &Told) -> String {
    let id = short(&t.id).unwrap_or_default();
    format!("{}/i/{}/e/{id}", app.settings.url, t.author)
}

fn time(ms: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms).unwrap_or_default()
}

async fn find(app: &Inner, author: &str, id: &str) -> anyhow::Result<Option<Found>> {
    match short(id) {
        Some(id) => event::find(app, author, id).await.map_err(|e| e.0),
        None => Ok(None),
    }
}

fn notice(app: &Inner, t: &Told, f: Found) -> Notice {
    Notice {
        calendar: t.handle.clone(),
        page: address(app, t),
        event: f.event,
        venue: f.venue,
        first: time(t.first),
        changed: time(t.changed),
    }
}

/// Events that are new or have changed. The outlet hears of them before we remember it, so
/// that a crash in between repeats something rather than losing it.
async fn announce(app: &Inner, outlet: &dyn Outlet, now: DateTime<Utc>) -> anyhow::Result<()> {
    let network = outlet.network();
    let at = now.timestamp_millis();
    for n in app.store.news(network, now, BATCH).await? {
        let known = app.store.told(network, &n.author, &n.id).await?;
        let mut told = known.unwrap_or_else(|| Told {
            network: network.into(),
            author: n.author.clone(),
            id: n.id.clone(),
            handle: String::new(),
            seq: 0,
            digest: String::new(),
            first: at,
            changed: at,
            ends: n.ends,
            loud: false,
            gone: true,
        });
        (told.seq, told.ends) = (n.seq, n.ends);
        // Invented events stay among instances that try things out.
        let fit = |f: &Found| f.event.provenance.extractor != "demo" && !f.venue.name.is_empty();
        let Some(found) = find(app, &n.author, &n.id).await?.filter(fit) else {
            // Nothing to tell, and no need to look again before it changes.
            app.store.remember(&told).await?;
            continue;
        };
        if told.handle.is_empty() {
            let venue = &found.venue;
            told.handle = app.store.calendar_for(&n.author, &n.venue, venue).await?;
            if app.store.calendar(network, &told.handle).await?.is_none() {
                continue;
            }
        }
        let mut notice = notice(app, &told, found);
        let digest = outlet.digest(&notice);
        let new = told.gone;
        if !new && told.digest == digest {
            app.store.remember(&told).await?;
            continue;
        }
        if new {
            told.loud = outlet.heard(&told.handle).await?;
            let today = app.store.told_today(network, &told.handle, now).await?;
            if told.loud && today >= PER_DAY {
                continue;
            }
            told.first = at;
        }
        (told.digest, told.gone, told.changed) = (digest, false, at);
        (notice.first, notice.changed) = (time(told.first), now);
        let news = match new {
            true => News::New(&notice),
            false => News::Changed(&notice),
        };
        outlet.tell(news, now).await?;
        app.store.remember(&told).await?;
    }
    Ok(())
}

async fn withdraw(app: &Inner, outlet: &dyn Outlet, now: DateTime<Utc>) -> anyhow::Result<()> {
    for mut t in app.store.withdrawn(outlet.network(), now, BATCH).await? {
        let page = address(app, &t);
        let news = News::Withdrawn {
            calendar: &t.handle,
            page: &page,
        };
        outlet.tell(news, now).await?;
        // Should we be allowed to again, it is news once more.
        (t.gone, t.seq) = (true, -1);
        app.store.remember(&t).await?;
    }
    Ok(())
}

async fn venue(app: &Inner, author: &str, id: &str) -> anyhow::Result<Option<Venue>> {
    let record = app.store.record(author, id).await?;
    Ok(
        match record.and_then(|s| s.open(author).ok()).map(|r| r.body) {
            Some(Body::Venue(v)) => v.accept(),
            _ => None,
        },
    )
}

async fn describe(
    app: &Inner,
    known: Option<crate::store::Calendar>,
) -> anyhow::Result<Option<Calendar>> {
    let Some(c) = known else {
        return Ok(None);
    };
    let Some(venue) = venue(app, &c.author, &c.venue).await? else {
        return Ok(None);
    };
    let author = app.store.author(&c.author).await?;
    let from = author.map(|a| a.name).filter(|n| !n.is_empty());
    Ok(Some(Calendar {
        page: format!("{}/k/{}", app.settings.url, c.handle),
        handle: c.handle,
        venue,
        from: from.unwrap_or_else(|| "Ohne Namen".into()),
        since: time(c.created_at),
    }))
}

impl Shelf for Inner {
    fn calendar<'a>(&'a self, network: &'a str, handle: &'a str) -> Answer<'a, Option<Calendar>> {
        Box::pin(async move { describe(self, self.store.calendar(network, handle).await?).await })
    }

    fn programme<'a>(
        &'a self,
        network: &'a str,
        handle: &'a str,
        limit: usize,
    ) -> Answer<'a, Vec<Notice>> {
        Box::pin(async move {
            let mut out = Vec::new();
            for t in self.store.programme(network, handle, limit as i64).await? {
                if let Some(f) = find(self, &t.author, &t.id).await? {
                    out.push(notice(self, &t, f));
                }
            }
            Ok(out)
        })
    }
}

/// The page of an event in the form of a network that asks for it. `None`: it is a person.
pub(crate) async fn event(
    app: &App,
    key: &str,
    id: &str,
    headers: &HeaderMap,
) -> Result<Option<Response>> {
    let Some(outlet) = app.settings.outlets.iter().find(|o| o.wants(headers)) else {
        return Ok(None);
    };
    let (network, id) = (outlet.network(), format!("event/{id}"));
    let missing = Ok(Some(StatusCode::NOT_FOUND.into_response()));
    let told = app.store.told(network, key, &id).await?;
    let Some(told) = told.filter(|t| !t.gone) else {
        return missing;
    };
    if app.store.calendar(network, &told.handle).await?.is_none() {
        return missing;
    }
    let Some(found) = find(app, key, &id).await? else {
        return missing;
    };
    let answer = outlet.show(&notice(app, &told, found));
    Ok(Some(answer.unwrap_or_else(|| {
        StatusCode::NOT_ACCEPTABLE.into_response()
    })))
}

struct Row {
    href: String,
    title: String,
    when: String,
}

#[derive(Template)]
#[template(path = "calendar.html")]
struct CalendarPage {
    name: String,
    from: String,
    website: Option<String>,
    /// Whom the venue can ask, as a link and as text.
    contact: Option<(String, String)>,
    closed: bool,
    operator: bool,
    handle: String,
    addresses: Vec<String>,
    events: Vec<Row>,
}

/// `/k/<handle>`: a calendar for people, with its names in all networks.
pub async fn calendar(
    State(app): State<App>,
    Path(handle): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    let outlets = &app.settings.outlets;
    let known = match outlets.is_empty() {
        true => None,
        false => app.store.any_calendar(&handle).await?,
    };
    let (Some(c), Some(about)) = (known.clone(), describe(&app, known).await?) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let mut addresses = Vec::new();
    for o in outlets {
        if app.store.calendar(o.network(), &handle).await?.is_some() {
            addresses.push(o.address(&handle));
        }
    }
    let closed = c.closed_at.is_some();
    let ids = match closed {
        true => Vec::new(),
        false => app.store.at_venue(&c.author, &c.venue, 50).await?,
    };
    let mut events = Vec::new();
    for id in ids {
        if let Some(f) = find(&app, &c.author, &id).await? {
            let e = &f.event;
            let (date, time) = words::when(
                e.start_date,
                e.end_date,
                e.all_day,
                Utc::now(),
                app.settings.tz,
            );
            events.push(Row {
                href: format!("/i/{}/e/{}", c.author, short(&id).unwrap_or_default()),
                when: match e.status {
                    EventStatus::Cancelled => format!("Abgesagt, {date}"),
                    EventStatus::Scheduled => format!("{date} {time}").trim_end().to_owned(),
                },
                title: f.event.title,
            });
        }
    }
    let mut response = page(&CalendarPage {
        name: about.venue.name,
        from: about.from,
        website: about.venue.url,
        contact: app.settings.contact.as_deref().map(reach),
        closed,
        operator: crate::is_operator(&app, &headers),
        handle,
        addresses,
        events,
    })?;
    if closed {
        *response.status_mut() = StatusCode::GONE;
    }
    let noindex = HeaderValue::from_static("noindex");
    response.headers_mut().insert("x-robots-tag", noindex);
    Ok(response)
}

/// A mail address or a web address, to click on and to read.
fn reach(contact: &str) -> (String, String) {
    match contact.split_once("://") {
        Some((_, text)) => (contact.into(), text.trim_end_matches('/').into()),
        None => (format!("mailto:{contact}"), contact.into()),
    }
}

#[derive(Deserialize)]
pub struct CloseForm {
    #[serde(default)]
    closed: bool,
}

/// Whoever runs the index closes a calendar because the venue asked for it.
pub async fn close(
    State(app): State<App>,
    Path(handle): Path<String>,
    headers: HeaderMap,
    Form(f): Form<CloseForm>,
) -> Result<Response> {
    if !crate::is_operator(&app, &headers) {
        return Ok(StatusCode::FORBIDDEN.into_response());
    }
    app.store.close(&handle, f.closed).await?;
    Ok(Redirect::to(&format!("/k/{handle}")).into_response())
}

/// Where an author's calendars are and what they are called, for its page.
pub async fn names(app: &App, author: &str) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    for (handle, network) in app.store.calendars(author).await? {
        let outlet = app.settings.outlets.iter().find(|o| o.network() == network);
        if let Some(o) = outlet {
            out.push((format!("/k/{handle}"), o.address(&handle)));
        }
    }
    Ok(out)
}

/// Pages that look different to servers and to people.
pub fn varies(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::VARY, HeaderValue::from_static("Accept"));
    response
}
