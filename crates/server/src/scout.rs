//! Looks for venues nobody here has added yet, for suggestions (ADR 0033).
//!
//! Two places are asked, and both hear no more than a rough area: the index, which knows what
//! is on at the venues of others, and the map, which knows houses and their websites. Which of
//! them fit a person is worked out here (`pages/tips.rs`). Nothing found becomes a venue or an
//! event until somebody adds it.

use crate::{genres, publish, App};
use anyhow::Context;
use chrono::{DateTime, Duration, Utc};
use happenings_core::affinity::Evening;
use happenings_core::geo::{distance_km, Point};
use happenings_core::{web_url, SchemaType};
use happenings_network::{self as net, Area, Body, Passed};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Where the instance keeps what was found, as JSON.
pub const FROM_INDEX: &str = "scout_index";
const FROM_MAP: &str = "scout_map";
/// The map changes slowly, and the service belongs to everybody.
const MAP_DAYS: i64 = 30;
const INDEX_HOURS: i64 = 24;
/// After a failure.
const RETRY_HOURS: i64 = 6;
/// Further away nobody goes just like that.
pub const REACH_KM: f64 = 25.0;
/// So many of the nearest are kept, of so many the map may name.
const MOST: usize = 600;
const NAMED: usize = 3000;

/// A venue somebody could add.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    pub name: String,
    pub address: String,
    pub city: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// Where its programme can be read.
    pub url: String,
    pub paper: Option<String>,
    pub ink: Option<String>,
    pub face: Option<String>,
    pub osm_id: Option<String>,
    pub wikidata_id: Option<String>,
    pub programme: Vec<On>,
    /// `nightclub`, `theatre` … as the map calls it.
    pub sort: String,
    /// The instance that reads it.
    pub by: String,
}

impl Found {
    pub fn point(&self) -> Option<Point> {
        Some(Point {
            lat: self.lat?,
            lon: self.lon?,
        })
    }
}

/// What is on there.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct On {
    pub title: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub kind: SchemaType,
    pub artists: Vec<String>,
    pub genres: Vec<String>,
}

