//! Venues: list, detail, adding one by address, colours, reading now.

use super::events::FollowForm;
use super::{feeds, html, return_path, slug, Page};
use crate::auth::{Me, Owner};
use crate::error::{AppError, Result};
use crate::present::{Line, Person, Poster, Presenter, Ticket, World};
use crate::{geocode, labels, schedule, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, Redirect};
use axum::Form;
use chrono::Utc;
use happenings_core::look;
use happenings_store::{Channel, EventRow, Venue};
use serde::Deserialize;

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
    owner: bool,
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
        owner: person.profile.is_owner,
    })
}

struct ChannelView {
    c: Channel,
    how: &'static str,
    read: String,
    host: String,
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
    owner: bool,
    channels: Vec<ChannelView>,
    sample: Option<Ticket>,
    paper: String,
    ink: String,
    contrast: String,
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
    let channels = app
        .store
        .channels()
        .await?
        .into_iter()
        .filter(|c| c.venue_id == id)
        .map(|c| ChannelView {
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
        })
        .collect();
    let paper = venue.paper.clone().unwrap_or_else(|| "#ffffff".into());
    let ink = venue.ink.clone().unwrap_or_else(|| "#000000".into());
    let ratio = look::contrast(&paper, &ink).unwrap_or(1.0);
    let shown = format!("{ratio:.1}").replace('.', ",");
    html(&VenuePage {
        page: Page::new(venue.name.clone(), "orte", &person).back("/orte", "Orte"),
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
        owner: person.profile.is_owner,
        contrast: match (&venue.paper, ratio >= 4.5) {
            (None, _) => "Noch ohne eigene Farben. Es gilt das Hausplakat.".into(),
            (_, true) => format!("Kontrast {shown} zu 1. Gut lesbar."),
            (_, false) => {
                let used = if look::readable_ink(&paper, Some(&ink)) == "#000000" {
                    "schwarz"
                } else {
                    "weiß"
                };
                format!("Kontrast {shown} zu 1. Zu schwach, die Schrift wird {used}.")
            }
        },
        note: match (note.gelesen, note.neu) {
            (Some(n), Some(new)) => {
                format!("{} gelesen, {new} neu", labels::count(n, "Event", "Events"))
            }
            _ => String::new(),
        },
        channels,
        paper,
        ink,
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
    reset: Option<String>,
}

pub async fn look(
    State(app): State<App>,
    _: Owner,
    Path(id): Path<String>,
    Form(f): Form<LookForm>,
) -> Result<Redirect> {
    app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    if f.reset.is_some() {
        app.store.set_look(&id, None).await?;
    } else if look::is_colour(&f.paper) && look::is_colour(&f.ink) {
        app.store.set_look(&id, Some((&f.paper, &f.ink))).await?;
    } else {
        return Err(AppError::Invalid(
            "Farben brauchen die Form #rrggbb.".into(),
        ));
    }
    Ok(Redirect::to(&format!("/ort/{id}#aussehen")))
}

pub async fn read_now(
    State(app): State<App>,
    _: Owner,
    Path(id): Path<String>,
) -> Result<Redirect> {
    let (mut found, mut new) = (0, 0);
    for c in app
        .store
        .channels()
        .await?
        .into_iter()
        .filter(|c| c.venue_id == id)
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
}

pub async fn save(
    State(app): State<App>,
    _: Owner,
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
    if let Some(hours) = f.hours.filter(|h| (6..=24 * 30).contains(h)) {
        for c in app
            .store
            .channels()
            .await?
            .into_iter()
            .filter(|c| c.venue_id == id)
        {
            app.store.configure_channel(c.id, hours, c.enabled).await?;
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

pub async fn delete(State(app): State<App>, _: Owner, Path(id): Path<String>) -> Result<Redirect> {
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
    found: Option<Found>,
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
}

pub async fn new(State(app): State<App>, Owner(me): Owner) -> Result<Html<String>> {
    let person = Person::load(&app, me).await?;
    let page = Page::new("Ort hinzufügen", "orte", &person).back("/orte", "Orte");
    html(&NewPage {
        page,
        url: String::new(),
        problem: String::new(),
        found: None,
    })
}

#[derive(Deserialize)]
pub struct AddressForm {
    url: String,
}

pub async fn try_address(
    State(app): State<App>,
    Owner(me): Owner,
    Form(f): Form<AddressForm>,
) -> Result<Html<String>> {
    let person = Person::load(&app, me).await?;
    let page = Page::new("Ort hinzufügen", "orte", &person).back("/orte", "Orte");
    let reading = match app.reader.read(&f.url).await {
        Ok(r) => r,
        Err(e) => {
            return html(&NewPage {
                page,
                url: f.url,
                problem: e.to_string(),
                found: None,
            })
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
    let paper = reading.colour.clone().unwrap_or_default();
    let ink = if paper.is_empty() {
        String::new()
    } else {
        look::readable_ink(&paper, None)
    };
    let venue = Venue {
        name: name.clone(),
        paper: Some(paper.clone()).filter(|p| !p.is_empty()),
        ink: Some(ink.clone()).filter(|p| !p.is_empty()),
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
        }),
    })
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
}

pub async fn create(
    State(app): State<App>,
    Owner(me): Owner,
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
    let channel = app
        .store
        .add_channel(&id, address.as_str(), "web", 72)
        .await?;
    app.store.set_follow(me.id, "venue", &id, true).await?;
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
