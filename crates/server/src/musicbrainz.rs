//! Who is that artist (ADR 0026)? Looked up once at MusicBrainz, for genres and links.
//!
//! A name alone proves nothing: there are many bands called Nebula. An entry counts if one of
//! its links or genres is also on an event's page, or if a person says so. What another
//! instance says is only a hint which entry to look at.

use crate::progress::Kind;
use crate::App;
use chrono::{Duration, Utc};
use happenings_core::web_url;
use happenings_network::{artist_id, is_mbid};
use happenings_store::{Clues, Match, Namesake};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::time::Duration as Wait;
use url::Url;

/// MusicBrainz allows one request a second.
const PAUSE: Wait = Wait::from_millis(if cfg!(test) { 1 } else { 1100 });
/// The longest pause before asking once more: 2, 4, 9, 18, 35 seconds.
const PATIENCE: Wait = Wait::from_millis(PAUSE.as_millis() as u64 * 32);
const IDLE: Wait = Wait::from_secs(30);
const OUTAGE: Wait = Wait::from_secs(600);
/// Entries change slowly, and small bands may get one later.
const AGAIN_DAYS: i64 = 120;
/// Namesakes looked at closely.
const CLOSE: usize = 5;
const GENRES: usize = 4;
const LINKS: usize = 6;
/// On a bill, but nobody's name.
const NOBODY: [&str; 9] = [
    "support",
    "supportact",
    "specialguest",
    "specialguests",
    "guest",
    "tba",
    "tbc",
    "djset",
    "various",
];
/// Named on half of all pages, so sharing one of them proves nothing.
const COMMON: [&str; 5] = ["rock", "pop", "electronic", "indie", "metal"];

#[derive(Deserialize)]
struct Hits {
    #[serde(default)]
    artists: Vec<Entry>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Entry {
    id: String,
    name: String,
    disambiguation: String,
    area: Option<Area>,
    aliases: Vec<Alias>,
    genres: Vec<Genre>,
    relations: Vec<Relation>,
}

#[derive(Debug, Deserialize)]
struct Area {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct Alias {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct Genre {
    name: String,
    #[serde(default)]
    count: i64,
}

#[derive(Debug, Deserialize)]
struct Relation {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    ended: bool,
    url: Option<Resource>,
}

#[derive(Debug, Deserialize)]
struct Resource {
    resource: String,
}

impl Entry {
    fn is_called(&self, name: &str) -> bool {
        let wanted = artist_id(name);
        std::iter::once(&self.name)
            .chain(self.aliases.iter().map(|a| &a.name))
            .any(|n| artist_id(n) == wanted)
    }

    /// Links that still lead somewhere: (kind, address).
    fn links(&self) -> impl Iterator<Item = (&str, String)> {
        self.relations
            .iter()
            .filter(|r| !r.ended)
            .filter_map(|r| Some((r.kind.as_str(), web_url(&r.url.as_ref()?.resource)?)))
    }

    fn website(&self) -> Option<String> {
        self.links()
            .find(|(kind, _)| *kind == "official homepage")
            .map(|(_, url)| url)
    }

    /// Where people listen and follow, not other databases. One of each kind of place.
    fn profiles(&self) -> Vec<String> {
        const SHOWN: [&str; 6] = [
            "bandcamp",
            "soundcloud",
            "social network",
            "youtube",
            "free streaming",
            "streaming",
        ];
        let mut seen = Vec::new();
        self.links()
            .filter(|(kind, _)| SHOWN.contains(kind))
            .filter(|(_, url)| {
                let host = Url::parse(url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_owned));
                let new = !seen.contains(&host);
                seen.push(host);
                new
            })
            .map(|(_, url)| url)
            .take(LINKS)
            .collect()
    }

    fn genres(&self) -> Vec<String> {
        let mut genres: Vec<&Genre> = self.genres.iter().collect();
        genres.sort_by_key(|g| std::cmp::Reverse(g.count));
        let names = genres.iter().map(|g| g.name.clone());
        names.take(GENRES).collect()
    }

    fn shares_link(&self, clues: &Clues) -> bool {
        self.links()
            .any(|(_, ours)| clues.links.iter().any(|theirs| same_page(&ours, theirs)))
    }

    fn shares_genre(&self, clues: &Clues) -> bool {
        self.genres.iter().any(|g| {
            let g = plain(&g.name);
            !COMMON.contains(&g.as_str()) && clues.genres.iter().any(|c| plain(c) == g)
        })
    }

