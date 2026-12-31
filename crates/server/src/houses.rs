//! Websites of several houses (ADR 0038): which houses there are, and which one an event is in.
//!
//! No model is asked. The house is printed with an event, on its own page, or a person says it.

use crate::progress::Kind;
use crate::reader::{self, PAUSE};
use crate::{geocode, pages, style, whereabouts, App};
use chrono::Utc;
use happenings_core::address::{self, Address};
use happenings_core::houses::{self, House, Where};
use happenings_core::{matching, web_url, EventCandidate};
use happenings_extract_llm::{details, Page};
use happenings_store::{EventRow, Origin, Venue};
use std::collections::{BTreeMap, HashSet};
use std::time::Duration;
use url::Url;

const IDLE: Duration = Duration::from_secs(15);
/// A person waits for the map.
const MAP: Duration = Duration::from_secs(5);
/// More are no houses but a list of partners.
const MOST: usize = 20;
/// So many pages of a website are opened to find its houses.
const MAX_PAGES: usize = 4;
/// Where houses stand with their addresses, the likeliest first.
const PAGES: [&str; 7] = [
    "besuch", "visit", "anfahrt", "standort", "kontakt", "contact", "museum",
];
/// These name others, too: who made the website, who looks after the data.
const IMPRINT: [&str; 2] = ["impressum", "imprint"];

/// What a source says about the place of an event: with it, or in its title.
pub fn said(c: &EventCandidate, all: &[House]) -> Where {
    let place = c.venue_name.as_deref().unwrap_or_default();
    match houses::printed(place, all) {
        Where::Unknown => houses::printed(&c.title, all),
        found => found,
    }
}

/// Looks at the page of the next event nobody could place. Returns how long to rest.
pub async fn next(app: &App) -> anyhow::Result<Duration> {
    let Some(id) = app.store.unhoused(Utc::now()).await? else {
        return Ok(IDLE);
    };
    // First, so that a page that breaks us is not the next one again.
    app.store.looked_for_house(id).await?;
    let Some(event) = app.store.event(id).await? else {
        return Ok(PAUSE);
    };
    let page = format!("/event/{id}");
    let _at_work = app.bench.begin(Kind::House, &event.title, page);
    app.count(Kind::House).await;
    let all = app.store.houses(&event.venue_id).await?;
    let found = look(app, &event, &all).await;
    let _one_at_a_time = app.reading.lock().await;
    app.store.put_in(id, &event.venue_id, &found, false).await?;
    Ok(PAUSE)
}

async fn look(app: &App, event: &EventRow, all: &[House]) -> Where {
    let url = event.url.as_deref().and_then(web_url);
    let Some(url) = url.and_then(|u| Url::parse(&u).ok()) else {
        return Where::Unknown;
    };
    let (url, html) = match app.reader.allowed_page(url).await {
        Ok(page) => page,
        Err(e) => {
            tracing::debug!("house of {}: {e}", event.id);
            return Where::Unknown;
        }
    };
    let page = Page::of(url, &html);
    // The start page speaks of all houses, and another page of something else.
    if page.url.path() == "/" || !details::about(&event.title, &page) {
        return Where::Unknown;
    }
    let declared = app.reader.declared(&page.url, &html);
    let mut places = declared
        .iter()
        .filter(|c| matching::similarity(&c.title, &event.title) >= 0.85)
        .filter_map(|c| c.venue_name.as_deref())
        .map(|p| houses::printed(p, all));
    if let Some(found) = places.find(|w| *w != Where::Unknown) {
        return found;
    }
    houses::on_page(
        page.beside(&event.title).unwrap_or_default(),
        page.summary.as_deref().unwrap_or_default(),
        &page.body,
        all,
    )
}

/// Houses with name and address, as the website prints them. Fewer than two are none.
pub async fn on_website(app: &App, address: &str) -> Vec<(String, Address)> {
    let Ok(start) = reader::parse_address(address) else {
        return Vec::new();
    };
    let Ok((url, html)) = app.reader.allowed_page(start).await else {
        return Vec::new();
    };
    let first = Page::of(url, &html);
    let home = home(app, &first.url)
        .await
        .map(|(u, html)| Page::of(u, &html));
    let mut found = around(app, first, home, true).await;
    streets(app, &mut found).await;
    found
}

