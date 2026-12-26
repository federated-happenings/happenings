//! Venues: list, detail, adding one by address, colours, reading now.

use super::events::FollowForm;
use super::{feeds, html, return_path, slug, Page};
use crate::auth::{Curator, Me};
use crate::error::{AppError, Result};
use crate::present::{Line, Person, Poster, Presenter, Ticket, World};
use crate::reader::ReadError;
use crate::style::{self, Style};
use crate::{agent, geocode, labels, network, schedule, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use chrono::Utc;
use happenings_core::look::{self, Face};
use happenings_store::{Channel, EventRow, Role, Venue, PEER, TOUR};
use serde::Deserialize;
use std::collections::HashMap;

/// A venue in a list.
pub struct Row {
    pub venue: Venue,
    pub seal: String,
    pub style: String,
    pub distance: String,
    pub events: String,
    pub follows: bool,
    pub trouble: bool,
}

/// Up to three characters: "Hof 12" → "H12", "Laden an der Ecke" → "LE".
pub fn seal(name: &str) -> String {
    let mut out = String::new();
    for word in name.split_whitespace() {
        match word.chars().next() {
            Some(c) if c.is_numeric() => out.push_str(word),
            Some(c) if c.is_uppercase() => out.push(c),
            _ => {}
        }
    }
    if out.is_empty() {
        out = name.to_uppercase();
    }
    out.chars().take(3).collect()
}

pub fn seal_style(v: &Venue, quiet: bool) -> String {
    match v.paper.as_deref().filter(|p| !quiet && look::is_colour(p)) {
        Some(p) => format!(
            "background:{p};color:{}",
            look::readable_ink(p, v.ink.as_deref())
        ),
        None => String::new(),
    }
}

#[derive(Template)]
#[template(path = "pages/venues.html")]
struct VenuesPage {
    page: Page,
    followed: Vec<Row>,
    others: Vec<Row>,
    /// Those the person follows.
    artists: Vec<(i64, String)>,
    curator: bool,
    wishes: usize,
}

pub async fn list(State(app): State<App>, Me(me): Me) -> Result<Html<String>> {
    let world = World::load(&app).await?;
    let person = Person::load(&app, me).await?;
    let channels = app.store.channels().await?;
    let mut rows: Vec<(f64, Row)> = world
        .venues
        .values()
        .map(|v| {
            let km = person.km(Some(v));
            let n = world
                .events
                .iter()
                .filter(|e| e.venue_id == v.id && !e.cancelled())
                .count();
            (
                km.unwrap_or(f64::MAX),
                Row {
                    seal: seal(&v.name),
                    style: seal_style(v, person.profile.settings.quiet),
                    distance: km.map(labels::distance).unwrap_or_default(),
                    events: labels::count(n, "Event", "Events"),
                    follows: person.follows.venues.contains(&v.id),
                    trouble: channels
                        .iter()
                        .any(|c| c.venue_id == v.id && c.last_error.is_some()),
                    venue: v.clone(),
                },
            )
        })
        .collect();
    rows.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| a.1.venue.name.cmp(&b.1.venue.name))
    });
    let (followed, others) = rows.into_iter().map(|(_, r)| r).partition(|r| r.follows);
    html(&VenuesPage {
        page: Page::new("Orte", "orte", &person),
        followed,
        others,
        artists: super::artists::followed(&app, &person.follows).await?,
        wishes: app.store.suggestions(None).await?.len(),
        curator: person.profile.role >= Role::Curator,
    })
}

struct ChannelView {
    c: Channel,
    how: &'static str,
    read: String,
    /// The peer that read it for us within the interval.
    by: String,
    host: String,
}

/// The colour form of a venue or an artist.
pub struct Look {
    pub paper: String,
    pub ink: String,
    /// Can it be read, in words.
    pub contrast: String,
    /// (value, name, chosen)
    pub faces: Vec<(&'static str, &'static str, bool)>,
}