    fn namesake(&self) -> Namesake {
        let area = self.area.as_ref().map(|a| a.name.clone());
        let mut about = vec![self.disambiguation.clone(), area.unwrap_or_default()];
        about.extend(self.genres().into_iter().take(2));
        about.retain(|s| !s.is_empty());
        Namesake {
            mbid: self.id.clone(),
            name: self.name.clone(),
            about: about.join(", "),
        }
    }
}

/// "Support" is on a bill, but it is nobody's name.
pub fn nobody(name: &str) -> bool {
    let name = plain(name);
    name.is_empty() || NOBODY.contains(&name.as_str())
}

fn plain(s: &str) -> String {
    let letters = s.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

/// Do two addresses lead to the same profile or website? `ours` is the one at MusicBrainz.
pub fn same_page(ours: &str, theirs: &str) -> bool {
    let parts = |s: &str| {
        let u = Url::parse(s).ok()?;
        let host = u.host_str()?.to_lowercase();
        let host = host.trim_start_matches("www.").trim_start_matches("m.");
        let path: Vec<String> = u
            .path_segments()?
            // Spotify puts the reader's language into the address.
            .filter(|p| !p.is_empty() && !p.starts_with("intl-"))
            .map(str::to_lowercase)
            .collect();
        Some((host.to_owned(), path))
    };
    let (Some((host, path)), Some((their_host, their_path))) = (parts(ours), parts(theirs)) else {
        return false;
    };
    // A website of their own: any page of it will do.
    host == their_host && (path.is_empty() || path == their_path)
}

/// Looks up the next artist, if there is one. Returns how long to rest.
pub async fn next(app: &App) -> anyhow::Result<Wait> {
    let Some(api) = &app.config.musicbrainz_url else {
        return Ok(Wait::from_secs(3600));
    };
    let Some(id) = app.store.due_matches(Utc::now()).await?.first().copied() else {
        return Ok(IDLE);
    };
    let Some(artist) = app.store.artist(id).await? else {
        return Ok(PAUSE);
    };
    let old = app.store.artist_match(id).await?;
    let page = format!("/kuenstler/{id}");
    let _at_work = app.bench.begin(Kind::Artist, &artist.name, page);
    app.count(Kind::Artist).await;
    match look_up(app, api.trim_end_matches('/'), &artist.name, id, old).await? {
        Ok(found) => {
            app.store.save_match(&found).await?;
            Ok(PAUSE)
        }
        Err(e) => {
            tracing::warn!("MusicBrainz, {}: {e}", artist.name);
            Ok(OUTAGE)
        }
    }
}

type Answer<T> = std::result::Result<T, reqwest::Error>;

async fn look_up(
    app: &App,
    api: &str,
    name: &str,
    artist_id: i64,
    old: Option<Match>,
) -> anyhow::Result<Answer<Match>> {
    let now = Utc::now();
    let old = old.unwrap_or_default();
    let mut m = Match {
        artist_id,
        refused: old.refused.clone(),
        next_at: now + Duration::days(AGAIN_DAYS),
        changed_at: now,
        ..Match::default()
    };

    // Known already, chosen by a person or named by another instance: only have a look.
    if let Some(mbid) = &old.mbid {
        match entry(app, api, mbid).await {
            // People know what they do. Everybody else has to get the name right.
            Ok(Some(e)) if old.how == "person" || e.is_called(name) => {
                return Ok(Ok(done(m, &e, &old.how, old.via)));
            }
            Ok(_) => m.refused = Some(mbid.clone()),
            Err(e) => return Ok(Err(e)),
        }
        tokio::time::sleep(PAUSE).await;
    }

    m.state = "none".into();
    if nobody(name) {
        return Ok(Ok(m));
    }
    let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
    let query = format!("artist:\"{quoted}\" OR alias:\"{quoted}\"");
    let query = [("query", query.as_str()), ("limit", "25")];
    let hits: Hits = match ask(app, &format!("{api}/artist"), &query).await {
        Ok(hits) => hits.unwrap_or(Hits { artists: vec![] }),
        Err(e) => return Ok(Err(e)),
    };
    let mut entries = Vec::new();
    let mut called: Vec<&Entry> = hits.artists.iter().filter(|e| e.is_called(name)).collect();
    // Written the same way first, then other spellings and aliases.
    called.sort_by_key(|e| e.name.to_lowercase() != name.to_lowercase());
    for hit in called.into_iter().take(CLOSE) {
        tokio::time::sleep(PAUSE).await;
        match entry(app, api, &hit.id).await {
            // Without genres and links there is nothing to win.
            Ok(Some(e)) if !e.genres.is_empty() || e.links().next().is_some() => entries.push(e),
            Ok(_) => {}
            Err(e) => return Ok(Err(e)),
        }
    }
    if entries.is_empty() {
        return Ok(Ok(m));
    }
    let clues = app.store.clues(artist_id).await?;
    let only = |fits: &dyn Fn(&Entry) -> bool| {
        let mut fitting = entries.iter().filter(|e| fits(e));
        fitting.next().filter(|_| fitting.next().is_none())
    };
    if let Some(e) = only(&|e| e.shares_link(&clues)) {
        return Ok(Ok(done(m, e, "link", None)));
    }
    if let Some(e) = only(&|e| e.shares_genre(&clues)) {
        return Ok(Ok(done(m, e, "genre", None)));
    }
    let choices: Vec<Namesake> = entries.iter().map(Entry::namesake).collect();
    m.state = "open".into();
    m.options = serde_json::to_string(&choices)?;
    Ok(Ok(m))
}

fn done(m: Match, e: &Entry, how: &str, via: Option<String>) -> Match {
    Match {
        state: "done".into(),
        mbid: Some(e.id.clone()),
        how: how.into(),
        genres: e.genres().join("\n"),
        url: e.website(),
        links: e.profiles().join("\n"),
        via,
        ..m
    }
}

async fn entry(app: &App, api: &str, mbid: &str) -> Answer<Option<Entry>> {
    if !is_mbid(mbid) {
        return Ok(None);
    }
    let with = [("inc", "aliases genres url-rels")];
    let found: Option<Entry> = ask(app, &format!("{api}/artist/{mbid}"), &with).await?;
    // Entries that were merged answer with their new id.
    Ok(found.filter(|e| is_mbid(&e.id)))
}

/// `None` if there is no such entry. The service is often busy for a moment, so one refusal
/// means nothing.
async fn ask<T: DeserializeOwned>(
    app: &App,
    address: &str,
    query: &[(&str, &str)],
) -> Answer<Option<T>> {
    let mut wait = PAUSE;
    loop {
        match ask_once(app, address, query).await {
            Err(e) if wait < PATIENCE && e.status().is_none_or(is_busy) => {
                wait *= 2;
                tokio::time::sleep(wait).await;
            }
            answer => return answer,
        }
    }
}

#[derive(Deserialize)]
struct Addresses {
    #[serde(default)]
    urls: Vec<Known>,
}

#[derive(Deserialize)]
struct Known {
    #[serde(default)]
    relations: Vec<Owner>,
}

#[derive(Deserialize)]
struct Owner {
    artist: Option<Named>,
}

#[derive(Deserialize)]
struct Named {
    id: String,
    name: String,
}

/// Whose profile is this? The platform itself is not opened. `None` if nobody or more than one
/// person is linked to it.
pub async fn behind(app: &App, profile: &Url) -> Option<String> {
    let api = app.config.musicbrainz_url.as_ref()?;
    let host = profile.host_str()?;
    let bare = host.trim_start_matches("www.").trim_start_matches("m.");
    // An album is on the pages of whoever made it.
    let path = match bare.ends_with(".bandcamp.com") {
        true => "",
        false => profile.path().trim_end_matches('/'),
    };
    // Entries are written in one of these ways.
    let ways = [bare.to_owned(), format!("www.{bare}")]
        .into_iter()
        .flat_map(|h| [format!("https://{h}{path}/"), format!("https://{h}{path}")]);
    let mut query: Vec<(&str, String)> = ways.map(|w| ("resource", w)).collect();
    query.push(("inc", "artist-rels".into()));
    let query: Vec<(&str, &str)> = query.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let address = format!("{}/url", api.trim_end_matches('/'));
    let found: Addresses = match ask(app, &address, &query).await {
        Ok(found) => found?,
        Err(e) => {
            tracing::debug!("MusicBrainz, {profile}: {e}");
            return None;
        }
    };
    let owners = found.urls.into_iter().flat_map(|u| u.relations);
    let mut owners: Vec<Named> = owners.filter_map(|r| r.artist).collect();
    owners.dedup_by(|a, b| a.id == b.id);
    match owners.as_slice() {
        [one] => Some(one.name.clone()),
        _ => None,
    }
}

fn is_busy(status: reqwest::StatusCode) -> bool {
    status.as_u16() == 429 || status.is_server_error()
}

async fn ask_once<T: DeserializeOwned>(
    app: &App,
    address: &str,
    query: &[(&str, &str)],
) -> Answer<Option<T>> {
    let request = app
        .reader
        .http()
        .get(address)
        .query(query)
        .query(&[("fmt", "json")]);
    let response = request.send().await?;
    if matches!(response.status().as_u16(), 400 | 404) {
        return Ok(None);
    }
    response.error_for_status()?.json().await.map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_the_same_page() {
        for (ours, theirs) in [
            (
                "https://www.instagram.com/lotte/",
                "http://instagram.com/Lotte?hl=de",
            ),
            (
                "https://open.spotify.com/artist/1a",
                "https://open.spotify.com/intl-de/artist/1a",
            ),
            ("https://lotte.example/", "https://www.lotte.example/tour"),
        ] {
            assert!(same_page(ours, theirs), "{ours} {theirs}");
        }
        for (ours, theirs) in [
            (
                "https://www.instagram.com/lotte/",
                "https://instagram.com/hof",
            ),
            ("https://www.instagram.com/lotte/", "https://instagram.com/"),
            ("https://lotte.example/", "https://hof.example/"),
        ] {
            assert!(!same_page(ours, theirs), "{ours} {theirs}");
        }
    }
}
