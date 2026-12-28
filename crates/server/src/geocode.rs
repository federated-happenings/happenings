//! Asks the map about places: Nominatim (OpenStreetMap), or a server that speaks like it.

use crate::App;
use happenings_core::geo::Point;
use happenings_network::{is_osm_id, is_wikidata_id};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Nominatim asks for at most one question a second.
const PAUSE: Duration = if cfg!(test) {
    Duration::ZERO
} else {
    Duration::from_millis(1100)
};

#[derive(Deserialize)]
struct Hit {
    lat: String,
    lon: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    address: HashMap<String, String>,
    /// `node`, `way` or `relation`.
    #[serde(default)]
    osm_type: String,
    /// A number, or the same as text.
    #[serde(default)]
    osm_id: Value,
    /// The main tag, as `amenity`.
    #[serde(default)]
    category: String,
    /// Its value, as `theatre`.
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    extratags: Option<HashMap<String, String>>,
}

/// What the map knows about a place. Empty: it does not say.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub at: Point,
    /// Of the house or venue itself.
    pub name: String,
    /// Street and number.
    pub street: String,
    pub city: String,
    pub region: String,
    pub state: String,
    pub country: String,
    pub website: Option<String>,
    /// `way/123`.
    pub osm_id: Option<String>,
    /// `Q42`.
    pub wikidata_id: Option<String>,
    /// When it is open, as people wrote it there.
    pub hours: Option<String>,
    /// Something people go into, rather than a street, a stop or a town of that name.
    pub is_house: bool,
    /// The map says that people go there for culture.
    pub is_cultural: bool,
}

/// Main tags of what is no house. Stops are often called like the theatre behind them.
const OUTSIDE: [&str; 7] = [
    "boundary",
    "highway",
    "landuse",
    "place",
    "public_transport",
    "railway",
    "waterway",
];

/// Amenities that are no house either, although a car park is called like the hall above it.
const NO_HOUSE: [&str; 21] = [
    "atm",
    "bench",
    "bicycle_parking",
    "bicycle_rental",
    "bus_station",
    "car_rental",
    "car_sharing",
    "charging_station",
    "clock",
    "ferry_terminal",
    "fountain",
    "fuel",
    "motorcycle_parking",
    "parking",
    "parking_entrance",
    "parking_space",
    "post_box",
    "recycling",
    "taxi",
    "toilets",
    "vending_machine",
];

/// Values of the main tag of houses with a programme.
const CULTURAL: [&str; 15] = [
    "arts_centre",
    "cinema",
    "community_centre",
    "concert_hall",
    "conference_centre",
    "events_venue",
    "exhibition_centre",
    "gallery",
    "library",
    "museum",
    "music_venue",
    "nightclub",
    "planetarium",
    "social_centre",
    "theatre",
];

impl Hit {
    fn place(mut self) -> Option<Place> {
        let mut first = |keys: &[&str]| {
            keys.iter()
                .find_map(|k| self.address.remove(*k))
                .unwrap_or_default()
        };
        let number = first(&["house_number"]);
        let road = first(&["road", "pedestrian", "square", "footway"]);
        let tags = self.extratags.unwrap_or_default();
        let number_there = match &self.osm_id {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let osm_id = format!("{}/{number_there}", self.osm_type);
        Some(Place {
            at: Point {
                lat: self.lat.parse().ok()?,
                lon: self.lon.parse().ok()?,
            },
            name: self.name.unwrap_or_default(),
            street: if road.is_empty() || number.is_empty() {
                String::new()
            } else {
                format!("{road} {number}")
            },
            city: first(&["city", "town", "village", "municipality", "hamlet"]),
            region: first(&["county", "state_district", "region"]),
            state: first(&["state"]),
            country: first(&["country"]),
            website: ["website", "contact:website"]
                .iter()
                .find_map(|k| tags.get(*k))
                .filter(|u| u.starts_with("http"))
                .cloned(),
            osm_id: Some(osm_id).filter(|i| is_osm_id(i)),
            wikidata_id: tags.get("wikidata").filter(|q| is_wikidata_id(q)).cloned(),
            hours: tags
                .get("opening_hours")
                .filter(|h| h.len() <= 300)
                .cloned(),
            is_house: !OUTSIDE.contains(&self.category.as_str())
                && !NO_HOUSE.contains(&self.kind.as_str()),
            is_cultural: CULTURAL.contains(&self.kind.as_str()),
        })
    }
}

/// `None` if the place is unknown or the service does not answer; nothing depends on it.
pub async fn find(app: &App, place: &str) -> Option<Point> {
    look(app, place).await.map(|p| p.at)
}

/// Like [`find`], with everything the map says about the place.
pub async fn look(app: &App, place: &str) -> Option<Place> {
    if place.trim().is_empty() {
        return None;
    }
    let query = [("q", place), ("limit", "1"), ("extratags", "1")];
    let hits: Vec<Hit> = ask(app, app.config.geocoder_url.clone(), &query).await?;
    hits.into_iter().next()?.place()
}

/// The house of this name in this city, as the map has it, not the stop in front of it.
pub async fn houses(app: &App, name: &str, city: &str) -> Vec<Place> {
    let q = format!("{name}, {city}");
    let query = [("q", &*q), ("limit", "5"), ("extratags", "1")];
    let hits: Option<Vec<Hit>> = ask(app, app.config.geocoder_url.clone(), &query).await;
    let hits = hits.unwrap_or_default().into_iter();
    hits.filter_map(Hit::place).filter(|p| p.is_house).collect()
}

/// The entry with this id, as `way/123`. `None`: no answer. `Some(None)`: there is none any more.
pub async fn entry(app: &App, osm_id: &str) -> Option<Option<Place>> {
    let url = app.config.geocoder_url.strip_suffix("/search")?;
    let (kind, number) = osm_id.split_once('/')?;
    let id = format!("{}{number}", kind.chars().next()?.to_uppercase());
    let query = [("osm_ids", &*id), ("extratags", "1")];
    let hits: Vec<Hit> = ask(app, format!("{url}/lookup"), &query).await?;
    Some(hits.into_iter().find_map(Hit::place))
}

/// What is there. The street is the nearest one, not an address.
pub async fn around(app: &App, at: Point) -> Option<Place> {
    let url = app.config.geocoder_url.strip_suffix("/search")?;
    let (lat, lon) = (at.lat.to_string(), at.lon.to_string());
    let query = [("lat", &*lat), ("lon", &*lon), ("zoom", "12")];
    let hit: Hit = ask(app, format!("{url}/reverse"), &query).await?;
    hit.place()
}

async fn ask<T: DeserializeOwned>(app: &App, url: String, query: &[(&str, &str)]) -> Option<T> {
    let mut last = app.geocoding.lock().await;
    if let Some(at) = *last {
        tokio::time::sleep(PAUSE.saturating_sub(at.elapsed())).await;
    }
    let request = app
        .reader
        .http()
        .get(url)
        .query(query)
        .query(&[
            ("format", "jsonv2"),
            ("addressdetails", "1"),
            ("accept-language", "de"),
        ])
        .timeout(Duration::from_secs(8));
    // Whoever asks may stop waiting for the answer.
    *last = Some(Instant::now());
    let answer = request.send().await.and_then(|r| r.error_for_status());
    *last = Some(Instant::now());
    match answer {
        Ok(r) => r.json().await.ok(),
        Err(e) => {
            // Without the address: it may be somebody's home.
            tracing::warn!("the map does not answer: {}", e.without_url());
            None
        }
    }
}