/// Houses a programme names behind their rooms: "Halle E, Gasteig HP8". Fewer than two are none.
pub fn in_programme(told: &[EventCandidate]) -> Vec<(String, Address)> {
    let mut rooms: BTreeMap<&str, (HashSet<&str>, &str)> = BTreeMap::new();
    for c in told {
        let place = c.venue_name.as_deref().unwrap_or_default();
        let city = c.city.as_deref().unwrap_or_default();
        let Some((_, house)) = place.rsplit_once(',') else {
            continue;
        };
        let house = house.trim();
        if house.chars().any(char::is_alphabetic) && !house.eq_ignore_ascii_case(city) {
            rooms
                .entry(house)
                .or_insert((HashSet::new(), city))
                .0
                .insert(place);
        }
    }
    // One room behind a comma may be anything.
    rooms.retain(|_, (all, _)| all.len() > 1);
    if rooms.len() < 2 {
        return Vec::new();
    }
    let house = |(name, (_, city)): (&str, (HashSet<&str>, &str))| {
        let address = Address {
            city: city.to_owned(),
            ..Address::default()
        };
        (name.to_owned(), address)
    };
    rooms.into_iter().map(house).collect()
}

/// A house that is closed often has no address on its website. The map may know it.
pub async fn streets(app: &App, all: &mut [(String, Address)]) {
    let ask = async {
        for (name, a) in all.iter_mut().filter(|(_, a)| a.street.is_empty()) {
            let place = geocode::look(app, &format!("{name}, {}", a.city)).await;
            let itself = |p: &geocode::Place| {
                matching::similarity(&p.name, name) >= 0.85
                    && whereabouts::same_city(&a.city, &p.city)
            };
            if let Some(p) = place.filter(itself) {
                a.street = p.street;
            }
        }
    };
    // What is found by then stays.
    let _ = tokio::time::timeout(MAP, ask).await;
}

/// The start page of a website, if this is another one.
pub async fn home(app: &App, from: &Url) -> Option<(Url, String)> {
    let home = from.join("/").ok().filter(|h| h != from)?;
    tokio::time::sleep(PAUSE).await;
    app.reader.allowed_page(home).await.ok()
}

/// The same, beginning at pages that are open already. `imprint`: a person will sort them out.
pub async fn around(
    app: &App,
    first: Page,
    home: Option<Page>,
    imprint: bool,
) -> Vec<(String, Address)> {
    let mut found = address::labelled(&first.text);
    if found.len() > 1 {
        return found;
    }
    let mut links = first.links.clone();
    // The address of a programme may lead nowhere else.
    links.extend(home.into_iter().flat_map(|h| h.links));
    let mut next: Vec<Url> = Vec::new();
    let last = IMPRINT.iter().filter(|_| imprint);
    for word in PAGES.iter().chain(last) {
        let link = links.iter().find(|l| {
            l.host() == first.url.host()
                && l.path().to_lowercase().contains(*word)
                && **l != first.url
                && !next.contains(l)
        });
        next.extend(link.cloned());
    }
    for url in next.into_iter().take(MAX_PAGES) {
        if found.len() > 1 {
            break;
        }
        tokio::time::sleep(PAUSE).await;
        if let Ok((url, html)) = app.reader.allowed_page(url).await {
            let there = address::labelled(&Page::of(url, &html).text);
            if there.len() > found.len() {
                found = there;
            }
        }
    }
    match found.len() {
        2.. => found,
        _ => Vec::new(),
    }
}

/// "K20, Grabbeplatz 5, Düsseldorf": name, street and city. Only the name has to be there.
fn line(text: &str) -> Option<(String, String, String)> {
    let mut parts = text.splitn(3, ',').map(|p| {
        let p = p.split_whitespace().collect::<Vec<_>>().join(" ");
        p.chars().take(120).collect::<String>()
    });
    let name = parts.next().filter(|n| !n.is_empty())?;
    let street = parts.next().unwrap_or_default();
    Some((name, street, parts.next().unwrap_or_default()))
}

/// One house per line.
pub fn parse(text: &str) -> Vec<(String, String, String)> {
    text.lines().filter_map(line).take(MOST).collect()
}

