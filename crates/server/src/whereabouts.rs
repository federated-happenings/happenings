//! Finds out where a venue is: address, city, region, state and country.
//!
//! People give a website, tours and organisers give a name and a city. The rest stands in the
//! imprint, and the map knows the district and the country. What people entered always wins.

use crate::{geocode, profile, reader, App};
use chrono::Utc;
use happenings_core::address::{self, Address};
use happenings_core::geo::{distance_km, Point};
use happenings_core::{matching, SchemaType};
use happenings_store::{Settings, Venue, Whereabouts};
use scraper::{Html, Selector};
use serde_json::Value;
use std::time::Duration;
use url::Url;

/// Pages of a site we open for its address.
const MAX_PAGES: usize = 3;
/// A hit of the map further away from what we know is another place of the same name.
const SAME_PLACE_KM: f64 = 30.0;

/// The house is where its address is, or it is another one of that name.
const SAME_HOUSE_KM: f64 = 0.3;

/// Where addresses stand, the likeliest first: an imprint may name an office elsewhere.
const PAGES: [(&[&str], &str); 2] = [
    (&["kontakt", "contact", "anfahrt"], "Kontaktseite"),
    (
        &[
            "impressum",
            "imprint",
            "legal-notice",
            "/legal",
            "rechtlich",
        ],
        "Impressum",
    ),
];

/// One venue after the other, also those that tours and other instances brought.
pub async fn next(app: &App) -> anyhow::Result<Duration> {
    let Some(venue) = app.store.placeless(Utc::now()).await? else {
        // Cheap to ask, and whoever has just added a venue is waiting for its address.
        return Ok(Duration::from_secs(60));
    };
    find(app, &venue.id).await?;
    Ok(Duration::from_secs(2))
}

/// Remembers in which city, state and country they live.
pub fn settle(s: &mut Settings, found: geocode::Place) {
    (s.city, s.state) = (found.city, found.state);
    s.country = match found.country {
        // Asked, and it does not say.
        c if c.is_empty() => "-".into(),
        c => c,
    };
}

/// People whose place the map did not know when they typed it, perhaps because it did not
/// answer. Without coordinates nothing at changing places can be near them.
pub async fn homes(app: &App) -> anyhow::Result<()> {
    for p in app.store.profiles().await? {
        let place = p.settings.place;
        let known = p.settings.lat.zip(p.settings.lon);
        let known = known.map(|(lat, lon)| Point { lat, lon });
        if known.is_some() && !p.settings.country.is_empty() || known.is_none() && place.is_empty()
        {
            continue;
        }
        let found = match known {
            Some(at) => geocode::around(app, at).await,
            None => geocode::look(app, &place).await,
        };
        let Some(found) = found else {
            continue;
        };
        // Asking takes a while, and they may have changed something meanwhile.
        let now = app.store.profiles().await?;
        let Some(mut now) = now.into_iter().find(|n| n.id == p.id) else {
            continue;
        };
        let s = &mut now.settings;
        if s.place == place && s.lat == p.settings.lat && s.lon == p.settings.lon {
            let at = known.unwrap_or(found.at);
            (s.lat, s.lon) = (Some(at.lat), Some(at.lon));
            settle(s, found);
            app.store.save_settings(p.id, &now.settings).await?;
        }
    }
    Ok(())
}

/// The website of a festival names an office, not the field where people meet.
async fn is_festival(app: &App, id: &str) -> anyhow::Result<bool> {
    let all = app.store.upcoming(Utc::now()).await?;
    let mut here = all.iter().filter(|e| e.venue_id == id).peekable();
    Ok(here.peek().is_some() && here.all(|e| e.kind() == SchemaType::Festival))
}