impl On {
    pub fn evening(&self) -> Evening {
        Evening {
            artists: self.artists.clone(),
            genres: self.genres.clone(),
            kind: self.kind,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Notes {
    /// Whom we asked about which area.
    asked: String,
    at: Option<DateTime<Utc>>,
    failed: bool,
    found: Vec<Found>,
}

/// What a sort of house on the map has to offer. Nothing else is asked for.
pub fn kinds(sort: &str) -> &'static [SchemaType] {
    use SchemaType::*;
    match sort {
        "nightclub" => &[DanceEvent, MusicEvent],
        "music_venue" => &[MusicEvent, DanceEvent],
        "theatre" => &[TheaterEvent, ComedyEvent],
        "cinema" => &[ScreeningEvent],
        "arts_centre" => &[MusicEvent, TheaterEvent, LiteraryEvent, ExhibitionEvent],
        "museum" | "gallery" => &[ExhibitionEvent],
        _ => &[],
    }
}

async fn notes(app: &App, key: &str) -> anyhow::Result<Notes> {
    let known = app.store.instance(key).await?.unwrap_or_default();
    Ok(serde_json::from_str(&known).unwrap_or_default())
}

/// Everything found, what is on at the index first.
pub async fn found(app: &App) -> anyhow::Result<Vec<Found>> {
    let mut all = Vec::new();
    if publish::index(app).await?.is_some() {
        all = notes(app, FROM_INDEX).await?.found;
    }
    if app.config.places_url.is_some() {
        all.extend(notes(app, FROM_MAP).await?.found);
    }
    Ok(all)
}

/// Asks whoever has not been asked about this area for a while.
pub async fn round(app: &App) -> anyhow::Result<()> {
    let Some(area) = publish::area(app).await? else {
        return Ok(());
    };
    if let Some(index) = publish::index(app).await? {
        let asked = format!("{index} {area}");
        if let Some(old) = due(app, FROM_INDEX, &asked, Duration::hours(INDEX_HOURS)).await? {
            let found = ask_index(app, &index, area).await;
            keep(app, FROM_INDEX, asked, old, found).await?;
        }
    }
    if let Some(map) = &app.config.places_url {
        let asked = format!("{map} {area}");
        if let Some(old) = due(app, FROM_MAP, &asked, Duration::days(MAP_DAYS)).await? {
            let found = ask_map(app, map, area).await;
            keep(app, FROM_MAP, asked, old, found).await?;
        }
    }
    Ok(())
}

/// What we know, if it is time to ask again.
async fn due(app: &App, key: &str, asked: &str, wait: Duration) -> anyhow::Result<Option<Notes>> {
    let old = notes(app, key).await?;
    let wait = match old.failed {
        true => Duration::hours(RETRY_HOURS),
        false => wait,
    };
    let fresh = old.asked == asked && old.at.is_some_and(|t| Utc::now() - t < wait);
    Ok((!fresh).then_some(old))
}

async fn keep(
    app: &App,
    key: &str,
    asked: String,
    old: Notes,
    found: anyhow::Result<Vec<Found>>,
) -> anyhow::Result<()> {
    let failed = found.is_err();
    let found = match found {
        Ok(found) => {
            tracing::info!("{key}: {} venues", found.len());
            found
        }
        Err(e) => {
            tracing::warn!("{key}: {e:#}");
            // Of another area it would be wrong, of the same one it is only old.
            match old.asked == asked {
                true => old.found,
                false => Vec::new(),
            }
        }
    };
    let notes = Notes {
        asked,
        at: Some(Utc::now()),
        failed,
        found,
    };
    app.store
        .set_instance(key, &serde_json::to_string(&notes)?)
        .await?;
    Ok(())
}

// The index

async fn ask_index(app: &App, index: &str, area: Area) -> anyhow::Result<Vec<Found>> {
    let me = crate::network::identity(app).await?.key();
    let address = format!("{index}/net/v1/venues?near={area}&but={me}");
    let answer = app.reader.text(&address, None).await?;
    let (text, _) = answer.context("no answer")?;
    let records: Vec<Passed> = serde_json::from_str(&text).context("not a list of records")?;
    Ok(sort_out(records, app.config.demo))
}

/// Venues with their programmes, from signed records.
fn sort_out(records: Vec<Passed>, demo: bool) -> Vec<Found> {
    let now = Utc::now();
    let mut order = Vec::new();
    let mut venues: HashMap<(String, String), Found> = HashMap::new();
    let mut said = Vec::new();
    for p in records {
        let Ok(record) = p.signed.open(&p.author) else {
            continue;
        };
        match record.body {
            Body::Venue(v) => {
                let Some(v) = v.accept() else { continue };
                let key = (p.author, record.id);
                let found = Found {
                    name: v.name,
                    address: v.address,
                    city: v.city,
                    lat: v.lat,
                    lon: v.lon,
                    url: v.url.unwrap_or_default(),
                    paper: v.paper,
                    ink: v.ink,
                    face: v.face,
                    osm_id: v.osm,
                    wikidata_id: v.wikidata,
                    by: net::line(&p.name, 60).unwrap_or_default(),
                    ..Found::default()
                };
                if venues.insert(key.clone(), found).is_none() {
                    order.push(key);
                }
            }
            body => said.push((p.author, body)),
        }
    }
    for (author, body) in said {
        match body {
            // The address they really read is better than the home page.
            Body::Source { venue, url, .. } => {
                if let (Some(v), Some(url)) = (venues.get_mut(&(author, venue)), web_url(&url)) {
                    v.url = url;
                }
            }
            Body::Event { venue, event } => {
                // Invented events stay among instances that try things out.
                if event.provenance.extractor == "demo" && !demo {
                    continue;
                }
                let Some(e) = net::accept_event(*event, now) else {
                    continue;
                };
                let Some(v) = venues.get_mut(&(author, venue)) else {
                    continue;
                };
                let known = e.details.map(|d| d.genres).filter(|g| !g.is_empty());
                let text = format!("{}. {}", e.title, e.description.unwrap_or_default());
                v.programme.push(On {
                    start: e.start_date,
                    end: e.end_date.unwrap_or(e.start_date + Duration::hours(3)),
                    kind: e.schema_type,
                    genres: known.unwrap_or_else(|| genres::printed(e.schema_type, &text)),
                    artists: e.performers,
                    title: e.title,
                });
            }
            _ => {}
        }
    }
    let all = order.into_iter().filter_map(|key| venues.remove(&key));
    all.filter(|v| !v.programme.is_empty()).collect()
}

// The map

/// The answer of an Overpass server.
#[derive(Deserialize)]
struct Overpass {
    elements: Vec<Element>,
    /// Says why there is less than there should be.
    #[serde(default)]
    remark: Option<String>,
}

#[derive(Deserialize)]
struct Element {
    /// `node`, `way` or `relation`.
    #[serde(rename = "type", default)]
    of: String,
    #[serde(default)]
    id: u64,
    lat: Option<f64>,
    lon: Option<f64>,
    center: Option<Centre>,
    #[serde(default)]
    tags: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Centre {
    lat: f64,
    lon: f64,
}

fn middle(area: Area) -> Point {
    let (south, north, west, east) = area.bounds();
    Point {
        lat: (south + north) / 2.0,
        lon: (west + east) / 2.0,
    }
}

/// Houses with a website within reach. Without one there is no programme to read.
fn question(area: Area) -> String {
    let Point { lat, lon } = middle(area);
    let metres = REACH_KM * 1000.0;
    format!(
        "[out:json][timeout:25];nwr[name][~\"^(amenity|tourism)$\"~\"^(nightclub|music_venue|theatre|cinema|arts_centre|museum|gallery)$\"][~\"^(contact:)?website$\"~\"^http\"](around:{metres:.0},{lat:.1},{lon:.1});out tags center {NAMED};"
    )
}

async fn ask_map(app: &App, map: &str, area: Area) -> anyhow::Result<Vec<Found>> {
    let request = app
        .reader
        .http()
        .get(map)
        .query(&[("data", question(area))])
        .timeout(std::time::Duration::from_secs(40));
    let answer = request.send().await.and_then(|r| r.error_for_status());
    let answer = answer.map_err(reqwest::Error::without_url)?;
    let answer: Overpass = answer.json().await.map_err(reqwest::Error::without_url)?;
    if let (Some(why), true) = (answer.remark, answer.elements.is_empty()) {
        anyhow::bail!("{why}");
    }
    let here = middle(area);
    let km = |f: &Found| f.point().map_or(f64::MAX, |p| distance_km(here, p));
    let mut found: Vec<Found> = answer.elements.into_iter().filter_map(house).collect();
    found.sort_by(|a, b| km(a).total_cmp(&km(b)));
    found.truncate(MOST);
    Ok(found)
}

fn house(e: Element) -> Option<Found> {
    let tag = |keys: &[&str]| keys.iter().find_map(|k| e.tags.get(*k)).cloned();
    let short = |s: Option<String>, max| s.and_then(|s| net::line(&s, max)).unwrap_or_default();
    // A theatre inside a gallery is a theatre.
    let sort = tag(&["amenity"])
        .filter(|s| !kinds(s).is_empty())
        .or(tag(&["tourism"]))?;
    if kinds(&sort).is_empty() || e.tags.contains_key("disused") {
        return None;
    }
    let street = short(tag(&["addr:street"]), 100);
    let number = short(tag(&["addr:housenumber"]), 10);
    Some(Found {
        name: net::line(&tag(&["name"])?, 80)?,
        address: match number.is_empty() || street.is_empty() {
            true => String::new(),
            false => format!("{street} {number}"),
        },
        city: short(tag(&["addr:city"]), 80),
        lat: e.lat.or(e.center.as_ref().map(|c| c.lat)),
        lon: e.lon.or(e.center.as_ref().map(|c| c.lon)),
        url: web_url(&tag(&["website", "contact:website"])?)?,
        osm_id: Some(format!("{}/{}", e.of, e.id)).filter(|i| net::is_osm_id(i)),
        wikidata_id: tag(&["wikidata"]).filter(|i| net::is_wikidata_id(i)),
        sort,
        ..Found::default()
    })
}
