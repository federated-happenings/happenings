//! A single event for people who have no Happenings: the page behind a shared link, its
//! picture and its calendar entry (ADR 0020).

use crate::{outlets, page, App, Inner, Result};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::{Duration, Utc};
use happenings_core::look::{self, Theme};
use happenings_core::{EventCandidate, EventStatus};
use happenings_network::{artist_id, Body, Venue};
use happenings_output_ical::{calendar, Item};
use happenings_poster::{words, Format, Poster};
use serde::Deserialize;

pub(crate) struct Found {
    pub author: String,
    /// The author's name.
    from: String,
    pub event: EventCandidate,
    pub venue: Venue,
    poster: Poster,
}

pub(crate) async fn find(app: &Inner, key: &str, id: &str) -> Result<Option<Found>> {
    let Some(author) = app.store.author(key).await?.filter(|a| a.state == "open") else {
        return Ok(None);
    };
    // Checked when it came in, and only we have written here since.
    let open = |s: happenings_network::Signed| s.open(key).ok().map(|r| r.body);
    let record = app.store.record(key, &format!("event/{id}")).await?;
    let Some(Body::Event { venue, event }) = record.and_then(open) else {
        return Ok(None);
    };
    let Some(event) = happenings_network::accept_event(*event, Utc::now()) else {
        return Ok(None);
    };
    let venue = match app.store.record(key, &venue).await?.and_then(open) {
        Some(Body::Venue(v)) => v.accept().unwrap_or_default(),
        _ => Venue::default(),
    };
    let mut artist = None;
    for name in &event.performers {
        let record = app.store.record(key, &artist_id(name)).await?;
        if let Some(Body::Artist(a)) = record.and_then(open) {
            artist = a.accept().filter(|a| a.dressed());
            if artist.is_some() {
                break;
            }
        }
    }
    let (date, time) = words::when(
        event.start_date,
        event.end_date,
        event.all_day,
        chrono::Utc::now(),
        app.settings.tz,
    );
    let mut poster = Poster {
        title: event.title.clone(),
        venue: venue.name.clone(),
        city: venue.city.clone(),
        kind: words::kind(event.schema_type).into(),
        date,
        time,
        price: event.price.clone().unwrap_or_default(),
        cancelled: event.status == EventStatus::Cancelled,
        ..Poster::default()
    };
    let print = event.details.as_ref().and_then(|d| d.poster.as_ref());
    let own = event.look.as_ref().or(print.map(|p| &p.look));
    let look = match (own, &artist, &venue.paper) {
        (Some(l), ..) => Some((l.paper.as_str(), Some(l.ink.as_str()), l.face.as_deref())),
        (None, Some(a), _) => Some((a.paper.as_str(), Some(a.ink.as_str()), a.face.as_deref())),
        (None, None, Some(p)) => Some((p.as_str(), venue.ink.as_deref(), venue.face.as_deref())),
        _ => None,
    };
    let stock = event.schema_type.stock();
    poster.dress(look, stock);
    (poster.motif, poster.accent) = match print {
        Some(p) => (p.motif.clone(), Some(p.accent.clone())),
        None => (
            happenings_poster::motif::invent(&event.performers, &event.title, stock, 0),
            None,
        ),
    };
    Ok(Some(Found {
        author: author.key,
        from: author.name,
        event,
        venue,
        poster,
    }))
}

#[derive(Template)]
#[template(path = "event.html")]
struct EventPage {
    /// Address of this page, absolute: previews need that.
    here: String,
    base: String,
    p: Poster,
    face: &'static str,
    theme: Theme,
    word: usize,
    summary: String,
    description: String,
    address: String,
    website: Option<String>,
    tickets: Option<String>,
    map: Option<String>,
    artists: Vec<String>,
    /// Heads the list of `artists`.
    people: &'static str,
    from: String,
}

/// `/i/<key>/e/<id>`, and with `.png` or `.ics` its picture and calendar entry. Servers of
/// other networks find the event itself here.
pub async fn show(
    State(app): State<App>,
    Path((key, file)): Path<(String, String)>,
    Query(q): Query<Picture>,
    headers: HeaderMap,
) -> Result<Response> {
    let (id, kind) = match file.rsplit_once('.') {
        Some((id, k @ ("png" | "ics"))) => (id, k),
        _ => (file.as_str(), ""),
    };
    if kind.is_empty() {
        if let Some(answer) = outlets::event(&app, &key, id, &headers).await? {
            return Ok(outlets::varies(answer));
        }
    }
    let Some(found) = find(&app, &key, id).await? else {
        return Ok(gone(kind));
    };
    match kind {
        "png" => picture(&app, found.poster, q.format()).await,
        "ics" => Ok(entry(&app, &found, id)),
        _ => html(&app, found, id),
    }
}

