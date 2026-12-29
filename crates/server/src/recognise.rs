//! What a link is (ADR 0039): a place, a museum with several houses, an organiser on the road
//! or an artist.
//!
//! What a website declares for machines comes first, then a model if there is one, then the
//! addresses it prints. The answer is a proposal, and without one a person is asked.

use crate::reader::{self, Result};
use crate::{agent, houses, musicbrainz, profile, App};
use happenings_core::address::Address;
use happenings_core::choice::plain;
use happenings_core::{fit, EventCandidate};
use happenings_extract_llm::{kind, Page};
use scraper::{Html, Selector};
use serde_json::Value;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use url::Url;

/// Nobody waits longer than this for a proposal.
const ANSWER: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 12 });
const SEARCH: Duration = Duration::from_secs(12);
const LOOK_UP: Duration = Duration::from_secs(5);
const MAX_NAME: usize = 60;
/// So many cities in one programme are a tour.
const ON_THE_ROAD: usize = 3;
const PLACES: [&str; 26] = [
    "Museum",
    "ArtGallery",
    "MusicVenue",
    "EventVenue",
    "NightClub",
    "PerformingArtsTheater",
    "MovieTheater",
    "ComedyClub",
    "Library",
    "BookStore",
    "BarOrPub",
    "CafeOrCoffeeShop",
    "Restaurant",
    "StadiumOrArena",
    "CivicStructure",
    "TouristAttraction",
    "LandmarksOrHistoricalBuildings",
    "Church",
    "PlaceOfWorship",
    "EntertainmentBusiness",
    "Winery",
    "Brewery",
    "Zoo",
    "Aquarium",
    "Park",
    "Place",
];
const ARTISTS: [&str; 5] = [
    "MusicGroup",
    "PerformingGroup",
    "TheaterGroup",
    "DanceGroup",
    "ComedyGroup",
];
/// Profiles of people who make music. We do not read them.
const STAGES: [&str; 4] = [
    "bandcamp.com",
    "soundcloud.com",
    "open.spotify.com",
    "music.apple.com",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Place,
    Houses,
    OnTheRoad,
    Artist,
}

/// Why a link is probably not what somebody wants to add (ADR 0063).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doubt {
    /// A calendar or a ticket shop with the events of many places.
    Listing,
    /// The page of one event, with its name if we know it.
    Event(String),
    /// A map or an encyclopedia: about a place, not by it.
    About,
    /// An article, a product, a company: no programme.
    Other,
}

/// Shops and calendars for everybody's events. Some places have a page there, so that a person
/// may add one all the same.
const LISTINGS: [&str; 24] = [
    "eventim.de",
    "eventim-light.com",
    "ticketmaster.de",
    "ticketmaster.com",
    "reservix.de",
    "adticket.de",
    "koelnticket.de",
    "westticket.de",
    "muenchenticket.de",
    "eventbrite.de",
    "eventbrite.com",
    "rausgegangen.de",
    "eventfrog.de",
    "livegigs.de",
    "kulturkurier.de",
    "ra.co",
    "residentadvisor.net",
    "dice.fm",
    "bandsintown.com",
    "songkick.com",
    "meetup.com",
    "allevents.in",
    "ticketswap.de",
    "ticketswap.com",
];
const ABOUT: [&str; 9] = [
    "wikipedia.org",
    "wikidata.org",
    "openstreetmap.org",
    "maps.google.com",
    "maps.app.goo.gl",
    "maps.apple.com",
    "tripadvisor.de",
    "tripadvisor.com",
    "yelp.de",
];
/// What a page without a programme says it is.
const NO_PROGRAMME: [&str; 7] = [
    "Article",
    "NewsArticle",
    "ReportageNewsArticle",
    "BlogPosting",
    "Recipe",
    "Product",
    "JobPosting",
];

#[derive(Debug, Default)]
pub struct Seen {
    /// Show this first. Adding it takes a second thought.
    pub doubt: Option<Doubt>,
    /// No dates, and no way to them.
    pub dateless: bool,
    /// `None`: nobody knows, so a person says it.
    pub what: Option<What>,
    pub name: String,
    pub houses: Vec<(String, Address)>,
    /// A museum, which reads better than a place.
    pub museum: bool,
}