/// Houses as lines for a form.
pub fn lines(all: &[(String, Address)]) -> String {
    // A comma in a name would end it.
    let line = |(name, a): &(String, Address)| {
        format!("{}, {}, {}", name.replace(',', ""), a.street, a.city)
    };
    all.iter()
        .take(MOST)
        .map(line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Adds a house to the venue with the website: one we know already, or a new one in the same
/// colours.
pub async fn add(
    app: &App,
    whole: &Venue,
    name: &str,
    street: &str,
    city: &str,
) -> anyhow::Result<()> {
    let city = if city.is_empty() { &whole.city } else { city };
    let known = app.store.venues().await?;
    let same = |v: &&Venue| {
        v.id != whole.id
            && v.part_of.as_ref().is_none_or(|p| *p == whole.id)
            && v.name.to_lowercase() == name.to_lowercase()
            && (v.city.is_empty() || v.city.to_lowercase() == city.to_lowercase())
    };
    let id = match known.iter().find(same) {
        Some(v) => v.id.clone(),
        None => {
            let free = free_id(&known, whole, name);
            app.store
                .save_venue(&Venue {
                    id: free.clone(),
                    name: name.to_owned(),
                    address: street.to_owned(),
                    city: city.to_owned(),
                    paper: whole.paper.clone(),
                    ink: whole.ink.clone(),
                    face: whole.face.clone(),
                    ..Venue::default()
                })
                .await?;
            free
        }
    };
    app.store.add_house(&whole.id, &id).await?;
    letter(app, &id).await?;
    whereabouts::find(app, &id).await?;
    Ok(())
}

/// Houses from before their names were drawn, when the instance starts. One that fails does not
/// keep the others waiting. Returns how many are left for another try.
pub async fn letter_all(app: &App) -> anyhow::Result<usize> {
    let mut left = 0;
    for id in app.store.unlettered().await? {
        if let Err(e) = letter(app, &id).await {
            tracing::warn!("lettering {id}: {e:#}");
            left += 1;
        }
    }
    Ok(left)
}

/// An address of its own for a house or a floor.
fn free_id(known: &[Venue], whole: &Venue, name: &str) -> String {
    let base = pages::slug(name);
    let taken = |id: &str| known.iter().any(|v| v.id == id);
    let id = match taken(&base) || base.is_empty() {
        true => format!("{}-{base}", whole.id),
        false => base,
    };
    let mut free = id.clone();
    let mut n = 2;
    while taken(&free) {
        free = format!("{id}-{n}");
        n += 1;
    }
    free
}

/// Gives a floor an entry of its own (ADR 0072), dressed like its venue.
pub async fn add_floor(app: &App, whole: &Venue, name: &str) -> anyhow::Result<()> {
    let known = app.store.venues().await?;
    let id = free_id(&known, whole, name);
    let floor = Venue {
        id: id.clone(),
        name: name.to_owned(),
        paper: whole.paper.clone(),
        ink: whole.ink.clone(),
        face: whole.face.clone(),
        ..Venue::default()
    };
    app.store.add_floor(&whole.id, &floor).await?;
    letter(app, &id).await
}

/// Draws the name of a house as its mark: the website has one logo for all of them, and that does
/// not say where to go. It is printed until somebody chooses another (ADR 0066), and drawn anew
/// when the name or the typeface changes.
pub async fn letter(app: &App, id: &str) -> anyhow::Result<()> {
    let Some(house) = app.store.venue(id).await?.filter(|v| v.part_of.is_some()) else {
        return Ok(());
    };
    let first = app.store.unlettered().await?.iter().any(|h| h == id);
    let face = house.face.as_deref().and_then(|f| f.parse().ok());
    let name = house.name.clone();
    let drawn = tokio::task::spawn_blocking(move || {
        let png = happenings_poster::lettering(&name, face.unwrap_or_default())?;
        style::mark(&png)
    });
    let Some(m) = drawn.await? else {
        return Ok(());
    };
    let version = m.version();
    let mark = (m.png.as_slice(), m.ratio, version.as_str());
    let print = first && house.mark.is_none();
    app.store.make_mark(id, Origin::Name, mark, print).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_programme_names_houses_behind_their_rooms() {
        let told = |places: &[&str]| -> Vec<String> {
            let one = |p: &&str| EventCandidate {
                venue_name: Some((*p).to_owned()),
                city: Some("München".into()),
                ..EventCandidate::new("Abend", Utc::now())
            };
            let all: Vec<_> = places.iter().map(one).collect();
            in_programme(&all).into_iter().map(|h| h.0).collect()
        };
        let rooms = [
            "Halle E, Gasteig HP8",
            "Halle E, 1. OG Lern Lab, Gasteig HP8",
            "Showroom, Gasteig Motorama",
            "Erdgeschoss, Gasteig Motorama",
            "Isarphilharmonie",
        ];
        assert_eq!(told(&rooms), ["Gasteig HP8", "Gasteig Motorama"]);
        assert!(
            told(&rooms[..3]).is_empty(),
            "one house is the venue itself"
        );
        assert!(told(&["A, München", "B, München", "A, 80331", "B, 80331"]).is_empty());
    }
}