fn gone(kind: &str) -> Response {
    if kind.is_empty() {
        let text = "Dieses Event ist vorbei oder wurde zurückgezogen.";
        let page = GonePage { text }.render().unwrap_or_default();
        return (StatusCode::NOT_FOUND, axum::response::Html(page)).into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}

#[derive(Template)]
#[template(path = "gone.html")]
struct GonePage {
    text: &'static str,
}

fn html(app: &App, f: Found, id: &str) -> Result<Response> {
    let base = app.settings.url.clone();
    let place = [f.venue.name.as_str(), f.venue.city.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let when = [f.poster.date.as_str(), f.poster.time.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let mut summary = format!("{}: {when}, {place}", f.poster.kind);
    if f.poster.cancelled {
        summary = format!("Abgesagt. {summary}");
    }
    let Some(theme) = look::theme(&f.poster.paper, Some(&f.poster.ink)) else {
        return Ok(gone(""));
    };
    let mut response = page(&EventPage {
        here: format!("{base}/i/{}/e/{id}", f.author),
        base,
        face: f.poster.face.as_str(),
        theme,
        word: look::fit(&f.poster.title).0,
        summary,
        description: f.event.description.unwrap_or_default(),
        address: [f.venue.address.as_str(), f.venue.city.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        website: f.event.url.or(f.venue.url.clone()),
        tickets: f.event.ticket_url,
        map: f.venue.point().map(|p| {
            format!(
                "https://www.openstreetmap.org/?mlat={}&mlon={}#map=17/{0}/{1}",
                p.lat, p.lon
            )
        }),
        people: happenings_poster::words::people(f.event.schema_type),
        artists: f.event.performers,
        from: f.from,
        p: f.poster,
    })?;
    // For people who got the link. Search engines should find the venue, not us.
    let headers = response.headers_mut();
    headers.insert("x-robots-tag", header::HeaderValue::from_static("noindex"));
    Ok(outlets::varies(response))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Picture {
    format: String,
}

impl Picture {
    fn format(&self) -> Format {
        match self.format.as_str() {
            "story" => Format::Story,
            _ => Format::Wide,
        }
    }
}

/// Pictures drawn lately. A link in a group is fetched many times at once.
const KEEP: usize = 200;

async fn picture(app: &App, poster: Poster, format: Format) -> Result<Response> {
    let wanted = (poster, format);
    // Whoever waits here finds the picture drawn by the one before.
    let mut drawn = app.pictures.lock().await;
    let png = match drawn.get(&wanted) {
        Some(p) => p.clone(),
        None => {
            let (p, f) = wanted.clone();
            let png = tokio::task::spawn_blocking(move || happenings_poster::png(&p, f)).await?;
            let Some(png) = png else {
                return Ok(StatusCode::NOT_FOUND.into_response());
            };
            let png = axum::body::Bytes::from(png);
            if drawn.len() >= KEEP {
                drawn.clear();
            }
            drawn.insert(wanted, png.clone());
            png
        }
    };
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        png,
    )
        .into_response())
}

fn entry(app: &App, f: &Found, id: &str) -> Response {
    let (e, tz) = (&f.event, app.settings.tz);
    let end = e
        .end_date
        .unwrap_or(e.start_date + Duration::hours(if e.all_day { 24 } else { 3 }));
    let run = end - e.start_date > Duration::hours(36);
    let day = |t: chrono::DateTime<Utc>| t.with_timezone(&tz).date_naive();
    let item = Item {
        uid: format!("{}-{id}@happenings", &f.author[..16]),
        sequence: 0,
        title: e.title.clone(),
        start: e.start_date,
        end,
        days: (e.all_day || run).then(|| {
            (
                day(e.start_date),
                day(end - Duration::seconds(1)).max(day(e.start_date)),
            )
        }),
        location: [&f.venue.name, &f.venue.address, &f.venue.city]
            .into_iter()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(", "),
        description: e.description.clone().unwrap_or_default(),
        url: e.url.clone(),
        cancelled: f.poster.cancelled,
        tentative: false,
        extra: Vec::new(),
    };
    (
        [(header::CONTENT_TYPE, "text/calendar; charset=utf-8")],
        calendar(&e.title, None, &[item], Utc::now()),
    )
        .into_response()
}

/// Old browsers ask for it at the root, whatever the page says.
pub async fn favicon() -> Redirect {
    Redirect::permanent("/static/favicon.ico")
}