impl Look {
    pub fn of(paper: Option<&str>, ink: Option<&str>, face: Option<&str>) -> Look {
        let chosen: Face = face.and_then(|f| f.parse().ok()).unwrap_or_default();
        let contrast = match paper {
            None => "Noch ohne eigene Farben. Es gilt das Hausplakat.".into(),
            Some(p) => {
                let ink = ink.unwrap_or("#000000");
                let ratio = look::contrast(p, ink).unwrap_or(1.0);
                let shown = format!("{ratio:.1}").replace('.', ",");
                if ratio >= 4.5 {
                    format!("Kontrast {shown} zu 1. Gut lesbar.")
                } else {
                    let used = match look::readable_ink(p, Some(ink)).as_str() {
                        "#000000" => "schwarz",
                        _ => "weiß",
                    };
                    format!("Kontrast {shown} zu 1. Zu schwach, die Schrift wird {used}.")
                }
            }
        };
        Look {
            paper: paper.unwrap_or("#ffffff").into(),
            ink: ink.unwrap_or("#000000").into(),
            contrast,
            faces: Face::ALL
                .into_iter()
                .map(|f| (f.as_str(), labels::face(f), f == chosen))
                .collect(),
        }
    }
}

#[derive(Template)]
#[template(path = "pages/venue.html")]
struct VenuePage {
    page: Page,
    venue: Venue,
    seal: String,
    seal_style: String,
    distance: String,
    follows: bool,
    lines: Vec<Line>,
    curator: bool,
    channels: Vec<ChannelView>,
    /// Peers that tell us about this venue.
    told_by: String,
    /// Artists whose websites name this venue.
    touring: String,
    own: bool,
    shares: bool,
    sharing: bool,
    sample: Option<Ticket>,
    look: Look,
    feed: String,
    note: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Note {
    gelesen: Option<usize>,
    neu: Option<usize>,
}

pub async fn show(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<String>,
    Query(note): Query<Note>,
) -> Result<Html<String>> {
    let world = World::load(&app).await?;
    let venue = world.venue(&id).cloned().ok_or(AppError::NotFound)?;
    let feed = feeds::address(&app, &me, &format!("ort/{id}"));
    let person = Person::load(&app, me).await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
    };
    let events: Vec<&EventRow> = world.events.iter().filter(|e| e.venue_id == id).collect();
    let peers = app.store.peers().await?;
    let mut channels: Vec<ChannelView> = Vec::new();
    let mut told_by = Vec::new();
    let mut touring = Vec::new();
    let artist_of: HashMap<String, String> = app
        .store
        .touring()
        .await?
        .into_iter()
        .filter_map(|a| Some((a.url?, a.name)))
        .collect();
    let mut own = false;
    for c in app.store.channels().await? {
        if c.venue_id != id {
            continue;
        }
        if c.kind == PEER {
            told_by.extend(
                peers
                    .iter()
                    .find(|p| p.url == c.url)
                    .map(|p| p.name.clone()),
            );
            continue;
        }
        if c.kind == TOUR {
            touring.extend(artist_of.get(&c.url).cloned());
            continue;
        }
        own = true;
        let by = network::already_read(&app, &c).await?;
        channels.push(ChannelView {
            by: by.unwrap_or_default(),
            how: c
                .extractor
                .as_deref()
                .map_or("noch nicht gelesen", labels::extractor),
            read: c.last_success.map(labels::ago).unwrap_or_default(),
            host: url::Url::parse(&c.url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_else(|| c.url.clone()),
            c,
        });
    }
    let look = Look::of(
        venue.paper.as_deref(),
        venue.ink.as_deref(),
        venue.face.as_deref(),
    );
    html(&VenuePage {
        page: Page::new(venue.name.clone(), "orte", &person)
            .of(
                &person,
                venue.paper.as_deref(),
                venue.ink.as_deref(),
                venue.face.as_deref(),
            )
            .back("/orte", "Orte"),
        seal: seal(&venue.name),
        seal_style: seal_style(&venue, person.profile.settings.quiet),
        distance: person
            .km(Some(&venue))
            .map(labels::distance)
            .unwrap_or_default(),
        follows: person.follows.venues.contains(&id),
        sample: events.first().map(|e| Ticket {
            p: Poster {
                id: 0,
                was: None,
                cancelled: false,
                ..show.poster(e)
            },
            size: "a6",
            why: None,
        }),
        lines: show.lines(events),
        curator: person.profile.role >= Role::Curator,
        look,
        note: match (note.gelesen, note.neu) {
            (Some(n), Some(new)) => {
                format!("{} gelesen, {new} neu", labels::count(n, "Event", "Events"))
            }
            _ => String::new(),
        },
        told_by: told_by.join(", "),
        touring: touring.join(", "),
        own,
        shares: channels.iter().any(|c| c.c.share),
        sharing: network::sharing(&app).await?,
        channels,
        feed,
        venue,
    })
}

pub async fn follow(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<String>,
    headers: HeaderMap,
    Form(f): Form<FollowForm>,
) -> Result<Redirect> {
    app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    app.store.set_follow(me.id, "venue", &id, f.on == 1).await?;
    Ok(Redirect::to(&return_path(&headers, &format!("/ort/{id}"))))
}

#[derive(Deserialize)]
pub struct LookForm {
    paper: String,
    ink: String,
    #[serde(default)]
    face: Face,
    /// `website`: take everything from there. `reset`: no look. `nameless`: only no mark.
    #[serde(default)]
    from: String,
}

pub async fn look(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
    Form(f): Form<LookForm>,
) -> Result<Redirect> {
    let venue = app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    match f.from.as_str() {
        "reset" => {
            app.store.set_look(&id, None).await?;
            app.store.set_mark(&id, None).await?;
        }
        "nameless" => app.store.set_mark(&id, None).await?,
        "website" => {
            let url = venue
                .url
                .ok_or_else(|| AppError::Invalid("Für diesen Ort fehlt die Website.".into()))?;
            let style = style::read(&app.reader, &url)
                .await
                .map_err(|e| AppError::Invalid(e.to_string()))?;
            dress(&app, &id, &style).await?;
        }
        _ if look::is_colour(&f.paper) && look::is_colour(&f.ink) => {
            let look = (f.paper.as_str(), f.ink.as_str(), f.face.as_str());
            app.store.set_look(&id, Some(look)).await?;
        }
        _ => {
            return Err(AppError::Invalid(
                "Farben brauchen die Form #rrggbb.".into(),
            ))
        }
    }
    Ok(Redirect::to(&format!("/ort/{id}#aussehen")))
}

pub async fn dress(app: &App, id: &str, style: &Style) -> Result<()> {
    if let (Some(paper), Some(ink)) = (&style.paper, &style.ink) {
        let look = (paper.as_str(), ink.as_str(), style.face.as_str());
        app.store.set_look(id, Some(look)).await?;
    }
    if let Some(m) = &style.mark {
        let hash = m.version();
        app.store
            .set_mark(id, Some((&m.png, m.ratio, &hash)))
            .await?;
    }
    Ok(())
}

/// The venue's mark as a mask. Its address changes with it, so browsers may keep it.
pub async fn mark(State(app): State<App>, Path(id): Path<String>) -> Result<Response> {
    let png = app.store.mark(&id).await?.ok_or(AppError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "private, max-age=2592000"),
        ],
        png,
    )
        .into_response())
}

