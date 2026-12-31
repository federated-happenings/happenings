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
use crate::{agent, judge, search, App};
use chrono::{DateTime, Duration, Utc};
use happenings_core::web_url;
use happenings_extract_llm::profile::{self as llm, names, words};
use happenings_extract_llm::{verdict, Page};
use happenings_store::{Appearance, Artist, ArtistProfile, Verdict};
use std::time::Duration as Wait;
use url::Url;

const IDLE: Wait = Wait::from_secs(15);
const OUTAGE: Wait = Wait::from_secs(300);
/// People do new things, and small bands get websites.
const AGAIN_DAYS: i64 = 180;
const NOTHING_DAYS: i64 = 60;
/// Pages opened, and pages shown to the model.
const OPENED: usize = 12;
/// Of one search, so that the next one has its turn.
const OF_ONE: usize = 4;
/// Letters about our events in one question.
const EVENTS: usize = 4000;
const SHOWN: usize = 5;
const LINKS: usize = 6;

/// Places where artists have a profile. We link to them, but do not read them.
pub const PLACES: [&str; 15] = [
    "instagram.com",
    "facebook.com",
    "tiktok.com",
    "youtube.com",
    "bsky.app",
    "soundcloud.com",
    "bandcamp.com",
    "mixcloud.com",
    "spotify.com",
    "music.apple.com",
    "vimeo.com",
    "behance.net",
    "linktr.ee",
    "threads.net",
    "x.com",
];
/// Some of these say something without signing in. SoundCloud does, too, in its own way.
const READABLE: [&str; 2] = ["bandcamp.com", "mixcloud.com"];
/// Their terms want no programs, so we only link to them.
pub const CLOSED: [&str; 2] = ["ra.co", "residentadvisor.net"];
/// Genres where whoever plays is more likely a DJ than a band.
const DECKS: [&str; 16] = [
    "techno",
    "house",
    "electro",
    "trance",
    "drum",
    "jungle",
    "garage",
    "disco",
    "dubstep",
    "bass",
    "rave",
    "club",
    "dj",
    "minimal",
    "downtempo",
    "breakbeat",
];
/// A page that names the artist.
struct Found {
    page: Page,
    /// The page of one of our events. It names others, too.
    event: bool,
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
    // Whoever is not found because nobody could look would stay empty for weeks.
    if !asked && search::ready(app).await && search::resting(app).await?.is_some() {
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
    let (end, verdict) = match end {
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
    if let Some(v) = verdict.filter(|_| !worse) {
        app.store.save_verdict(&v).await?;
    }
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
) -> Result<(ArtistProfile, Option<Verdict>), Trouble> {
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
        return Ok((blank, None));
    }
    let here = app.store.appearances(artist.id, now).await?;
    let (pages, trouble) = pages(app, artist, &here, old).await?;
    // Not found does not count if the search was down. Then we look again soon.
    let nobody = ArtistProfile {
        note: trouble.clone().unwrap_or_default(),
        next_at: match (&trouble, search::resting(app).await?) {
            (None, _) => blank.next_at,
            (Some(_), Some(t)) => t,
            (Some(_), None) => now + Duration::days(1),
        },
        ..blank.clone()
    };
    if pages.is_empty() {
        return Ok((nobody, None));
    }
    let events = judge::events(&app.store.told_of(artist.id).await?);
    let events: String = events.chars().take(EVENTS).collect();
    let room = model.window.saturating_sub(EVENTS).max(2000) / pages.len();
    let shown: Vec<(String, String)> = pages
        .iter()
        .map(|f| {
            let text = llm::excerpt(&f.page.text, &artist.name, room.min(6000));
            (f.page.url.to_string(), text)
        })
        .collect();
    let question = llm::question(&artist.name, &events, &shown);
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
        let useless = ArtistProfile {
            note: "Das Sprachmodell hat nichts Brauchbares geantwortet".into(),
            next_at: now + Duration::days(1),
            ..blank
        };
        return Ok((useless, None));
    };
    // Our own event proves nothing about itself.
    let holds = |(n, here, there): &(usize, String, String)| {
        !pages[*n].event && verdict::holds(&artist.name, &events, here, &shown[*n].1, there)
    };
    let sure: Vec<usize> = said
        .same
        .iter()
        .filter(|s| pages[s.0].sure.is_some() || holds(s))
        .map(|s| s.0)
        .collect();
    let all: Vec<usize> = said.same.iter().map(|s| s.0).collect();
    // What is proven needs nobody's word. Otherwise everything the model thinks fits is a
    // proposal.
    let found = gather(&artist.name, &said, &sure, &pages, &shown);
    let proven = found.is_some();
    let Some((told, from, url, links)) =
        found.or_else(|| gather(&artist.name, &said, &all, &pages, &shown))
    else {
        return Ok((nobody, None));
    };
    let mut sources: Vec<&str> = told
        .from
        .iter()
        .map(|n| pages[*n].page.url.as_str())
        .collect();
    if sources.is_empty() {
        sources = from.iter().map(|n| pages[*n].page.url.as_str()).collect();
    }
    let why = |how: &str| from.iter().any(|n| pages[*n].sure == Some(how));
    let how = match proven {
        false => "",
        true if why("link") => "link",
        true if why("venue") => "venue",
        true => "model",
    };
    let p = ArtistProfile {
        state: if proven { "done" } else { "open" }.into(),
        how: how.into(),
        what: told.what.unwrap_or_default(),
        about: told.about,
        fields: told.fields.join("\n"),
        url,
        links: links.join("\n"),
        sources: sources.join("\n"),
        model: Some(model.name.clone()),
        raw_hash: agent::fingerprint(from.iter().map(|n| pages[*n].page.text.as_str())),
        next_at: again(now),
        ..blank
    };
    let quotes = said
        .same
        .iter()
        .filter(|s| holds(s))
        .find(|s| from.contains(&s.0));
    let decided = match (how, quotes) {
        // Listed under *Jobs* with its proof, where one press takes it back.
        ("model", Some((_, here, there))) => Some(Verdict {
            answer: match p.what.is_empty() {
                true => "Text aus dem Netz".into(),
                false => p.what.clone(),
            },
            quote: judge::proof(&(here.clone(), there.clone())),
            reason: "Seite und Event nennen dasselbe.".into(),
            before: serde_json::to_string(&ArtistProfile {
                state: "open".into(),
                how: String::new(),
                ..p.clone()
            })?,
            ..judge::blank(judge::PROFILE, artist.id, &model.name)
        }),
        _ => None,
    };
    Ok((p, decided))
}

