//! Adding artists by hand, and where else they can be found.

use super::{html, Page};
use crate::auth::{Curator, Me};
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::reader::parse_address;
use crate::{labels, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::{Html, Redirect};
use axum::Form;
use chrono::{Duration, Utc};
use happenings_core::matching::same_day;
use happenings_core::EventCandidate;
use happenings_store::{EventRow, Follows, Role};
use serde::Deserialize;

const MAX_NAME: usize = 120;
const MAX_LINKS: usize = 10;
const MAX_ADDRESS: usize = 500;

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
    name: String,
}

pub async fn new(
    State(app): State<App>,
    Me(me): Me,
    Query(q): Query<Wanted>,
) -> Result<Html<String>> {
    let person = Person::load(&app, me).await?;
    html(&NewPage {
        page: Page::new("Künstler*in hinzufügen", "orte", &person).back("/orte", "Orte"),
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
    let name = f.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(AppError::Invalid(format!(
            "Der Name braucht 1 bis {MAX_NAME} Zeichen."
        )));
    }
    let (url, links) = match me.role >= Role::Curator {
        true => (website(&f.url)?, profiles(&f.links)?),
        false => (None, String::new()),
    };
    let id = app.store.artist_named(&name).await?;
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
    Ok(Redirect::to(&format!("/kuenstler/{id}")))
}

pub async fn links(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(f): Form<ArtistForm>,
) -> Result<Redirect> {
    app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    app.store
        .set_artist_links(id, website(&f.url)?.as_deref(), &profiles(&f.links)?)
        .await?;
    Ok(Redirect::to(&format!("/kuenstler/{id}#links")))
}

pub async fn read_now(State(app): State<App>, _: Curator, Path(id): Path<i64>) -> Result<Redirect> {
    app.store.hurry_tour(id).await?;
    Ok(Redirect::to(&format!("/kuenstler/{id}#links")))
}

/// How reading an artist's website goes, and the dates that are not on our wall.
#[derive(Default)]
pub struct Elsewhere {
    pub state: String,
    pub problem: Option<String>,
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