pub async fn read_now(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
) -> Result<Redirect> {
    let (mut found, mut new) = (0, 0);
    for c in app
        .store
        .channels()
        .await?
        .into_iter()
        .filter(|c| c.venue_id == id && c.is_own())
    {
        // Pressing the button means: look again, even if nothing seems to have changed.
        let fresh = Channel {
            raw_hash: None,
            ..c
        };
        match schedule::run(&app, &fresh).await? {
            Ok(t) => {
                found += t.found;
                new += t.new;
            }
            Err(e) => tracing::info!("{id}: {e}"),
        }
    }
    Ok(Redirect::to(&format!(
        "/ort/{id}?gelesen={found}&neu={new}#quelle"
    )))
}

#[derive(Deserialize)]
pub struct VenueForm {
    name: String,
    address: String,
    city: String,
    #[serde(default)]
    hours: Option<i64>,
    #[serde(default)]
    share: Option<String>,
}

pub async fn save(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
    Form(f): Form<VenueForm>,
) -> Result<Redirect> {
    let old = app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    if f.name.trim().is_empty() {
        return Err(AppError::Invalid("Der Ort braucht einen Namen.".into()));
    }
    let mut v = Venue {
        name: f.name.trim().into(),
        address: f.address.trim().into(),
        city: f.city.trim().into(),
        ..old.clone()
    };
    if (v.address != old.address || v.city != old.city || v.lat.is_none()) && !v.address.is_empty()
    {
        if let Some(p) = locate(&app, &v).await {
            (v.lat, v.lon) = (Some(p.lat), Some(p.lon));
        }
    }
    app.store.save_venue(&v).await?;
    let hours = f.hours.filter(|h| (6..=24 * 30).contains(h));
    for c in app.store.channels().await? {
        if c.venue_id == id && c.is_own() {
            let hours = hours.unwrap_or(c.interval_hours);
            app.store.configure_channel(c.id, hours, c.enabled).await?;
            app.store.set_share(c.id, f.share.is_some()).await?;
        }
    }
    Ok(Redirect::to(&format!("/ort/{id}")))
}