/// Looks up whatever is missing about one venue.
pub async fn find(app: &App, id: &str) -> anyhow::Result<()> {
    let Some(mut v) = app.store.venue(id).await? else {
        return Ok(());
    };
    if v.floor {
        // It is where its venue is.
        return Ok(());
    }
    let mut w = Whereabouts::default();
    let channels = app.store.channels().await?;
    if channels.iter().any(|c| c.venue_id == id && c.rules.roams) {
        // An organiser has an office, but nothing happens there.
        app.store.set_whereabouts(id, &w).await?;
        return Ok(());
    }
    // A museum with several houses is none of them, and each has hours of its own.
    let all = app.store.venues().await?;
    let is_whole = all
        .iter()
        .any(|h| h.part_of.as_deref() == Some(id) && !h.floor);
    if is_whole {
        app.store.forget_identity(id).await?;
        v.osm_id = None;
    }
    if let Some(there) = &v.osm_id {
        match geocode::entry(app, there).await {
            Some(Some(p)) => {
                app.store.set_hours(id, p.hours.as_deref()).await?;
                w.url = p.website.filter(|_| v.part_of.is_none());
            }
            // Somebody has drawn the house anew.
            Some(None) => {
                app.store.forget_identity(id).await?;
                v.osm_id = None;
            }
            None => {}
        }
        if v.osm_id.is_some() && !v.address.is_empty() && !v.country.is_empty() {
            app.store.set_whereabouts(id, &w).await?;
            return Ok(());
        }
    }
    let mut hours = None;
    if v.address.is_empty() && !is_festival(app, id).await? {
        if let Some(url) = &v.url {
            if let Some((found, source)) = on_website(app, url, &v.city).await {
                w.address = found.street;
                w.address_source = source.into();
                w.city = found.city;
            }
        }
    }
    let either = |known: &str, found: &str| match known {
        "" => found.to_owned(),
        k => k.to_owned(),
    };
    let (address, city) = (either(&v.address, &w.address), either(&v.city, &w.city));
    // A name alone could be anywhere.
    let what = match address.as_str() {
        "" if city.is_empty() => String::new(),
        "" => format!("{}, {city}", v.name),
        a => [a, &city]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
    };
    let near = |p: &geocode::Place| {
        v.point()
            .is_none_or(|known| distance_km(known, p.at) <= SAME_PLACE_KM)
    };
    if let Some(p) = geocode::look(app, &what).await.filter(near) {
        let itself = matching::is_named(&p.name, &v.name);
        if address.is_empty() && itself {
            w.address = p.street;
            w.address_source = "OpenStreetMap".into();
            w.url = p.website.clone();
        }
        if w.city.is_empty() {
            w.city = p.city;
        }
        (w.region, w.state, w.country) = (p.region, p.state, p.country);
        w.at = Some(p.at);
        if itself && p.is_house && !is_whole {
            // The website of a house is that of its venue.
            w.url = w.url.or(p.website).filter(|_| v.part_of.is_none());
            (w.osm_id, w.wikidata_id, hours) = (p.osm_id, p.wikidata_id, p.hours);
        }
    } else if let Some(at) = v.point() {
        if let Some(p) = geocode::around(app, at).await {
            if w.city.is_empty() {
                w.city = p.city;
            }
            (w.region, w.state, w.country) = (p.region, p.state, p.country);
        }
    }
    let city = either(&city, &w.city);
    if v.osm_id.is_none() && w.osm_id.is_none() && !city.is_empty() && !is_whole {
        // An address leads to a building, which seldom has the name.
        let known = v.point().or(w.at);
        let within = if address.is_empty() {
            SAME_PLACE_KM
        } else {
            SAME_HOUSE_KM
        };
        let is_there = |p: &geocode::Place| {
            known.map_or(same_city(&city, &p.city), |k| {
                distance_km(k, p.at) <= within
            })
        };
        let whole = all.iter().find(|h| Some(&h.id) == v.part_of.as_ref());
        let site = v.url.as_deref().or(whole.and_then(|h| h.url.as_deref()));
        let at_address = !address.is_empty() && known.is_some();
        // People add the city, the map seldom does.
        let mut names = vec![v.name.clone(), matching::without_city(&v.name, &city)];
        names.retain(|n| !n.is_empty());
        names.dedup();
        let mut found = None;
        for name in names {
            let mut houses = geocode::houses(app, &name, &city).await;
            houses.retain(|p| is_there(p) && !matching::is_only_part(&p.name, &v.name));
            found = which(houses, &v.name, &city, site, at_address);
            if found.is_some() {
                break;
            }
        }
        if found.is_none() && at_address && site.is_some() {
            // The map may have another name, and only the stop in front has ours.
            let mut houses = geocode::houses(app, &address, &city).await;
            houses.retain(|p| is_there(p) && p.is_cultural && !p.name.is_empty());
            // One house of several is not all of them, though it stands at the address of the office.
            houses.retain(|p| has_site(p, site) && !matching::is_only_part(&p.name, &v.name));
            found = the_only(houses);
        }
        if let Some(p) = found {
            w.url = w.url.or(p.website).filter(|_| v.part_of.is_none());
            (w.osm_id, w.wikidata_id, hours) = (p.osm_id, p.wikidata_id, p.hours);
        }
    }
    if v.osm_id.is_none() {
        app.store.set_hours(id, hours.as_deref()).await?;
    }
    app.store.set_whereabouts(id, &w).await?;
    Ok(())
}

/// The entry that is this house. A longer name on the map is enough only for a place for culture
/// and if something else agrees: the address or the website.
fn which(
    houses: Vec<geocode::Place>,
    name: &str,
    city: &str,
    site: Option<&str>,
    at_address: bool,
) -> Option<geocode::Place> {
    if let Some(p) = houses.iter().find(|p| matching::is_named(&p.name, name)) {
        return Some(p.clone());
    }
    let could = houses.into_iter().filter(|p| {
        p.is_cultural
            && (at_address || has_site(p, site))
            && matching::is_short_for(name, &p.name, city)
    });
    the_only(could)
}

/// "Kunstsammlung" could be K20 or K21: then it is neither.
fn the_only(houses: impl IntoIterator<Item = geocode::Place>) -> Option<geocode::Place> {
    let mut houses = houses.into_iter();
    let first = houses.next()?;
    houses.all(|p| p.name == first.name).then_some(first)
}

