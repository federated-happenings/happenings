//! Whom somebody listens to, from ListenBrainz. They only tell us their name there: what they
//! hear is public at that service. We ask for their top artists once a week and keep them here.

use crate::App;
use chrono::{DateTime, Duration, Utc};
use happenings_network::is_mbid;
use happenings_store::{Artist, Heard, Result, TasteSource};
use serde::Deserialize;
use std::collections::HashMap;
use url::Url;

pub const LISTENBRAINZ: &str = "listenbrainz";
/// So many artists say enough about a taste.
const MOST: usize = 100;
const AGAIN_DAYS: i64 = 7;
const RETRY_HOURS: i64 = 6;
/// A year says more about today than all of it. New accounts only have the second.
const RANGES: [&str; 2] = ["year", "all_time"];

#[derive(Deserialize)]
struct Answer {
    payload: Payload,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(default)]
    artists: Vec<Top>,
}

#[derive(Deserialize)]
struct Top {
    artist_name: String,
    artist_mbid: Option<String>,
    #[serde(default)]
    listen_count: i64,
}

fn address(api: &str, account: &str) -> Option<Url> {
    let mut url = Url::parse(api).ok()?;
    url.path_segments_mut()
        .ok()?
        .pop_if_empty()
        .extend(["1", "stats", "user", account, "artists"]);
    Some(url)
}

/// `Err` is a sentence for the person.
async fn ask(app: &App, api: &str, account: &str) -> std::result::Result<Vec<Heard>, String> {
    let away = |e: reqwest::Error| {
        tracing::warn!("ListenBrainz: {}", e.without_url());
        "ListenBrainz antwortet gerade nicht. Wir versuchen es später noch mal.".to_owned()
    };
    let url = address(api, account).ok_or("Die Adresse von ListenBrainz stimmt nicht.")?;
    for range in RANGES {
        let query = [("range", range), ("count", &MOST.to_string())];
        let request = app.reader.http().get(url.clone()).query(&query);
        let response = request.send().await.map_err(away)?;
        match response.status().as_u16() {
            204 => continue,
            404 => return Err(format!("„{account}“ kennt ListenBrainz nicht.")),
            _ => {}
        }
        let response = response.error_for_status().map_err(away)?;
        let answer: Answer = response.json().await.map_err(away)?;
        let named = answer.payload.artists.into_iter();
        let named = named.filter(|a| !a.artist_name.trim().is_empty());
        let heard: Vec<Heard> = named
            .take(MOST)
            .enumerate()
            .map(|(i, a)| Heard {
                place: i as i64,
                name: a.artist_name.trim().chars().take(200).collect(),
                mbid: a.artist_mbid.filter(|m| is_mbid(m)),
                listens: a.listen_count,
            })
            .collect();
        if !heard.is_empty() {
            return Ok(heard);
        }
    }
    Err("ListenBrainz hat noch keine Auswertung für dich. Wir schauen später wieder nach.".into())
}

pub async fn read(app: &App, source: &TasteSource) -> Result<()> {
    let Some(api) = &app.config.listenbrainz_url else {
        return Ok(());
    };
    let now = Utc::now();
    match ask(app, api, &source.account).await {
        Ok(all) => {
            let next = now + Duration::days(AGAIN_DAYS);
            app.store.save_taste(source, Ok(&all), next).await
        }
        Err(why) => {
            let next = now + Duration::hours(RETRY_HOURS);
            app.store.save_taste(source, Err(&why), next).await
        }
    }
}

pub async fn round(app: &App, now: DateTime<Utc>) -> Result<()> {
    if app.config.listenbrainz_url.is_none() {
        return Ok(());
    }
    for source in app.store.due_taste_sources(now).await? {
        read(app, &source).await?;
    }
    Ok(())
}

fn plain(name: &str) -> String {
    let letters = name.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

/// To find those they hear among the artists we know.
#[derive(Default)]
pub struct Ears {
    by_mbid: HashMap<String, usize>,
    by_name: HashMap<String, (usize, Option<String>)>,
    /// Which entry at MusicBrainz our artists are.
    ours: HashMap<i64, String>,
}

impl Ears {
    pub async fn load(app: &App, profile: i64) -> Result<Ears> {
        let heard = app.store.heard(profile).await?;
        if heard.is_empty() {
            return Ok(Ears::default());
        }
        let mut ears = Ears {
            ours: app.store.artist_mbids().await?,
            ..Ears::default()
        };
        for h in heard {
            let place = h.place as usize;
            if let Some(m) = &h.mbid {
                ears.by_mbid.entry(m.clone()).or_insert(place);
            }
            let name = plain(&h.name);
            if !name.is_empty() {
                ears.by_name.entry(name).or_insert((place, h.mbid));
            }
        }
        Ok(ears)
    }

    /// How much they hear this artist, from 1, the most, down to 0. A name proves little, but
    /// it is all we have until we know who our artist is.
    pub fn hear(&self, a: &Artist) -> Option<f64> {
        let ours = self.ours.get(&a.id);
        let same = ours.and_then(|m| self.by_mbid.get(m)).copied();
        let place = same.or_else(|| {
            let (place, theirs) = self.by_name.get(&plain(&a.name))?;
            let other = ours.zip(theirs.as_ref()).is_some_and(|(a, b)| a != b);
            (!other).then_some(*place)
        })?;
        Some(1.0 - place as f64 / MOST as f64)
    }
}
