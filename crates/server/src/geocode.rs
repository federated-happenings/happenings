//! Finds coordinates for a place, once per place, with Nominatim (OpenStreetMap).

use crate::App;
use happenings_core::geo::Point;
use serde::Deserialize;

#[derive(Deserialize)]
struct Hit {
    lat: String,
    lon: String,
}

/// `None` if the place is unknown or the service does not answer; nothing depends on it.
pub async fn find(app: &App, place: &str) -> Option<Point> {
    if place.trim().is_empty() {
        return None;
    }
    let request = app
        .reader
        .http()
        .get(&app.config.geocoder_url)
        .query(&[("q", place), ("format", "jsonv2"), ("limit", "1")])
        .timeout(std::time::Duration::from_secs(8));
    let hits: Vec<Hit> = match request.send().await.and_then(|r| r.error_for_status()) {
        Ok(r) => r.json().await.ok()?,
        Err(e) => {
            tracing::warn!("geocoding {place:?}: {e}");
            return None;
        }
    };
    let hit = hits.first()?;
    Some(Point {
        lat: hit.lat.parse().ok()?,
        lon: hit.lon.parse().ok()?,
    })
}
