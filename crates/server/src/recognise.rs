//! What a link is (ADR 0039): a place, a museum with several houses, an organiser on the road
//! or an artist.
//!
//! What a website declares for machines comes first, then a model if there is one, then the
//! addresses it prints. The answer is a proposal, and without one a person is asked.

use crate::reader::{self, Result};
use crate::{agent, houses, musicbrainz, profile, App};
use happenings_core::address::Address;
use happenings_core::choice::plain;
use happenings_core::{fit, genre, EventCandidate};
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
/// Below one of these a page is about one event. Whole words: `/veranstaltungsorte/x` is a place.
const BELOW: [&str; 24] = [
    "event",
    "events",
    "veranstaltung",
    "veranstaltungen",
    "programm",
    "program",
    "programme",
    "termin",
    "termine",
    "konzert",
    "konzerte",
    "concert",
    "concerts",
    "kalender",
    "calendar",
    "schedule",
    "show",
    "shows",
    "gig",
    "gigs",
    "ausstellung",
    "ausstellungen",
    "exhibition",
    "exhibitions",
];
/// Words of pages that sort a programme, next to those above and genres.
const SORTS: [&str; 82] = [
    "und",
    "and",
    "im",
    "in",
    "der",
    "die",
    "alle",
    "all",
    "archiv",
    "archive",
    "heute",
    "today",
    "morgen",
    "woche",
    "week",
    "monat",
    "month",
    "liste",
    "list",
    "suche",
    "search",
    "vorschau",
    "aktuell",
    "aktuelle",
    "current",
    "upcoming",
    "kommende",
    "reihen",
    "festivals",
    "partys",
    "parties",
    "tickets",
    "musik",
    "music",
    "theater",
    "tanz",
    "film",
    "filme",
    "kino",
    "literatur",
    "lesungen",
    "workshops",
    "kunst",
    "kinder",
    "familie",
    "familien",
    "fuehrungen",
    "januar",
    "jan",
    "february",
    "februar",
    "feb",
    "january",
    "maerz",
    "mrz",
    "march",
    "mar",
    "april",
    "apr",
    "mai",
    "may",
    "juni",
    "june",
    "jun",
    "juli",
    "july",
    "jul",
    "august",
    "aug",
    "september",
    "sep",
    "sept",
    "oktober",
    "october",
    "okt",
    "oct",
    "november",
    "nov",
    "dezember",
    "december",
    "dez",
    "dec",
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

/// What stands behind the name on a page that sells or tells something. Words that are part of
/// real names, such as music or live, are not here.
const NOT_A_NAME: [&str; 14] = [
    "official",
    "offiziell",
    "offizielle",
    "ticket",
    "tickets",
    "tour",
    "tourdaten",
    "dates",
    "website",
    "webseite",
    "homepage",
    "site",
    "shop",
    "store",
];

/// "kettama tickets" → "kettama" and "tickets". `None`: nothing to leave out.
pub fn bare_name(name: &str) -> Option<(String, String)> {
    let words: Vec<&str> = name.split_whitespace().collect();
    let odd = |w: &&&str| {
        let w = w.to_lowercase();
        NOT_A_NAME.contains(&w.trim_matches(|c: char| !c.is_alphanumeric()))
    };
    let kept = words.len() - words.iter().rev().take_while(odd).count();
    // "The Tour" is a name.
    let article = |w: &str| ["the", "die", "der", "das"].contains(&w.to_lowercase().as_str());
    if kept == 0 || kept == words.len() || (kept == 1 && article(words[0])) {
        return None;
    }
    let name = words[..kept].join(" ");
    let name = name.trim_end_matches(|c: char| !c.is_alphanumeric() && c != ')' && c != '!');
    (!name.is_empty()).then(|| (name.trim_end().to_owned(), words[kept..].join(" ")))
}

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

/// What the page calls itself, the best first: its headings, then the parts of its title. The
/// name of the website may stand before or behind the event.
fn names(page: &Page, body: &str) -> Vec<String> {
    let mut all: Vec<String> = page.titles.iter().map(|(h, _)| h.clone()).collect();
    let html = Html::parse_document(body);
    let text = |css: &str, attr: Option<&str>| {
        let found = html.select(&Selector::parse(css).ok()?).next()?;
        Some(match attr {
            Some(a) => found.value().attr(a)?.to_owned(),
            None => found.text().collect(),
        })
    };
    let titles = [
        text(r#"meta[property="og:title"]"#, Some("content")),
        text("title", None),
    ];
    for title in titles.into_iter().flatten() {
        let mut parts = vec![title.as_str()];
        for cut in [" | ", " – ", " — ", " - ", " → ", " · ", " @ "] {
            parts = parts.into_iter().flat_map(|p| p.split(cut)).collect();
        }
        all.extend(parts.into_iter().map(str::to_owned));
    }
    all.iter()
        .map(|n| n.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|n| !n.is_empty())
        .collect()
}

/// `/programm/konzerte` and `/programm/januar-2027` are lists, whatever they are called.
fn sorts(slug: &str) -> bool {
    slug.split('-').all(|w| {
        w.parse::<u32>().is_ok()
            || BELOW.contains(&w)
            || SORTS.contains(&w)
            || genre::known(w).is_some()
    })
}

/// The name in the words of an address: "Moiré's 2027" is `moires` there. Numbers do not count,
/// many put an id or a year on one side only.
fn words(name: &str) -> Vec<String> {
    let bare = |c: char| match c {
        'á' | 'à' | 'â' | 'ã' | 'å' => "a".to_owned(),
        'é' | 'è' | 'ê' | 'ë' => "e".to_owned(),
        'í' | 'ì' | 'î' | 'ï' => "i".to_owned(),
        'ó' | 'ò' | 'ô' | 'õ' | 'ø' => "o".to_owned(),
        'ú' | 'ù' | 'û' => "u".to_owned(),
        'ä' => "ae".to_owned(),
        'ö' => "oe".to_owned(),
        'ü' => "ue".to_owned(),
        'ß' => "ss".to_owned(),
        'ç' => "c".to_owned(),
        'ñ' => "n".to_owned(),
        '\'' | '’' | '‘' | '`' | '´' => String::new(),
        c if c.is_ascii_alphanumeric() => c.to_string(),
        _ => " ".to_owned(),
    };
    let plain: String = name.to_lowercase().chars().map(bare).collect();
    plain
        .split_whitespace()
        .filter(|w| w.parse::<u64>().is_err())
        .map(str::to_owned)
        .collect()
}

/// Does `long` begin with all of `short`? `year-s` and `years` are the same.
fn begins(long: &[String], short: &[String]) -> bool {
    let short = short.concat();
    (1..=long.len()).any(|n| long[..n].concat() == short)
}

/// `event.php?id=12` is one event, `events.php?page=2` is not.
fn by_number(url: &Url, last: &str) -> bool {
    const ONE: [&str; 8] = [
        "event",
        "veranstaltung",
        "termin",
        "konzert",
        "concert",
        "show",
        "gig",
        "ausstellung",
    ];
    const NUMBER: [&str; 6] = ["id", "eid", "uid", "event", "eventid", "event_id"];
    ONE.contains(&last)
        && url
            .query_pairs()
            .any(|(k, v)| NUMBER.contains(&k.to_lowercase().as_str()) && !v.is_empty())
}

/// One event by its address: below a programme, and called like the page or with a date in front.
/// The name is empty if the page does not say it. Most venues declare nothing, and without a
/// model this is all there is.
fn by_path(url: &Url, names: &[String]) -> Option<String> {
    let path = url.path().to_lowercase();
    let mut parts = path.split('/').rev().filter(|p| !p.is_empty());
    let last = parts.next()?;
    let last = last.split('.').next().unwrap_or(last);
    if by_number(url, last) {
        return Some(String::new());
    }
    // `/events/2027/01/x`
    let above = parts.find(|p| p.parse::<u32>().is_err())?;
    if !BELOW.contains(&above) || sorts(last) {
        return None;
    }
    let date = last
        .get(..10)
        .is_some_and(|d| d.parse::<chrono::NaiveDate>().is_ok());
    let path = words(last);
    let named = names.iter().find(|n| {
        let name = words(n);
        !name.is_empty()
            && !sorts(&name.join("-"))
            && (begins(&path, &name) || begins(&name, &path))
    });
    match named {
        Some(name) => Some(name.clone()),
        None => date.then(String::new),
    }
}

/// Its card for links says that it is one event. That is about the page itself, while
/// schema.org on the same page often names the place as well.
fn by_card(page: &Page, body: &str) -> Option<Doubt> {
    let path = page.url.path().to_lowercase();
    let last = path.split('/').rfind(|p| !p.is_empty())?;
    let html = Html::parse_document(body);
    let card = Selector::parse(r#"meta[property="og:type"]"#).ok()?;
    let kind = html.select(&card).next()?.value().attr("content")?.trim();
    let event = ["event", "events.event"].contains(&kind.to_lowercase().as_str());
    (event && !sorts(last))
        .then(|| Doubt::Event(names(page, body).into_iter().next().unwrap_or_default()))
}

/// What the page declares, then what its address says. Whoever says it is a place is one,
/// whatever else is there.
fn by_page(page: &Page, body: &str, types: &[String], events: &[EventCandidate]) -> Option<Doubt> {
    if fit::many_places(events, &HashSet::new()).is_some() {
        return Some(Doubt::Listing);
    }
    if page.url.path().trim_matches('/').is_empty() {
        return None;
    }
    let mut names = names(page, body);
    if let Some(title) = events.first().map(|e| plain(&e.title)) {
        // One evening or several of the same, and the page is called like it.
        let same = events.iter().all(|e| plain(&e.title) == title);
        let headings = page.titles.iter().map(|(h, _)| plain(h));
        // Titles have the name of the website in them, which events may begin with, too.
        let named = names.iter().any(|n| plain(n).contains(&title))
            || headings
                .filter(|h| !h.is_empty())
                .any(|h| title.contains(&h));
        if same && named {
            return Some(Doubt::Event(events[0].title.clone()));
        }
        // The page may be called "Clubnight", and only the event says its name. Others may be
        // what else is on.
        names.splice(0..0, events.iter().map(|e| e.title.clone()));
        let name = by_path(&page.url, &names)?;
        let one = events.iter().any(|e| plain(&e.title) == plain(&name));
        return (one || (same && name.is_empty())).then_some(Doubt::Event(name));
    }
    if let Some(name) = by_path(&page.url, &names) {
        return Some(Doubt::Event(name));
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
    if !site.recipe {
        seen.doubt = by_card(&page, &site.body);
        if seen.doubt.is_some() {
            return Ok(seen);
        }
    }
    // Many cities may be a tour, and a recipe knows its page.
    if !place && !tours && !site.recipe {
        seen.doubt = by_page(&page, &site.body, &types, &events);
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

    #[test]
    fn an_address_tells_one_event_from_a_list() {
        let at = |path: &str, name: &str| {
            let url = Url::parse(&format!("https://hof12.example{path}")).unwrap();
            by_path(&url, &[name.to_owned()])
        };
        let one = |path: &str, name: &str| assert_eq!(at(path, name).as_deref(), Some(name));
        one("/programm/moire-meets-probe", "MOIRÉ meets PROBE");
        one("/programm/kalender/moire-probe-3228", "Moiré + Probe");
        one("/events/2027/01/9134-moire.html", "Moiré");
        one("/veranstaltungen/drei-nuesse/", "Drei Nüsse");
        one("/programm/marteria", "Marteria");
        one("/konzerte/jazz-im-hof", "Jazz im Hof");
        // The page adds something, or the address does.
        one("/event/moire", "Moiré – Tour 2027");
        one("/event/moire-live-in-haan", "Moiré");
        // The year or an apostrophe on one side only.
        one(
            "/programm/new-years-eve-feat-probe2probe-11976",
            "New Year's Eve 2026 feat. Probe2Probe",
        );
        one("/en/schedule/2026-12-31-new-year-s-eve", "New Year’s Eve");
        // Old websites count.
        assert_eq!(at("/event.php?id=055dc6", "Suche").as_deref(), Some(""));
        // A date will do, where nobody says the name.
        let dated = at("/en/schedule/2027-05-09-special-event", "09.05.27");
        assert_eq!(dated.as_deref(), Some(""));
        for (path, name) in [
            ("/programm", "Programm"),
            ("/programm/konzerte", "Konzerte"),
            ("/programm/techno", "Techno"),
            ("/programm/januar-2027", "Januar 2027"),
            ("/programm/2027/01", "Januar 2027"),
            ("/schedule/2027-05-09", "09.05.27"),
            ("/programm/moire", "Programm"),
            ("/veranstaltungsorte/hof-12", "Hof 12"),
            ("/kuenstler/moire", "Moiré"),
            ("/ueber-uns", "Über uns"),
            ("/events.php?id=2", "Events"),
            ("/event.php?page=2", "Events"),
            ("/index.php?id=12", "Programm"),
        ] {
            assert_eq!(at(path, name), None, "{path}");
        }
    }

    #[test]
    fn nobody_is_called_tickets() {
        for (page, name, rest) in [
            ("kettama tickets", "kettama", "tickets"),
            ("Moiré – Official Website", "Moiré", "Official Website"),
            ("Moiré Tour Dates", "Moiré", "Tour Dates"),
        ] {
            let bare = bare_name(page);
            assert_eq!(bare, Some((name.into(), rest.into())), "{page}");
        }
        for name in [
            "Tickets",
            "The Tour",
            "Roxy Music",
            "Die Probe",
            "Tour de Trance",
            "",
        ] {
            assert_eq!(bare_name(name), None, "{name}");
        }
    }
}
