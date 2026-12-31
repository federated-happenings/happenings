//! The links of a venue or an artist (ADR 0074): one list and one field for both.

use super::artists::{address, link_name, offer, MAX_LINKS};
use crate::auth::Curator;
use crate::error::{AppError, Result};
use crate::reader::parse_address;
use crate::{labels, recognise, tour, App};
use axum::extract::{Path, State};
use axum::response::Redirect;
use axum::Form;
use chrono::Utc;
use happenings_store::{Artist, Reader};
use serde::Deserialize;
use std::time::Duration;

/// Longer than this nobody waits to hear that an address is wrong.
const GLANCE: Duration = Duration::from_secs(4);

/// One line of the list.
pub struct Link {
    pub href: String,
    /// "hof12.de/programm" or "Instagram"
    pub name: String,
    pub state: String,
    pub trouble: Option<String>,
    /// Where to take it away.
    pub leave: String,
}

impl Link {
    /// A profile, or whatever else we only show.
    pub fn shown(url: &str, page: &str) -> Link {
        Link {
            href: url.to_owned(),
            name: link_name(url),
            state: "Nur verlinkt".into(),
            trouble: None,
            leave: leave(page, url),
        }
    }
}

/// Without https:// and www.
pub fn site(url: &str) -> String {
    let s = url.split_once("://").map_or(url, |(_, rest)| rest);
    s.trim_start_matches("www.").trim_end_matches('/').into()
}

/// The question before a link goes, on the page it belongs to.
pub fn leave(page: &str, link: &str) -> String {
    let q = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("weg", link)
        .finish();
    format!("{page}?{q}#links")
}