/// Whether the map names the same website. A page where everybody has one says nothing.
fn has_site(p: &geocode::Place, site: Option<&str>) -> bool {
    let host = |url: &str| {
        let url = Url::parse(url).ok()?;
        let own = !profile::is_at(&url, &profile::PLACES);
        own.then(|| profile::host(&url).to_owned())
    };
    let ours = site.and_then(host);
    ours.is_some() && p.website.as_deref().and_then(host) == ours
}

/// The address on the page itself, or behind "Kontakt" or "Impressum".
async fn on_website(app: &App, url: &str, city: &str) -> Option<(Address, &'static str)> {
    let start = reader::parse_address(url).ok()?;
    let mut home = start.clone();
    home.set_path("/");
    home.set_query(None);
    // A calendar has no imprint, and an old programme page may be gone.
    let mut page = app.reader.allowed_page(start.clone()).await.ok();
    if page
        .as_ref()
        .is_none_or(|(_, body)| links(body, &home).is_empty())
        && start != home
    {
        tokio::time::sleep(reader::PAUSE).await;
        page = app.reader.allowed_page(home).await.ok().or(page);
    }
    let (at, body) = page?;
    let fits = |a: &Address| same_city(city, &a.city);
    if let Some(a) = declared(&body).into_iter().find(fits) {
        return Some((a, "Website"));
    }
    for (url, source) in links(&body, &at).into_iter().take(MAX_PAGES) {
        tokio::time::sleep(reader::PAUSE).await;
        let Ok((url, body)) = app.reader.allowed_page(url).await else {
            continue;
        };
        let text = happenings_extract_llm::Page::of(url, &body).text;
        let found = declared(&body).into_iter().chain(address::printed(&text));
        if let Some(a) = found.into_iter().find(fits) {
            return Some((a, source));
        }
    }
    None
}

/// The operator of a hall may sit in another city; then the address is not the venue's.
pub fn same_city(known: &str, found: &str) -> bool {
    let (known, found) = (known.trim().to_lowercase(), found.to_lowercase());
    known.is_empty() || found.contains(&known) || known.contains(&found)
}

/// Links of this site to pages with an address, in the order of [`PAGES`].
fn links(body: &str, at: &Url) -> Vec<(Url, &'static str)> {
    let html = Html::parse_document(body);
    let Ok(anchors) = Selector::parse("a[href]") else {
        return Vec::new();
    };
    let all: Vec<(String, Url)> = html
        .select(&anchors)
        .filter_map(|a| {
            let mut url = at.join(a.value().attr("href")?).ok()?;
            url.set_fragment(None);
            let words = a.text().collect::<String>();
            let words = format!("{} {}", url.path(), words).to_lowercase();
            (matches!(url.scheme(), "http" | "https") && url.host() == at.host())
                .then_some((words, url))
        })
        .collect();
    let mut out: Vec<(Url, &'static str)> = Vec::new();
    for (words, source) in PAGES {
        let hit = all
            .iter()
            .find(|(t, u)| words.iter().any(|w| t.contains(w)) && out.iter().all(|o| o.0 != *u));
        out.extend(hit.map(|(_, u)| (u.clone(), source)));
    }
    out
}

/// Addresses a page declares for machines (schema.org `PostalAddress`). Not those of its
/// events: they may be anywhere.
fn declared(body: &str) -> Vec<Address> {
    let html = Html::parse_document(body);
    let Ok(scripts) = Selector::parse(r#"script[type="application/ld+json"]"#) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for s in html.select(&scripts) {
        if let Ok(v) = serde_json::from_str(&s.text().collect::<String>()) {
            walk(&v, &mut out);
        }
    }
    out
}

fn walk(v: &Value, out: &mut Vec<Address>) {
    match v {
        Value::Array(all) => all.iter().for_each(|v| walk(v, out)),
        Value::Object(o) => {
            let text = |k: &str| {
                let text = o.get(k).and_then(Value::as_str).unwrap_or_default();
                text.split_whitespace().collect::<Vec<_>>().join(" ")
            };
            let is_event = |t: &str| t.ends_with("Event") || t == "Festival";
            let event = match o.get("@type") {
                Some(Value::String(t)) => is_event(t),
                Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).any(is_event),
                _ => false,
            };
            if event {
                return;
            }
            let (street, city) = (text("streetAddress"), text("addressLocality"));
            let short = |s: &str| !s.is_empty() && s.chars().count() <= 120;
            if short(&street) && short(&city) {
                out.push(Address {
                    street,
                    postcode: text("postalCode"),
                    city,
                });
            }
            o.values().for_each(|v| walk(v, out));
        }
        _ => {}
    }
}

/// "Kreis Mettmann, Nordrhein-Westfalen, Deutschland", without what the city says already.
pub fn wider(v: &Venue) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in [&v.region, &v.state, &v.country] {
        if !part.is_empty() && *part != v.city && !parts.contains(&part.as_str()) {
            parts.push(part);
        }
    }
    parts.join(", ")
}