type Gathered = (llm::Told, Vec<usize>, Option<String>, Vec<String>);

/// What these pages say. `None` if that is nothing worth showing: that a page of one of our
/// events calls somebody a DJ is known already.
fn gather(
    name: &str,
    said: &llm::Said,
    which: &[usize],
    pages: &[Found],
    shown: &[(String, String)],
) -> Option<Gathered> {
    let texts: Vec<(usize, &str)> = which.iter().map(|n| (*n, shown[*n].1.as_str())).collect();
    let told = llm::confirm(said, &texts);
    let from: Vec<&Found> = which.iter().map(|n| &pages[*n]).collect();
    let (url, links) = addresses(name, &from);
    let elsewhere = told.from.iter().any(|n| !pages[*n].event);
    let something = !told.about.is_empty()
        || url.is_some()
        || !links.is_empty()
        || (told.what.is_some() && elsewhere);
    something.then(|| (told, which.to_vec(), url, links))
}

pub fn again(now: DateTime<Utc>) -> DateTime<Utc> {
    now + Duration::days(AGAIN_DAYS)
}

/// Pages that name the artist, the surest first, and what went wrong on the way.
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
    let start = |l: String| Url::parse(&web_url(&l)?).ok();
    let events: Vec<Url> = here
        .iter()
        .filter_map(|a| start(a.url.clone()?))
        .take(2)
        .collect();
    let known = links.iter().cloned().filter_map(start);
    let mut wanted: Vec<Url> = known.chain(events.clone()).collect();

    let mut trouble = None;
    let refused: Vec<&str> = old.refused.lines().collect();
    let mut found: Vec<Found> = Vec::new();
    let mut seen: Vec<Url> = Vec::new();
    let mut sure = true;
    let bill = app.store.on_the_same_bill(artist.id).await?;
    let mut queries = queries(&artist.name, here, &clues.genres, &bill).into_iter();
    let engine = search::ready(app).await;
    let mut asked = 0;
    let mut wiki = true;
    // Links first, then one search after the other, until somebody is found for sure.
    loop {
        let mut opened = 0;
        for url in std::mem::take(&mut wanted) {
            if seen.len() >= OPENED || found.len() >= SHOWN || (!sure && opened >= OF_ONE) {
                break;
            }
            let url = search::at_soundcloud(&url).unwrap_or(url);
            let known = seen.contains(&url) || refused.contains(&url.as_str());
            let stage = search::at_soundcloud(&url).is_some();
            // Most places for profiles show nothing without signing in.
            let shut = is_at(&url, &PLACES) && !is_at(&url, &READABLE) && !stage;
            if known || shut || is_at(&url, &CLOSED) {
                continue;
            }
            seen.push(url.clone());
            opened += 1;
            if seen.len() > 1 {
                tokio::time::sleep(if cfg!(test) { Wait::ZERO } else { PAUSE }).await;
            }
            let page = match look(app, &url).await {
                Ok(page) => page,
                Err(e) => {
                    tracing::debug!("{url}: {e}");
                    // It may be there tomorrow.
                    let later = matches!(
                        e,
                        ReadError::Status(429 | 500..) | ReadError::Unreachable(_)
                    );
                    // One page of many in a list of hits is no loss.
                    if later && sure {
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
            let event = events.contains(&url);
            found.push(Found { page, event, sure });
        }
        sure = false;
        if std::mem::take(&mut wiki) {
            match search::wikipedia(app, &artist.name).await {
                Ok(hits) => wanted.extend(hits.into_iter().map(|h| h.url)),
                Err(e) => trouble = Some(format!("Wikipedia: {e}")),
            }
            if !wanted.is_empty() {
                continue;
            }
        }
        let enough = asked >= 2 && found.iter().any(|f| f.sure.is_some() && !f.event);
        let full = seen.len() >= OPENED || found.len() >= SHOWN;
        let Some(query) = queries.next().filter(|_| engine && !enough && !full) else {
            break;
        };
        asked += 1;
        match search::web(app, &query).await {
            Ok(mut hits) => {
                // Engines also bring pages that have nothing to do with the name.
                hits.sort_by_key(|h| {
                    let said = format!("{} {}", h.title, h.snippet);
                    !(names(&said, &artist.name) || bears(&h.url, &artist.name))
                });
                wanted.extend(hits.into_iter().map(|h| h.url));
            }
            Err(e) => {
                trouble = Some(e.to_string());
                break;
            }
        }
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

/// A page somebody may be on. SoundCloud tells programs about its profiles in its own way.
pub async fn look(app: &App, url: &Url) -> Result<Page, ReadError> {
    if is_at(url, &CLOSED) {
        return Err(ReadError::Reserved);
    }
    let (url, html) = match search::at_soundcloud(url) {
        Some(at) => (at.clone(), search::soundcloud(app, &at).await?),
        None => app.reader.allowed_page(url.clone()).await?,
    };
    Ok(Page::of(url, &html))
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

/// Questions for a search engine, the best first: what they do and where, where their music is,
/// with whom they play, and the venue.
pub fn queries(name: &str, here: &[Appearance], genres: &[String], bill: &[String]) -> Vec<String> {
    let clean = |s: &str| {
        s.replace('"', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let name = clean(name);
    let first = here.first();
    let kind = first.map(|a| a.schema_type.as_str()).unwrap_or_default();
    let music = matches!(kind, "MusicEvent" | "DanceEvent" | "Festival");
    let decks = genres.iter().any(|g| {
        let g = words(g);
        DECKS.iter().any(|d| g.contains(&format!(" {d} ")))
    });
    let trade = match kind {
        "ExhibitionEvent" => "Künstler Ausstellung",
        _ if music && decks => "DJ",
        _ if music => "Musik",
        "TheaterEvent" => "Theater",
        "ComedyEvent" => "Comedy Kabarett",
        "LiteraryEvent" => "Autor Buch",
        _ => "",
    };
    let city = first.map(|a| clean(&a.city)).unwrap_or_default();
    let mut out = vec![format!("\"{name}\" {trade} {city}")];
    if music {
        out.push(format!("\"{name}\" soundcloud"));
        out.extend(bill.first().map(|b| format!("\"{name}\" \"{}\"", clean(b))));
    }
    if let Some(a) = first {
        out.push(format!("\"{name}\" {} {city}", clean(&a.venue)));
    }
    let mut out: Vec<String> = out.iter().map(|q| clean_spaces(q)).collect();
    out.dedup();
    out
}

fn clean_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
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

/// Is the name in this address? Short ones may be there by chance, so for them a whole part of it
/// has to be the name.
pub fn bears(url: &Url, name: &str) -> bool {
    let letters = |s: &str| -> String { s.chars().filter(|c| c.is_alphanumeric()).collect() };
    let address = letters(&format!("{}{}", host(url), url.path()).to_lowercase());
    let host = host(url);
    let site = host.rsplit_once('.').map_or(host, |(site, _)| site);
    let parts: Vec<String> = site
        .split('.')
        .chain(url.path().split('/'))
        .map(|p| letters(&p.to_lowercase()))
        .collect();
    spellings(name).iter().any(|s| match s.len() {
        0..=2 => false,
        3..=4 => parts.contains(s),
        _ => address.contains(s),
    })
}

/// The artist's website and profiles, from the pages themselves and where these lead.
fn addresses(name: &str, from: &[&Found]) -> (Option<String>, Vec<String>) {
    let all = from
        .iter()
        .flat_map(|f| std::iter::once(&f.page.url).chain(&f.page.links))
        .filter(|u| bears(u, name));
    let elsewhere = |u: &&Url| is_at(u, &PLACES) || is_at(u, &CLOSED);
    let (mut profiles, rest): (Vec<&Url>, Vec<&Url>) = all.partition(elsewhere);
    // Spotify has numbers instead of names. On a page of their own, the only one is theirs.
    let spotify: Vec<&Url> = from
        .iter()
        .filter(|f| !f.event && bears(&f.page.url, name))
        .filter_map(|f| {
            let theirs = |u: &&Url| host(u) == "open.spotify.com" && u.path().contains("/artist/");
            let mut there = f.page.links.iter().filter(theirs);
            let first = there.next()?;
            there.all(|u| u.path() == first.path()).then_some(first)
        })
        .collect();
    profiles.extend(spotify);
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
        for a in [
            "https://soundcloud.com/vexo",
            "https://www.instagram.com/vexo___/",
            "https://vexo.example/",
        ] {
            assert!(bears(&at(a), "VEXO"), "{a}");
        }
        assert!(!bears(&at("https://soundcloud.com/vexomusic"), "VEXO"));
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
            event: false,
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