/// A link somebody is about to take away.
pub struct Leaving {
    pub url: String,
    pub name: String,
    /// What happens then.
    pub says: String,
    /// It is the only one that is read: maybe the whole entry should go.
    pub last: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Away {
    /// The address of a link somebody wants to take away.
    pub weg: String,
}

fn says(read: bool, gone: usize) -> String {
    match (read, gone) {
        (false, _) => "Wir zeigen ihn dann nicht mehr an.".into(),
        (true, 0) => "Wir lesen die Seite nicht mehr. Kein kommendes Event geht verloren.".into(),
        (true, 1) => "Wir lesen die Seite nicht mehr. Ein kommendes Event steht nur dort und verschwindet.".into(),
        (true, n) => format!(
            "Wir lesen die Seite nicht mehr. {n} kommende Events stehen nur dort und verschwinden. Was jemand beantwortet hat, bleibt."
        ),
    }
}

pub async fn leaving_venue(app: &App, id: &str, url: &str) -> Result<Option<Leaving>> {
    let own = app.store.channels().await?.into_iter();
    let own: Vec<_> = own.filter(|c| c.venue_id == id && c.is_own()).collect();
    let channel = own.iter().find(|c| c.url == url);
    if channel.is_none() && !app.store.venue_links(id).await?.iter().any(|l| l == url) {
        return Ok(None);
    }
    let gone = match channel {
        Some(c) => app.store.goes_with(url, Reader::Channel(c.id)).await?.len(),
        None => 0,
    };
    Ok(Some(Leaving {
        url: url.to_owned(),
        name: channel.map_or_else(|| link_name(url), |_| site(url)),
        says: says(channel.is_some(), gone),
        last: channel.is_some() && own.len() == 1,
    }))
}

pub async fn leaving_artist(app: &App, a: &Artist, url: &str) -> Result<Option<Leaving>> {
    let read = tour::pages(a);
    let is_read = read.iter().any(|p| p == url);
    if !is_read && !a.links.lines().any(|l| l == url) {
        return Ok(None);
    }
    let gone = match is_read {
        true => app.store.goes_with(url, Reader::Artist(a.id)).await?.len(),
        false => 0,
    };
    Ok(Some(Leaving {
        url: url.to_owned(),
        name: if is_read { site(url) } else { link_name(url) },
        says: says(is_read, gone),
        last: is_read && read.len() == 1,
    }))
}

/// The links of an artist, those we read first.
pub async fn of_artist(app: &App, a: &Artist, followed: bool) -> Result<Vec<Link>> {
    let page = format!("/kuenstler/{}", a.id);
    let read = tour::pages(a);
    let now = Utc::now();
    let mut out = Vec::new();
    for url in &read {
        let t = app.store.tour(a.id, url).await?;
        let ahead = t.dates().iter().filter(|c| tour::is_ahead(c, now)).count();
        let ahead = labels::count(ahead, "Termin", "Termine");
        out.push(Link {
            href: url.clone(),
            name: site(url),
            state: match t.last_success {
                _ if !followed => "Wird gelesen, sobald jemand folgt".into(),
                Some(at) => format!("Gelesen {}, {ahead}", labels::ago(at)),
                None if t.last_run.is_some() => "Noch nicht gelesen".into(),
                None => "Wird in den nächsten Minuten gelesen".into(),
            },
            trouble: t.last_error.clone(),
            leave: leave(&page, url),
        });
    }
    let shown = a.links.lines().filter(|l| !read.iter().any(|r| r == l));
    out.extend(shown.map(|l| Link::shown(l, &page)));
    Ok(out)
}

#[derive(Debug, Deserialize)]
pub struct LinkForm {
    url: String,
    /// Not only the link, but whose it is.
    #[serde(default)]
    ganz: Option<String>,
}

fn full() -> AppError {
    AppError::Invalid(format!("Höchstens {MAX_LINKS} Links, bitte."))
}

/// Another link for a venue. Profiles are shown, everything else is read.
pub async fn add_to_venue(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
    Form(f): Form<LinkForm>,
) -> Result<Redirect> {
    let mut venue = app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    if venue.profile_id.is_some() {
        return Err(AppError::NotFound);
    }
    let there = Redirect::to(&format!("/ort/{id}#links"));
    let url = address(f.url.trim())?;
    let parsed = parse_address(&url)?;
    if recognise::is_profile(&parsed) {
        if app.store.venue_links(&id).await?.len() >= MAX_LINKS {
            return Err(full());
        }
        app.store.set_venue_link(&id, &url, true).await?;
        return Ok(there);
    }
    if venue.part_of.is_some() {
        let why = "Die Termine stehen auf der Website des ganzen Hauses. Füge den Link dort hinzu.";
        return Err(AppError::Invalid(why.into()));
    }
    if let Some(doubt) = recognise::by_address(&parsed) {
        return Err(AppError::Invalid(labels::doubt(&doubt).into()));
    }
    let channels = app.store.channels().await?;
    let mut own = channels.iter().filter(|c| c.venue_id == id && c.is_own());
    if own.clone().any(|c| c.url == url) {
        return Ok(there);
    }
    if own.clone().count() >= MAX_LINKS {
        return Err(full());
    }
    // A slip or a closed door: say so at once.
    if let Ok(Err(e)) = tokio::time::timeout(GLANCE, app.reader.glance(&url)).await {
        return Err(AppError::Invalid(e.to_string()));
    }
    // Read like what is there already: a museum for its exhibitions, an organiser on the road.
    let first = own.next().cloned();
    let hours = first.as_ref().map_or(72, |c| c.interval_hours);
    let channel = app.store.add_channel(&id, &url, "web", hours).await?;
    app.store.revive_channel(channel).await?;
    if let Some(c) = first {
        let rules = happenings_store::Rules {
            roams: c.rules.roams,
            exhibitions: c.rules.exhibitions,
            ..Default::default()
        };
        app.store.set_rules(channel, &rules).await?;
        app.store.sorted(channel).await?;
        app.store.set_share(channel, c.share).await?;
    }
    if venue.url.is_none() {
        venue.url = Some(url);
        app.store.save_venue(&venue).await?;
    }
    if let Some(c) = app.store.channel(channel).await? {
        super::venues::read_one(&app, c);
    }
    Ok(there)
}

pub async fn drop_from_venue(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
    Form(f): Form<LinkForm>,
) -> Result<Redirect> {
    app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    if f.ganz.is_some() {
        app.store.delete_venue(&id).await?;
        return Ok(Redirect::to("/links"));
    }
    let _one_at_a_time = app.reading.lock().await;
    let channels = app.store.channels().await?;
    let mut own = channels.iter().filter(|c| c.venue_id == id && c.is_own());
    match own.find(|c| c.url == f.url) {
        Some(c) => app.store.drop_channel(c.id).await?,
        None => app.store.set_venue_link(&id, &f.url, false).await?,
    }
    Ok(Redirect::to(&format!("/ort/{id}#links")))
}

/// Another link for an artist. It may know a better name (ADR 0073).
pub async fn add_to_artist(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(f): Form<LinkForm>,
) -> Result<Redirect> {
    let a = app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    let url = address(f.url.trim())?;
    let there = format!("/kuenstler/{id}#links");
    if a.url.as_ref() == Some(&url) || a.links.lines().any(|l| l == url) {
        return Ok(Redirect::to(&there));
    }
    if a.links.lines().count() >= MAX_LINKS {
        return Err(full());
    }
    app.store.allow_link(id, &url).await?;
    if a.url.is_none() && tour::is_read(&url) {
        app.store.set_artist_links(id, Some(&url), &a.links).await?;
    } else {
        let links = format!("{}\n{url}", a.links);
        app.store
            .set_artist_links(id, a.url.as_deref(), links.trim())
            .await?;
    }
    Ok(Redirect::to(&match offer(&app, id, &a.name, &url).await? {
        true => format!("/kuenstler/{id}#name-neu"),
        false => there,
    }))
}

pub async fn drop_from_artist(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(f): Form<LinkForm>,
) -> Result<Redirect> {
    let a = app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    let _one_at_a_time = app.reading.lock().await;
    let pages = tour::pages(&a);
    let next = pages.iter().find(|p| **p != f.url);
    app.store
        .drop_artist_link(id, &f.url, next.map(String::as_str))
        .await?;
    if f.ganz.is_some() {
        app.store.remove_artist(id).await?;
        return Ok(Redirect::to("/links"));
    }
    Ok(Redirect::to(&format!("/kuenstler/{id}#links")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn addresses_are_short() {
        assert_eq!(super::site("https://www.hof12.de/"), "hof12.de");
        assert_eq!(
            super::site("https://hof12.de/programm"),
            "hof12.de/programm"
        );
    }
}