fn on(url: &Url, hosts: &[&str]) -> bool {
    let host = url.host_str().unwrap_or_default();
    hosts
        .iter()
        .any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

/// A page about somebody on a platform, not a website of their own.
pub fn is_profile(url: &Url) -> bool {
    on(url, &STAGES) || on(url, &profile::PLACES)
}

/// What the address alone gives away, without opening it.
pub fn by_address(url: &Url) -> Option<Doubt> {
    let google = url.host_str().is_some_and(|h| h.contains("google."));
    if on(url, &LISTINGS) {
        Some(Doubt::Listing)
    } else if on(url, &ABOUT) || (google && url.path().starts_with("/maps")) {
        Some(Doubt::About)
    } else {
        None
    }
}

/// What the page declares. Whoever says it is a place is one, whatever else is there.
fn by_page(page: &Page, types: &[String], events: &[EventCandidate]) -> Option<Doubt> {
    if fit::many_places(events, &HashSet::new()).is_some() {
        return Some(Doubt::Listing);
    }
    if page.url.path().trim_matches('/').is_empty() {
        return None;
    }
    if let Some(title) = events.first().map(|e| plain(&e.title)) {
        // One evening or several of the same, and the page is called like it.
        let same = events.iter().all(|e| plain(&e.title) == title);
        let mut headings = page.titles.iter().map(|(h, _)| plain(h));
        let named = headings.any(|h| !h.is_empty() && (h.contains(&title) || title.contains(&h)));
        return (same && named).then(|| Doubt::Event(events[0].title.clone()));
    }
    let other = types.iter().any(|t| NO_PROGRAMME.contains(&t.as_str()));
    other.then_some(Doubt::Other)
}

pub async fn look(app: &App, address: &str) -> Result<Seen> {
    let url = reader::parse_address(address)?;
    if is_profile(&url) {
        let name = tokio::time::timeout(LOOK_UP, musicbrainz::behind(app, &url)).await;
        let name = name.ok().flatten();
        return Ok(Seen {
            what: (on(&url, &STAGES) || name.is_some()).then_some(What::Artist),
            name: name.unwrap_or_default(),
            ..Seen::default()
        });
    }
    if let Some(doubt) = by_address(&url) {
        return Ok(Seen {
            doubt: Some(doubt),
            ..Seen::default()
        });
    }
    let site = app.reader.site(address).await?;
    let mut seen = Seen {
        name: site
            .name
            .filter(|n| n.chars().count() <= MAX_NAME)
            .unwrap_or_default(),
        ..Seen::default()
    };
    // A calendar says when, not whose it is.
    if site.feed {
        return Ok(seen);
    }
    let (types, artist) = declared(&site.body);
    let has = |all: &[&str]| types.iter().any(|t| all.contains(&t.as_str()));
    seen.museum = has(&["Museum"]);
    if has(&ARTISTS) && !has(&PLACES) {
        seen.what = Some(What::Artist);
        if let Some(name) = artist {
            seen.name = name;
        }
        return Ok(seen);
    }
    let events = app.reader.declared(&site.url, &site.body);
    let cities: HashSet<String> = events
        .iter()
        .filter_map(|e| e.city.as_ref().map(|c| c.to_lowercase()))
        .collect();
    // A band on tour and its promoter print the same list.
    let tours = cities.len() >= ON_THE_ROAD;
    let page = Page::of(site.url.clone(), &site.body);
    let place = has(&PLACES);
    // Many cities may be a tour, and a recipe knows its page.
    if !place && !tours && !site.recipe {
        seen.doubt = by_page(&page, &types, &events);
        if seen.doubt.is_some() {
            return Ok(seen);
        }
    }
    seen.dateless = !site.recipe && !site.leads && events.is_empty() && !page.dated();
    // Both take their time, and a person waits.
    let (answer, (home, mut found)) = tokio::join!(
        async {
            match place {
                true => None,
                false => asked(app, &page).await,
            }
        },
        search(app, &page, seen.name.is_empty(), !tours)
    );
    if seen.name.is_empty() {
        seen.name = home
            .filter(|n| n.chars().count() <= MAX_NAME)
            .unwrap_or_default();
    }
    if place {
        seen.what = Some(What::Place);
    } else if let Some((kind, name)) = answer {
        seen.what = match kind {
            kind::Kind::Venue => Some(What::Place),
            kind::Kind::Organiser => Some(What::OnTheRoad),
            kind::Kind::Artist => Some(What::Artist),
            _ => None,
        };
        seen.doubt = match kind {
            kind::Kind::Listing => Some(Doubt::Listing),
            kind::Kind::Event => Some(Doubt::Event(name.clone().unwrap_or_default())),
            kind::Kind::Other => Some(Doubt::Other),
            _ => None,
        };
        if seen.doubt.is_some() {
            return Ok(seen);
        }
        if seen.name.is_empty() {
            seen.name = name.unwrap_or_default();
        }
    }
    if matches!(seen.what, None | Some(What::Place)) && !found.is_empty() {
        houses::streets(app, &mut found).await;
        seen.houses = found;
        seen.what = Some(What::Houses);
    }
    Ok(seen)
}

/// What the start page calls the website, and the houses on the pages around.
async fn search(
    app: &App,
    page: &Page,
    name: bool,
    houses: bool,
) -> (Option<String>, Vec<(String, Address)>) {
    if !name && !houses {
        return (None, Vec::new());
    }
    let start = Instant::now();
    let home = tokio::time::timeout(SEARCH / 2, houses::home(app, &page.url)).await;
    let home = home.ok().flatten();
    let called = home.as_ref().and_then(|(u, b)| app.reader.name_on(u, b));
    if !houses {
        return (called, Vec::new());
    }
    let home = home.map(|(u, b)| Page::of(u, &b));
    let around = houses::around(app, page.clone(), home, false);
    let found = tokio::time::timeout(SEARCH.saturating_sub(start.elapsed()), around).await;
    (called, found.unwrap_or_default())
}

async fn asked(app: &App, page: &Page) -> Option<(kind::Kind, Option<String>)> {
    let model = app.model()?;
    let question = kind::question(page);
    let (system, schema) = (kind::system(), kind::schema());
    match agent::ask_at_once(app, &model, system, schema, &question, ANSWER).await {
        Ok(reply) => kind::answer(&reply, page),
        Err(e) => {
            tracing::debug!("what is {}: {e}", page.url);
            None
        }
    }
}

/// What a page says it is (schema.org), and the name of the artist if it is one. Not what it
/// says about its events: those name places and artists, too.
fn declared(body: &str) -> (Vec<String>, Option<String>) {
    let html = Html::parse_document(body);
    let mut out = (Vec::new(), None);
    let Ok(scripts) = Selector::parse(r#"script[type="application/ld+json"]"#) else {
        return out;
    };
    for s in html.select(&scripts) {
        if let Ok(v) = serde_json::from_str(&s.text().collect::<String>()) {
            walk(&v, &mut out);
        }
    }
    out
}

fn walk(v: &Value, out: &mut (Vec<String>, Option<String>)) {
    match v {
        Value::Array(all) => all.iter().for_each(|v| walk(v, out)),
        Value::Object(o) => {
            let types: Vec<&str> = match o.get("@type") {
                Some(Value::String(t)) => vec![t],
                Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).collect(),
                _ => Vec::new(),
            };
            if types.iter().any(|t| ARTISTS.contains(t)) && out.1.is_none() {
                let name = o.get("name").and_then(Value::as_str).unwrap_or_default();
                let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
                out.1 = Some(name).filter(|n| (1..=MAX_NAME).contains(&n.chars().count()));
            }
            out.0.extend(types.into_iter().map(str::to_owned));
            for key in ["@graph", "mainEntity"] {
                if let Some(v) = o.get(key) {
                    walk(v, out);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_speaks_for_itself_not_for_its_events() {
        let page = |json: &str| {
            declared(&format!(
                r#"<script type="application/ld+json">{json}</script>"#
            ))
        };
        let (types, name) = page(
            r#"{"@graph":[{"@type":"WebSite"},{"@type":["MusicGroup"],"name":"Die  Probe"}]}"#,
        );
        assert_eq!(types, ["WebSite", "MusicGroup"]);
        assert_eq!(name.as_deref(), Some("Die Probe"));
        let (types, name) = page(
            r#"{"@type":"MusicEvent","location":{"@type":"MusicVenue"},"performer":{"@type":"MusicGroup","name":"X"}}"#,
        );
        assert_eq!(types, ["MusicEvent"]);
        assert_eq!(name, None);
    }

    #[test]
    fn platforms() {
        let on = |s: &str| is_profile(&Url::parse(s).unwrap());
        assert!(on("https://moire.bandcamp.com/") && on("https://www.instagram.com/x"));
        assert!(!on("https://x.com.example/") && !on("https://hof12.example"));
        let doubt = |s: &str| by_address(&Url::parse(s).unwrap());
        assert_eq!(doubt("https://www.eventim.de/city/x"), Some(Doubt::Listing));
        assert_eq!(doubt("https://de.wikipedia.org/wiki/X"), Some(Doubt::About));
        assert_eq!(doubt("https://www.google.de/maps/x"), Some(Doubt::About));
        assert_eq!(doubt("https://infra.co/maps/"), None);
    }
}