async fn locate(app: &App, v: &Venue) -> Option<happenings_core::geo::Point> {
    let full = [v.address.as_str(), v.city.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    geocode::find(app, &full).await
}

pub async fn delete(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
) -> Result<Redirect> {
    app.store.delete_venue(&id).await?;
    Ok(Redirect::to("/orte"))
}

// Adding a venue: address → test run → check → create.

#[derive(Template)]
#[template(path = "pages/venue_new.html")]
struct NewPage {
    page: Page,
    url: String,
    problem: String,
    /// Offer to add the venue although we cannot read it.
    anyway: bool,
    name: String,
    found: Option<Found>,
    /// The suggestion this comes from.
    wish: Option<i64>,
}

struct Found {
    name: String,
    city: String,
    address: String,
    how: &'static str,
    count: String,
    tickets: Vec<Ticket>,
    more: usize,
    paper: String,
    ink: String,
    face: &'static str,
    mark: bool,
}

/// What phones hand over when somebody shares a page with the app. Some put the address
/// into the text.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Shared {
    url: String,
    text: String,
    title: String,
    vorschlag: Option<i64>,
}

impl Shared {
    fn address(&self) -> String {
        [&self.url, &self.text, &self.title]
            .into_iter()
            .flat_map(|t| t.split_whitespace())
            .find(|w| w.starts_with("https://") || w.starts_with("http://"))
            .unwrap_or_default()
            .to_owned()
    }
}

pub async fn new(
    State(app): State<App>,
    Me(me): Me,
    Query(shared): Query<Shared>,
) -> Result<Html<String>> {
    if me.role < Role::Curator {
        return super::suggest::form(&app, me, shared.address()).await;
    }
    let person = Person::load(&app, me).await?;
    let page = Page::new("Ort hinzufügen", "orte", &person).back("/orte", "Orte");
    html(&NewPage {
        page,
        url: shared.address(),
        problem: String::new(),
        anyway: false,
        name: String::new(),
        found: None,
        wish: shared.vorschlag,
    })
}

#[derive(Deserialize)]
pub struct AddressForm {
    url: String,
    #[serde(default)]
    vorschlag: Option<i64>,
}

pub async fn try_address(
    State(app): State<App>,
    Curator(me): Curator,
    Form(f): Form<AddressForm>,
) -> Result<Html<String>> {
    let person = Person::load(&app, me).await?;
    let page = Page::new("Ort hinzufügen", "orte", &person).back("/orte", "Orte");
    let reading = match agent::read(&app, &f.url, "").await {
        Ok(r) => r,
        Err(e) => {
            // An address we reached but cannot read is a case for an agent.
            let anyway = matches!(e, ReadError::Nothing | ReadError::Empty);
            return html(&NewPage {
                page,
                name: site_name(&f.url),
                anyway,
                url: f.url,
                problem: e.to_string(),
                found: None,
                wish: f.vorschlag,
            });
        }
    };
    let host = crate::reader::parse_address(&f.url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();
    let place = reading
        .candidates
        .iter()
        .find_map(|c| c.venue_name.clone())
        .unwrap_or_default();
    // "Hof 12, Luisenstr. 12, Wuppertal, 42103": the name first, then the rest.
    let (first, rest) = place
        .split_once(',')
        .map_or((place.as_str(), ""), |(a, b)| (a.trim(), b.trim()));
    let name = reading
        .site_name
        .clone()
        .filter(|s| s.chars().count() <= 60)
        .unwrap_or_else(|| {
            if first.is_empty() {
                host.trim_start_matches("www.").to_owned()
            } else {
                first.to_owned()
            }
        });
    let style = style::read(&app.reader, &f.url).await.unwrap_or_default();
    let paper = style.paper.unwrap_or_default();
    let ink = style.ink.unwrap_or_default();
    let venue = Venue {
        name: name.clone(),
        paper: Some(paper.clone()).filter(|p| !p.is_empty()),
        ink: Some(ink.clone()).filter(|p| !p.is_empty()),
        face: Some(style.face.as_str().into()),
        ..Venue::default()
    };
    let tickets = reading
        .candidates
        .iter()
        .take(4)
        .map(|c| Ticket {
            p: Poster::new(&preview(c), Some(&venue), &person, app.config.tz),
            size: "a6",
            why: None,
        })
        .collect::<Vec<_>>();
    let home = person
        .profile
        .settings
        .place
        .split(',')
        .next()
        .unwrap_or_default()
        .to_owned();
    html(&NewPage {
        page,
        url: f.url,
        problem: String::new(),
        anyway: false,
        name: String::new(),
        wish: f.vorschlag,
        found: Some(Found {
            name,
            city: home,
            address: rest.to_owned(),
            how: labels::extractor(reading.extractor),
            count: labels::count(reading.candidates.len(), "Event", "Events"),
            more: reading.candidates.len().saturating_sub(tickets.len()),
            tickets,
            paper,
            ink,
            face: style.face.as_str(),
            mark: style.mark.is_some(),
        }),
    })
}

/// "https://www.hof12.de/x" → "hof12.de"
fn site_name(address: &str) -> String {
    crate::reader::parse_address(address)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_owned())
        })
        .unwrap_or_default()
}

