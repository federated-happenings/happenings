//! Who is that artist, as the web says (ADR 0034)? For everybody MusicBrainz does not know:
//! painters, actors, authors, small bands.
//!
//! We look for pages, open them, and let the model pick sentences. It never decides alone who
//! somebody is: a page counts if it is linked from an event here or names the venue. Anything
//! else is a proposal, and a person says whether it is right.

use crate::agent::{Cause, Share};
use crate::musicbrainz::{nobody, same_page};
use crate::progress::Kind;
use crate::reader::{ReadError, PAUSE};
use crate::{agent, search, App};
use chrono::{DateTime, Duration, Utc};
use happenings_core::web_url;
use happenings_extract_llm::profile::{self as llm, names, words};
use happenings_extract_llm::Page;
use happenings_store::{Appearance, Artist, ArtistProfile};
use std::time::Duration as Wait;
use url::Url;

const IDLE: Wait = Wait::from_secs(15);
const OUTAGE: Wait = Wait::from_secs(300);
/// People do new things, and small bands get websites.
const AGAIN_DAYS: i64 = 180;
const NOTHING_DAYS: i64 = 60;
/// Pages opened, and pages shown to the model.
const OPENED: usize = 8;
const SHOWN: usize = 5;
const LINKS: usize = 6;

/// Places where artists have a profile. We link to them, but do not read them.
pub const PLACES: [&str; 14] = [
    "instagram.com",
    "facebook.com",
    "tiktok.com",
    "youtube.com",
    "bsky.app",
    "soundcloud.com",
    "bandcamp.com",
    "spotify.com",
    "music.apple.com",
    "vimeo.com",
    "behance.net",
    "linktr.ee",
    "threads.net",
    "x.com",
];
/// A page that names the artist.
struct Found {
    page: Page,
    /// Why this must be the artist from here, if there is a reason: `link` or `venue`.
    sure: Option<&'static str>,
}

/// Searches for the next artist, if there is one. Returns how long to rest.
pub async fn next(app: &App) -> anyhow::Result<Wait> {
    let Some(model) = app.model() else {
        return Ok(IDLE);
    };
    let now = Utc::now();
    let all = app.config.musicbrainz_url.is_none();
    let Some((id, asked)) = app.store.due_profile(now, all).await? else {
        return Ok(IDLE);
    };
    // Events come first. Half of the questions is out of reach unless a person asks.
    let share = if asked { Share::All } else { Share::Half };
    if agent::used_up(app, &model, share).await?.is_some() {
        return Ok(IDLE);
    }
    let Some(artist) = app.store.artist(id).await? else {
        return Ok(IDLE);
    };
    let page = format!("/kuenstler/{id}");
    let _at_work = app.bench.begin(Kind::Profile, &artist.name, page);
    app.count(Kind::Profile).await;
    let before = app.store.artist_profile(id).await?;
    let old = before.clone().unwrap_or_default();
    let end = look_for(app, &model, &artist, &old).await;
    // Meanwhile somebody may have asked again or said no.
    if app.store.artist_profile(id).await? != before {
        return Ok(PAUSE);
    }
    let end = match end {
        Ok(found) => found,
        Err(Trouble::Internal(e)) => return Err(e),
        Err(Trouble::Model(e)) => {
            let next_at = match e {
                ReadError::Budget(period) => agent::renewed(app, period),
                _ => now + Duration::hours(1),
            };
            let state = match old.state.as_str() {
                "" => "waiting".into(),
                s => s.to_owned(),
            };
            app.store
                .save_profile(&ArtistProfile {
                    artist_id: id,
                    state,
                    note: e.to_string(),
                    next_at,
                    changed_at: if before.is_some() {
                        old.changed_at
                    } else {
                        now
                    },
                    ..old
                })
                .await?;
            return Ok(OUTAGE);
        }
    };
    let worse = match old.state.as_str() {
        "done" => end.state != "done",
        "open" => end.state == "none",
        _ => false,
    };
    let kept = match worse {
        // What is known does not go away because a page is down today.
        true => ArtistProfile {
            asked: false,
            note: end.note,
            next_at: end.next_at,
            ..old
        },
        false => end,
    };
    app.store.save_profile(&kept).await?;
    Ok(PAUSE)
}

