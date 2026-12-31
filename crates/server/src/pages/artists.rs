//! Adding artists by hand, what they are called, and where else they can be found.

use super::{html, Page};
use crate::auth::{Curator, Me};
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::reader::parse_address;
use crate::{labels, musicbrainz, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::{Html, Redirect};
use axum::Form;
use chrono::{Duration, Utc};
use happenings_core::matching::{plain, same_day};
use happenings_core::EventCandidate;
use happenings_store::{EventRow, Follows, Match, Namesake, Offer, Profile, Renamed, Role};
use serde::Deserialize;
use std::time::Duration as Wait;

const MAX_NAME: usize = 120;
const MAX_LINKS: usize = 10;
const MAX_ADDRESS: usize = 500;
/// Nobody waits longer than this to hear whose profile it is.
const LOOK_UP: Wait = Wait::from_secs(5);

#[derive(Template)]
#[template(path = "pages/artist_new.html")]
struct NewPage {
    page: Page,
    name: String,
    curator: bool,
    links: Vec<(String, String)>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Wanted {
    pub name: String,
}

pub async fn new(
    State(app): State<App>,
    Me(me): Me,
    Query(q): Query<Wanted>,
) -> Result<Html<String>> {
    let person = Person::load(&app, me).await?;
    html(&NewPage {
        page: Page::new("Künstler*in hinzufügen", "szene", &person)
            .back("/kuenstler", "Künstler*innen"),
        name: q.name.trim().to_owned(),
        curator: person.profile.role >= Role::Curator,
        links: Vec::new(),
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ArtistForm {
    name: String,
    url: String,
    links: String,
}

/// Everybody may add a name to follow. Addresses are seen by all, so curators enter them.
pub async fn create(
    State(app): State<App>,
    Me(me): Me,
    Form(f): Form<ArtistForm>,
) -> Result<Redirect> {
    let (url, links) = match me.role >= Role::Curator {
        true => (website(&f.url)?, profiles(&f.links)?),
        false => (None, String::new()),
    };
    let id = enter(&app, &me, &f.name, url, links).await?;
    Ok(Redirect::to(&format!("/kuenstler/{id}")))
}

/// From a link a curator added. A profile is linked to, a website is read.
pub async fn add(app: &App, me: &Profile, name: &str, link: &str, profile: bool) -> Result<i64> {
    match profile {
        true => {
            let id = app.store.artist_named(&proper(name)?).await?;
            let old = app.store.artist(id).await?.ok_or(AppError::NotFound)?;
            enter(
                app,
                me,
                name,
                None,
                profiles(&format!("{}\n{link}", old.links))?,
            )
            .await
        }
        false => enter(app, me, name, website(link)?, String::new()).await,
    }
}

fn proper(name: &str) -> Result<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    match (1..=MAX_NAME).contains(&name.chars().count()) {
        true => Ok(name),
        false => Err(AppError::Invalid(format!(
            "Der Name braucht 1 bis {MAX_NAME} Zeichen."
        ))),
    }
}

async fn enter(
    app: &App,
    me: &Profile,
    name: &str,
    url: Option<String>,
    links: String,
) -> Result<i64> {
    let id = app.store.artist_named(&proper(name)?).await?;
    if url.is_some() || !links.is_empty() {
        // Somebody we know already keeps what is not entered anew.
        let old = app.store.artist(id).await?.ok_or(AppError::NotFound)?;
        let links = if links.is_empty() { old.links } else { links };
        app.store
            .set_artist_links(id, url.or(old.url).as_deref(), &links)
            .await?;
    }
    app.store
        .set_follow(me.id, "artist", &id.to_string(), true)
        .await?;
    Ok(id)
}

pub async fn links(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(f): Form<ArtistForm>,
) -> Result<Redirect> {
    let old = app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    let links = profiles(&f.links)?;
    app.store
        .set_artist_links(id, website(&f.url)?.as_deref(), &links)
        .await?;
    let new = links
        .lines()
        .filter(|l| !old.links.lines().any(|o| o == *l));
    for link in new.take(3) {
        if offer(&app, id, &old.name, link).await? {
            return Ok(Redirect::to(&format!("/kuenstler/{id}#name-neu")));
        }
    }
    Ok(Redirect::to(&format!("/kuenstler/{id}#links")))
}

/// Does somebody else know whose profile it is, and by another name? Then a person may take it.
async fn offer(app: &App, id: i64, name: &str, link: &str) -> Result<bool> {
    let Ok(url) = parse_address(link) else {
        return Ok(false);
    };
    let found = tokio::time::timeout(LOOK_UP, musicbrainz::behind(app, &url)).await;
    let Some(found) = found.ok().flatten().and_then(|n| proper(&n).ok()) else {
        return Ok(false);
    };
    if plain(&found) == plain(name) {
        return Ok(false);
    }
    let offer = Offer {
        name: found,
        link: link.to_owned(),
    };
    app.store.offer_name(id, &offer).await?;
    Ok(app.store.name_offer(id).await?.is_some())
}

/// A better name, as the page shows it.
#[derive(Default)]
pub struct Naming {
    /// In the field: what somebody typed, or the name as it is.
    pub typed: String,
    /// Sources call them that, too.
    pub others: String,
    /// (name, "Instagram")
    pub offer: Option<(String, String)>,
    /// Who has the typed name already: number, name, how many dates.
    pub twin: Option<(i64, String, String)>,
}

/// `wanted`: a name somebody typed that is taken.
pub async fn naming(
    app: &App,
    id: i64,
    name: &str,
    wanted: &str,
    events: &[EventRow],
) -> Result<Naming> {
    let mut out = Naming {
        typed: name.to_owned(),
        others: app.store.other_names(id).await?.join(", "),
        offer: app
            .store
            .name_offer(id)
            .await?
            .map(|o| (o.name, link_name(&o.link))),
        twin: None,
    };
    let other = app.store.artist_called(wanted.trim()).await?;
    if let Some(other) = other.filter(|o| *o != id) {
        if let Some(a) = app.store.artist(other).await? {
            let on = |e: &&EventRow| e.artists.iter().any(|x| x.id == other);
            let n = events.iter().filter(on).count();
            out.typed = a.name.clone();
            out.twin = Some((other, a.name, labels::count(n, "Termin", "Terminen")));
        }
    }
    Ok(out)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NameForm {
    name: String,
    /// They know that somebody has the name, and it is the same one.
    zusammen: Option<String>,
    /// Not the name we offered.
    nein: Option<String>,
}

pub async fn rename(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(f): Form<NameForm>,
) -> Result<Redirect> {
    app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    if f.nein.is_some() {
        app.store.refuse_offer(id).await?;
        return Ok(Redirect::to(&format!("/kuenstler/{id}")));
    }
    let name = proper(&f.name)?;
    let to = match app.store.rename_artist(id, &name).await? {
        Renamed::Done => id,
        Renamed::Taken(other) if f.zusammen.is_some() => {
            app.store.merge_artists(id, other).await?;
            other
        }
        Renamed::Taken(_) => {
            let q = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("name", &name)
                .finish();
            return Ok(Redirect::to(&format!("/kuenstler/{id}?{q}#name")));
        }
    };
    Ok(Redirect::to(&format!("/kuenstler/{to}")))
}

pub async fn remove(State(app): State<App>, _: Curator, Path(id): Path<i64>) -> Result<Redirect> {
    app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    app.store.remove_artist(id).await?;
    Ok(Redirect::to("/kuenstler"))
}

pub async fn read_now(State(app): State<App>, _: Curator, Path(id): Path<i64>) -> Result<Redirect> {
    app.store.hurry_tour(id).await?;
    Ok(Redirect::to(&format!("/kuenstler/{id}#links")))
}

#[derive(Debug, Deserialize)]
pub struct WhoForm {
    /// Empty: none of them.
    mbid: String,
}

/// A person says which entry at MusicBrainz it is. It is fetched in the background.
pub async fn who(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(f): Form<WhoForm>,
) -> Result<Redirect> {
    let old = app
        .store
        .artist_match(id)
        .await?
        .ok_or(AppError::NotFound)?;
    let known = f.mbid.is_empty() || old.choices().iter().any(|c| c.mbid == f.mbid);
    if !known {
        return Err(AppError::Invalid("Diesen Eintrag kennen wir nicht.".into()));
    }
    let now = Utc::now();
    let none = f.mbid.is_empty();
    app.store
        .forget_verdict(crate::judge::ARTIST, id, 0)
        .await?;
    app.store
        .save_match(&Match {
            artist_id: id,
            state: if none { "none" } else { "waiting" }.into(),
            mbid: (!none).then_some(f.mbid),
            how: "person".into(),
            next_at: now,
            changed_at: now,
            ..Match::default()
        })
        .await?;
    Ok(Redirect::to(&format!("/kuenstler/{id}#wer")))
}

/// What MusicBrainz says about an artist, for their page.
#[derive(Default)]
pub struct Entry {
    /// (address, name)
    pub links: Vec<(String, String)>,
    /// The entry itself, once it is clear which one.
    pub href: Option<String>,
    pub why: &'static str,
    pub waiting: bool,
    pub choices: Vec<Namesake>,
}

pub fn address_of(mbid: &str) -> String {
    format!("https://musicbrainz.org/artist/{mbid}")
}

pub async fn entry(app: &App, id: i64, own_links: &str) -> Result<Entry> {
    let Some(m) = app.store.artist_match(id).await? else {
        return Ok(Entry::default());
    };
    let own: Vec<String> = own_links.lines().map(link_name).collect();
    let links = m.links.lines().map(|l| (l.to_owned(), link_name(l)));
    Ok(Entry {
        links: links.filter(|(_, name)| !own.contains(name)).collect(),
        why: match m.how.as_str() {
            "link" => "Erkannt an einem Link auf der Eventseite oder im Profil.",
            "genre" => "Erkannt am Namen und am Genre auf der Eventseite.",
            "model" => "Vom Sprachmodell zugeordnet.",
            "peer" => "Eine andere Instanz hat das zugeordnet.",
            _ => "Von Hand zugeordnet.",
        },
        waiting: m.state == "waiting",
        choices: m.choices(),
        href: m.mbid.filter(|_| m.state == "done").map(|i| address_of(&i)),
    })
}

/// How reading an artist's website goes, and the dates that are not on our wall.
#[derive(Default)]
pub struct Elsewhere {
    pub state: String,
    pub problem: Option<String>,
    /// Nobody here has said where they live, so no date is near.
    pub homeless: bool,
    /// (day, place)
    pub dates: Vec<(String, String)>,
}

pub async fn elsewhere(app: &App, id: i64, here: &[EventRow]) -> Result<Elsewhere> {
    let Some(tour) = app.store.tour(id).await? else {
        return Ok(Elsewhere::default());
    };
    let now = Utc::now();
    let known = |c: &EventCandidate| {
        here.iter()
            .any(|e| same_day((e.start_date, e.all_day), (c.start_date, c.all_day)))
    };
    Ok(Elsewhere {
        state: match (tour.last_run, tour.last_success) {
            (None, _) => "Wird in den nächsten Minuten gelesen, sobald jemand folgt.".into(),
            (_, Some(t)) => format!("Zuletzt gelesen {}.", labels::ago(t)),
            _ => String::new(),
        },
        problem: tour.last_error.clone(),
        homeless: crate::tour::homeless(app).await?,
        dates: tour
            .dates()
            .iter()
            .filter(|c| c.end_date.unwrap_or(c.start_date + Duration::hours(24)) > now)
            .filter(|c| !known(c))
            .map(|c| {
                let place = [c.venue_name.as_deref(), c.city.as_deref()];
                let place: Vec<&str> = place.into_iter().flatten().collect();
                (labels::date(c.start_date, app.config.tz), place.join(", "))
            })
            .collect(),
    })
}

fn address(s: &str) -> Result<String> {
    parse_address(s)
        .ok()
        .map(String::from)
        .filter(|u| u.len() <= MAX_ADDRESS)
        .ok_or_else(|| AppError::Invalid(format!("Das ist keine Web-Adresse: {s}")))
}

fn website(s: &str) -> Result<Option<String>> {
    match s.trim() {
        "" => Ok(None),
        s => address(s).map(Some),
    }
}

/// One address per line, each only once.
fn profiles(s: &str) -> Result<String> {
    let mut out: Vec<String> = Vec::new();
    for line in s.split_whitespace() {
        let a = address(line)?;
        if !out.contains(&a) {
            out.push(a);
        }
    }
    if out.len() > MAX_LINKS {
        return Err(AppError::Invalid(format!(
            "Höchstens {MAX_LINKS} Links, bitte."
        )));
    }
    Ok(out.join("\n"))
}

/// What a link is called: the name of a well-known place, otherwise its host.
pub fn link_name(address: &str) -> String {
    let host = url::Url::parse(address)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();
    let host = host.trim_start_matches("www.");
    [
        ("instagram.com", "Instagram"),
        ("facebook.com", "Facebook"),
        ("tiktok.com", "TikTok"),
        ("youtube.com", "YouTube"),
        ("bsky.app", "Bluesky"),
        ("soundcloud.com", "SoundCloud"),
        ("bandcamp.com", "Bandcamp"),
        ("spotify.com", "Spotify"),
        ("music.apple.com", "Apple Music"),
    ]
    .into_iter()
    .find(|(h, _)| host == *h || host.ends_with(&format!(".{h}")))
    .map_or_else(|| host.to_owned(), |(_, name)| name.to_owned())
}

/// Followed artists by name, also those without a date.
pub async fn followed(app: &App, follows: &Follows) -> Result<Vec<(i64, String)>> {
    let mut out = Vec::new();
    for id in &follows.artists {
        out.extend(app.store.artist(*id).await?.map(|a| (a.id, a.name)));
    }
    out.sort_by_key(|a| a.1.to_lowercase());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_named_and_checked() {
        assert_eq!(link_name("https://www.instagram.com/x/"), "Instagram");
        assert_eq!(link_name("https://moire.bandcamp.com/"), "Bandcamp");
        assert_eq!(link_name("https://notinstagram.com/"), "notinstagram.com");
        assert_eq!(link_name("https://mastodon.example/@x"), "mastodon.example");
        assert_eq!(
            profiles(" bsky.app/a\r\n\nhttps://bsky.app/a ").unwrap(),
            "https://bsky.app/a"
        );
        assert!(profiles("javascript:alert(1)").is_err());
    }
}