/// A candidate as if it were stored, to show it before anything is saved.
fn preview(c: &happenings_core::EventCandidate) -> EventRow {
    EventRow {
        id: 0,
        title: c.title.clone(),
        schema_type: happenings_store::DbType(c.schema_type),
        start_date: c.start_date,
        end_date: c.end_date,
        all_day: c.all_day,
        door_time: c.door_time,
        status: c.status.as_str().into(),
        venue_id: String::new(),
        description: None,
        url: None,
        ticket_url: None,
        price: c.price.clone(),
        previous_start: None,
        sequence: 0,
        artists: Vec::new(),
    }
}

#[derive(Deserialize)]
pub struct CreateForm {
    url: String,
    name: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    paper: String,
    #[serde(default)]
    ink: String,
    #[serde(default)]
    face: Face,
    #[serde(default)]
    mark: Option<String>,
    #[serde(default)]
    vorschlag: Option<i64>,
}

pub async fn create(
    State(app): State<App>,
    Curator(me): Curator,
    Form(f): Form<CreateForm>,
) -> Result<Redirect> {
    let address =
        crate::reader::parse_address(&f.url).map_err(|e| AppError::Invalid(e.to_string()))?;
    let name = f.name.trim();
    if name.is_empty() {
        return Err(AppError::Invalid("Der Ort braucht einen Namen.".into()));
    }
    let base = slug(name);
    let mut id = base.clone();
    let mut n = 2;
    while app.store.venue(&id).await?.is_some_and(|v| v.name != name) {
        id = format!("{base}-{n}");
        n += 1;
    }
    let mut v = Venue {
        id: id.clone(),
        name: name.to_owned(),
        address: f.address.trim().into(),
        city: f.city.trim().into(),
        url: Some(address.to_string()),
        ..Venue::default()
    };
    if look::is_colour(&f.paper) && look::is_colour(&f.ink) {
        (v.paper, v.ink) = (Some(f.paper), Some(f.ink));
        v.face = Some(f.face.as_str().into());
    }
    let full = if v.address.is_empty() {
        format!("{name}, {}", v.city)
    } else {
        format!("{}, {}", v.address, v.city)
    };
    if let Some(p) = geocode::find(&app, &full).await {
        (v.lat, v.lon) = (Some(p.lat), Some(p.lon));
    }
    app.store.save_venue(&v).await?;
    if f.mark.is_some() {
        // Colours may have been changed in the form, the mark comes from the website again.
        if let Ok(style) = style::read(&app.reader, address.as_str()).await {
            let mark = Style {
                paper: None,
                ..style
            };
            dress(&app, &id, &mark).await?;
        }
    }
    let channel = app
        .store
        .add_channel(&id, address.as_str(), "web", 72)
        .await?;
    app.store.set_follow(me.id, "venue", &id, true).await?;
    if let Some(w) = f.vorschlag {
        app.store.fulfil_suggestion(w, &id).await?;
    }
    if let Some(c) = app.store.channel(channel).await? {
        let _ = schedule::run(&app, &c).await?;
    }
    tracing::info!("venue {id} added at {}", Utc::now());
    Ok(Redirect::to(
        if me.settings.started {
            format!("/ort/{id}")
        } else {
            "/start?schritt=2".into()
        }
        .as_str(),
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn seals() {
        assert_eq!(super::seal("Hof 12"), "H12");
        assert_eq!(super::seal("Buchladen am Ölberg"), "BÖ");
        assert_eq!(super::seal("die börse"), "DIE");
    }
}