enum Trouble {
    /// Our problem, not the artist's.
    Model(ReadError),
    Internal(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Trouble {
    fn from(e: E) -> Self {
        Trouble::Internal(e.into())
    }
}

async fn look_for(
    app: &App,
    model: &agent::Model,
    artist: &Artist,
    old: &ArtistProfile,
) -> Result<ArtistProfile, Trouble> {
    let now = Utc::now();
    let blank = ArtistProfile {
        artist_id: artist.id,
        state: "none".into(),
        refused: old.refused.clone(),
        next_at: now + Duration::days(NOTHING_DAYS),
        changed_at: now,
        ..ArtistProfile::default()
    };
    if nobody(&artist.name) {
        return Ok(blank);
    }
    let here = app.store.appearances(artist.id, now).await?;
    let (pages, trouble) = pages(app, artist, &here, old).await?;
    if pages.is_empty() {
        return Ok(ArtistProfile {
            note: trouble.clone().unwrap_or_default(),
            next_at: match trouble {
                Some(_) => now + Duration::days(1),
                None => blank.next_at,
            },
            ..blank
        });
    }
    let room = (model.window / pages.len()).min(6000);
    let shown: Vec<(String, String)> = pages
        .iter()
        .map(|f| {
            let text = llm::excerpt(&f.page.text, &artist.name, room);
            (f.page.url.to_string(), text)
        })
        .collect();
    let question = llm::question(&artist.name, &lines(&here), &shown);
    let reply = agent::ask_json(
        app,
        model,
        Cause::profile(artist.id),
        llm::system(),
        llm::schema(),
        &question,
    )
    .await
    .map_err(Trouble::Model)?;
    let Some(said) = llm::answer(&reply, pages.len()) else {
        return Ok(ArtistProfile {
            note: "Das Sprachmodell hat nichts Brauchbares geantwortet".into(),
            next_at: now + Duration::days(1),
            ..blank
        });
    };
    let chosen = |sure: bool| -> Vec<(usize, &str)> {
        said.same
            .iter()
            .filter(|n| !sure || pages[**n].sure.is_some())
            .map(|n| (*n, shown[*n].1.as_str()))
            .collect()
    };
    // What is proven needs nobody's word. Otherwise everything the model thinks fits is a
    // proposal.
    let mut told = llm::confirm(&said, &chosen(true));
    let proven = !told.about.is_empty();
    if !proven {
        told = llm::confirm(&said, &chosen(false));
    }
    let from: Vec<&Found> = match proven {
        true => chosen(true).iter().map(|(n, _)| &pages[*n]).collect(),
        false => said.same.iter().map(|n| &pages[*n]).collect(),
    };
    let (url, links) = addresses(&artist.name, &from);
    if told.about.is_empty() && told.what.is_none() && url.is_none() {
        return Ok(blank);
    }
    let mut sources: Vec<&str> = told
        .from
        .iter()
        .map(|n| pages[*n].page.url.as_str())
        .collect();
    if sources.is_empty() {
        sources = from.iter().map(|f| f.page.url.as_str()).collect();
    }
    let how = match proven {
        true if from.iter().any(|f| f.sure == Some("link")) => "link",
        true => "venue",
        false => "",
    };
    Ok(ArtistProfile {
        state: if proven { "done" } else { "open" }.into(),
        how: how.into(),
        what: told.what.unwrap_or_default(),
        about: told.about,
        fields: told.fields.join("\n"),
        url,
        links: links.join("\n"),
        sources: sources.join("\n"),
        model: Some(model.name.clone()),
        raw_hash: agent::fingerprint(from.iter().map(|f| f.page.text.as_str())),
        next_at: again(now),
        ..blank
    })
}

pub fn again(now: DateTime<Utc>) -> DateTime<Utc> {
    now + Duration::days(AGAIN_DAYS)
}

/// What the model hears about where somebody appears.
fn lines(here: &[Appearance]) -> Vec<String> {
    let line = |a: &Appearance| format!("{}: {}, {} {}", a.schema_type, a.title, a.venue, a.city);
    here.iter().map(line).collect()
}

/// Pages that name the artist, the surest first, and what went wrong with the search.
async fn pages(
    app: &App,
    artist: &Artist,
    here: &[Appearance],
    old: &ArtistProfile,
) -> anyhow::Result<(Vec<Found>, Option<String>)> {
    let clues = app.store.clues(artist.id).await?;
    let mut links: Vec<String> = artist.url.iter().cloned().collect();
    links.extend(artist.links.lines().map(str::to_owned));
    if let Some(m) = app.store.artist_match(artist.id).await? {
        links.extend(m.url);
        links.extend(m.links.lines().map(str::to_owned));
    }
    // What a person has confirmed stays right.
    if old.how == "person" && old.state == "done" {
        links.extend(old.sources.lines().map(str::to_owned));
    }
    // An event's page links to many. Those with the name in the address are about the artist.
    let named = |l: &&String| Url::parse(l).is_ok_and(|u| bears(&u, &artist.name));
    links.extend(clues.links.iter().filter(named).cloned());
    let events = here.iter().filter_map(|a| a.url.clone());
    let mut wanted: Vec<(Url, bool)> = links
        .iter()
        .cloned()
        .chain(events.take(2))
        .filter_map(|l| Some((Url::parse(&web_url(&l)?).ok()?, true)))
        .collect();

    let mut trouble = None;
    match search::wikipedia(app, &artist.name).await {
        Ok(hits) => wanted.extend(hits.into_iter().map(|h| (h.url, false))),
        Err(e) => trouble = Some(format!("Wikipedia: {e}")),
    }
    if search::ready(app).await {
        for query in queries(&artist.name, here) {
            match search::web(app, &query).await {
                Ok(hits) => wanted.extend(hits.into_iter().map(|h| (h.url, false))),
                Err(e) => trouble = Some(e.to_string()),
            }
        }
    }

    let refused: Vec<&str> = old.refused.lines().collect();
    let mut found: Vec<Found> = Vec::new();
    let mut seen: Vec<Url> = Vec::new();
    for (url, sure) in wanted {
        if seen.len() >= OPENED || found.len() >= SHOWN {
            break;
        }
        // Places for profiles show nothing without signing in.
        let known = seen.contains(&url) || refused.contains(&url.as_str());
        if known || is_at(&url, &PLACES) {
            continue;
        }
        seen.push(url.clone());
        if seen.len() > 1 {
            tokio::time::sleep(if cfg!(test) { Wait::ZERO } else { PAUSE }).await;
        }
        let page = match app.reader.allowed_page(url.clone()).await {
            Ok((url, html)) => Page::of(url, &html),
            Err(e) => {
                tracing::debug!("{url}: {e}");
                // It may be there tomorrow.
                if matches!(
                    e,
                    ReadError::Status(429 | 500..) | ReadError::Unreachable(_)
                ) {
                    trouble = trouble.or(Some(e.to_string()));
                }
                continue;
            }
        };
        let double = found.iter().any(|f| f.page.url == page.url);
        if double || refused.contains(&page.url.as_str()) || !names(&page.text, &artist.name) {
            continue;
        }
        let sure = match sure {
            true => Some("link"),
            false if here.iter().any(|a| tells_of(&page, a)) => Some("venue"),
            false => None,
        };
        found.push(Found { page, sure });
    }
    // A page that leads to the artist's own address is about them, too, and so is one that a
    // sure page names.
    let own: Vec<String> = links;
    for i in 0..found.len() {
        if found[i].sure.is_some() {
            continue;
        }
        let leads = |from: &Page, to: &str| from.links.iter().any(|l| same_page(to, l.as_str()));
        let page = &found[i].page;
        let there = own.iter().any(|o| leads(page, o));
        let back = found.iter().any(|f| {
            f.sure.is_some() && page.url.path() != "/" && leads(&f.page, page.url.as_str())
        });
        if there || back {
            found[i].sure = Some("link");
        }
    }
    found.sort_by_key(|f| f.sure.is_none());
    Ok((found, trouble))
}

/// Does the page name a venue where the artist appears here? Halls called "Halle" are
/// everywhere, so the city has to be there, too.
fn tells_of(page: &Page, a: &Appearance) -> bool {
    let venue = words(&a.venue);
    let distinct = venue.split_whitespace().count() > 1 && venue.len() > 10;
    match a.city.is_empty() {
        true => distinct && names(&page.text, &a.venue),
        false => names(&page.text, &a.venue) && names(&page.text, &a.city),
    }
}

/// Two questions for a search engine: what they do, and where they appear.
fn queries(name: &str, here: &[Appearance]) -> Vec<String> {
    let name = name.replace('"', " ");
    let trade = match here.first().map(|a| a.schema_type.as_str()) {
        Some("ExhibitionEvent") => "Künstler Ausstellung",
        Some("MusicEvent" | "DanceEvent" | "Festival") => "Musik",
        Some("TheaterEvent") => "Theater",
        Some("ComedyEvent") => "Comedy Kabarett",
        Some("LiteraryEvent") => "Autor Buch",
        _ => "",
    };
    let mut out = vec![format!("\"{name}\" {trade}").trim().to_owned()];
    if let Some(a) = here.first() {
        out.push(format!("\"{name}\" {} {}", a.venue, a.city).trim().into());
    }
    out
}

pub fn host(url: &Url) -> &str {
    let host = url.host_str().unwrap_or_default();
    host.trim_start_matches("www.")
}

pub fn is_at(url: &Url, places: &[&str]) -> bool {
    let host = host(url);
    places
        .iter()
        .any(|p| host == *p || host.ends_with(&format!(".{p}")))
}

/// All parts of the name one after the other, as people write them in addresses.
fn spellings(name: &str) -> [String; 2] {
    let plain = words(name).replace(' ', "");
    let long = plain
        .replace('ä', "ae")
        .replace('ö', "oe")
        .replace('ü', "ue")
        .replace('ß', "ss");
    let short = plain
        .replace('ä', "a")
        .replace('ö', "o")
        .replace('ü', "u")
        .replace('ß', "ss")
        .replace(['é', 'è', 'ê'], "e")
        .replace(['á', 'à', 'ã'], "a")
        .replace('ç', "c");
    [long, short]
}

/// Is the name in this address? Short ones may be there by chance.
fn bears(url: &Url, name: &str) -> bool {
    let letters = |s: &str| -> String { s.chars().filter(|c| c.is_alphanumeric()).collect() };
    let address = letters(&format!("{}{}", host(url), url.path()).to_lowercase());
    spellings(name)
        .iter()
        .any(|s| s.len() >= 5 && address.contains(s))
}

/// The artist's website and profiles, from the pages themselves and where these lead.
fn addresses(name: &str, from: &[&Found]) -> (Option<String>, Vec<String>) {
    let all = from
        .iter()
        .flat_map(|f| std::iter::once(&f.page.url).chain(&f.page.links))
        .filter(|u| bears(u, name));
    let (profiles, rest): (Vec<&Url>, Vec<&Url>) = all.partition(|u| is_at(u, &PLACES));
    let own = |u: &&&Url| {
        let mut bare = (**u).clone();
        bare.set_path("/");
        bears(&bare, name)
    };
    let website = rest.iter().find(own).map(|u| {
        let mut home = (**u).clone();
        home.set_path("/");
        home.set_query(None);
        home.to_string()
    });
    let mut places: Vec<&str> = Vec::new();
    let mut links = Vec::new();
    for u in profiles {
        // Buttons to share a page have its address in theirs.
        let shares = u.query().is_some_and(|q| q.contains("http")) || u.path().contains("share");
        if !shares && !places.contains(&host(u)) && links.len() < LINKS {
            places.push(host(u));
            links.push(u.to_string());
        }
    }
    (website, links)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn a_name_in_an_address() {
        for a in [
            "https://www.ina-mueller-quarz.de/werke",
            "https://instagram.com/ina.muller.quarz",
        ] {
            assert!(bears(&at(a), "Ina Müller-Quarz"), "{a}");
        }
        assert!(!bears(
            &at("https://museum.example/ina"),
            "Ina Müller-Quarz"
        ));
        assert!(!bears(&at("https://amelie.example/"), "Ame"), "too short");
    }

    #[test]
    fn websites_and_profiles() {
        let html = r#"<a href="https://inaquarz.example/werke?x=1">Web</a>
            <a href="https://www.instagram.com/inaquarz/">Insta</a>
            <a href="https://facebook.com/sharer?u=https://haus.example/ina-quarz">Teilen</a>
            <a href="https://de.wikipedia.org/wiki/Ina_Quarz">Wiki</a>
            <a href="https://instagram.com/museum">Museum</a>"#;
        let found = Found {
            page: Page::of(at("https://haus.example/ina-quarz"), html),
            sure: None,
        };
        let (url, links) = addresses("Ina Quarz", &[&found]);
        assert_eq!(url.as_deref(), Some("https://inaquarz.example/"));
        assert_eq!(links, ["https://www.instagram.com/inaquarz/"]);
    }

    #[test]
    fn a_venue_on_a_page_needs_its_city() {
        let page = |t: &str| Page::of(at("https://a.example/"), t);
        let halle = |city: &str| Appearance {
            title: "Glas".into(),
            schema_type: "ExhibitionEvent".into(),
            url: None,
            venue: "Halle".into(),
            city: city.into(),
        };
        assert!(tells_of(&page("2024 in der Halle, Haan"), &halle("Haan")));
        assert!(!tells_of(&page("2024 in der Halle, Köln"), &halle("Haan")));
        assert!(!tells_of(&page("2024 in der Halle"), &halle("")));
    }
}
