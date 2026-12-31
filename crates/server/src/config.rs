//! Configuration of the instance: environment variables and venue files.
//! Personal settings live in the database (happenings_store::Settings).

use crate::community::Signup;
use crate::App;
use anyhow::Context;
use chrono_tz::Tz;
use happenings_store::Venue;
use serde::Deserialize;
use std::net::SocketAddr;
use std::path::PathBuf;

/// H-A-P-P on a phone's keypad. 8080 is taken on half of all home servers.
pub const PORT: u16 = 4277;

const PLUGINS: &str =
    "https://raw.githubusercontent.com/federated-happenings/plugins/main/index.json";

#[derive(Debug, Clone)]
pub struct Config {
    pub listen: SocketAddr,
    /// Address people use, for links in feeds and mails.
    pub public_url: String,
    pub data_dir: PathBuf,
    /// On another disk, for copies of the database.
    pub backup_dir: Option<PathBuf>,
    pub venues_dir: PathBuf,
    pub tz: Tz,
    pub admin_token: Option<String>,
    /// Starting value: who may join. `closed`, `invite` or `open` (ADR 0021).
    pub signup: Signup,
    pub demo: bool,
    /// Only these sample venues, so two test instances have something to tell each other.
    pub demo_venues: Vec<String>,
    /// Starting values for the network page.
    pub share: bool,
    /// An instance: starting value, our venues may appear in the Fediverse. An index: offers
    /// that (ADR 0049).
    pub fediverse: bool,
    /// Only for `happenings index`: whom venues ask that do not want an account. A mail or web
    /// address, shown to everybody.
    pub contact: Option<String>,
    pub name: Option<String>,
    /// Index node that hands our events on.
    pub index: Option<String>,
    /// Only for `happenings index`: let new instances in without asking.
    pub index_open: bool,
    /// Language model for pages without feed: an address with the OpenAI chat API.
    pub llm_url: Option<String>,
    pub llm_model: Option<String>,
    pub llm_key: Option<String>,
    pub llm_vision: Option<String>,
    pub llm_daily: u32,
    /// From Monday to Sunday. `None`: only the day counts.
    pub llm_weekly: Option<u32>,
    pub llm_window: usize,
    /// Questions to the model at the same time.
    pub llm_parallel: usize,
    /// Another model that tells which events are alike (ADR 0046).
    pub embedding_model: Option<String>,
    /// `None`: it is where the language model is.
    pub embedding_url: Option<String>,
    pub embedding_key: Option<String>,
    /// Starting value of the key agents show.
    pub agent_key: Option<String>,
    /// Instances to follow from the start.
    pub follow: Vec<String>,
    pub sync_every: std::time::Duration,
    /// Directory of plugins; `off` hides it.
    pub plugins: Option<String>,
    /// Allow reading addresses inside the local network. Off, so nobody can use the
    /// instance to look around in it.
    pub allow_private: bool,
    pub geocoder_url: String,
    /// API of MusicBrainz or a mirror; `off` asks nobody.
    pub musicbrainz_url: Option<String>,
    /// API of ListenBrainz; `off` asks nobody.
    pub listenbrainz_url: Option<String>,
    /// API of Last.fm; `off` asks nobody. It also takes a key: a starting value, the app keeps it.
    pub lastfm_url: Option<String>,
    pub lastfm_key: Option<String>,
    /// Knows which clubs, theatres and museums are around (Overpass API); `off` asks nobody.
    pub places_url: Option<String>,
    /// Address of a Wikipedia; `off` asks none.
    pub wikipedia_url: Option<String>,
    /// Tells name and description of a profile at SoundCloud (oEmbed); `off` asks nobody.
    pub soundcloud_url: Option<String>,
    /// Starting values for the web search: address of a SearXNG, or a key for Brave.
    pub search_url: Option<String>,
    pub brave_key: Option<String>,
    pub home: Option<(f64, f64)>,
    pub radius_km: Option<f64>,
    pub smtp_url: Option<String>,
    pub imap_url: Option<String>,
    pub mail_from: Option<String>,
    pub invite_to: Option<String>,
}

fn var(name: &str) -> Option<String> {
    std::env::var(format!("HAPPENINGS_{name}"))
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn parsed<T: std::str::FromStr>(name: &str) -> anyhow::Result<Option<T>>
where
    T::Err: std::fmt::Display,
{
    var(name)
        .map(|v| {
            v.parse()
                .map_err(|e| anyhow::anyhow!("HAPPENINGS_{name}={v}: {e}"))
        })
        .transpose()
}

fn list(name: &str) -> Vec<String> {
    var(name)
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

fn flag(name: &str) -> bool {
    var(name).is_some_and(|v| matches!(v.as_str(), "1" | "true" | "yes" | "on"))
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let listen: SocketAddr = parsed("LISTEN")?.unwrap_or(([0, 0, 0, 0], PORT).into());
        Ok(Config {
            public_url: var("PUBLIC_URL")
                .unwrap_or_else(|| format!("http://localhost:{}", listen.port()))
                .trim_end_matches('/')
                .to_owned(),
            listen,
            backup_dir: var("BACKUP_DIR").map(Into::into),
            data_dir: var("DATA_DIR").unwrap_or_else(|| "./data".into()).into(),
            venues_dir: var("VENUES_DIR")
                .unwrap_or_else(|| "./config/venues".into())
                .into(),
            tz: parsed("TZ")?.unwrap_or(chrono_tz::Europe::Berlin),
            admin_token: var("ADMIN_TOKEN"),
            signup: parsed("SIGNUP")?.unwrap_or_default(),
            demo: flag("DEMO") || !list("DEMO_VENUES").is_empty(),
            demo_venues: list("DEMO_VENUES"),
            share: flag("SHARE"),
            fediverse: flag("FEDIVERSE"),
            contact: var("CONTACT"),
            name: var("NAME"),
            index: var("INDEX"),
            index_open: flag("INDEX_OPEN"),
            llm_url: var("LLM_URL"),
            llm_model: var("LLM_MODEL"),
            llm_key: var("LLM_KEY"),
            llm_vision: var("LLM_VISION_MODEL"),
            llm_daily: parsed("LLM_DAILY_LIMIT")?.unwrap_or(300),
            llm_weekly: parsed("LLM_WEEKLY_LIMIT")?,
            llm_window: parsed("LLM_WINDOW")?.unwrap_or(16_000),
            llm_parallel: parsed("LLM_PARALLEL")?.unwrap_or(1),
            embedding_model: var("EMBEDDING_MODEL"),
            embedding_url: var("EMBEDDING_URL"),
            embedding_key: var("EMBEDDING_KEY"),
            agent_key: var("AGENT_KEY"),
            follow: list("FOLLOW"),
            sync_every: std::time::Duration::from_secs(
                60 * parsed::<u64>("SYNC_MINUTES")?.unwrap_or(30).max(1),
            ),
            plugins: Some(var("PLUGINS").unwrap_or_else(|| PLUGINS.into())).filter(|p| p != "off"),
            allow_private: flag("ALLOW_PRIVATE_ADDRESSES"),
            geocoder_url: var("GEOCODER_URL")
                .unwrap_or_else(|| "https://nominatim.openstreetmap.org/search".into()),
            musicbrainz_url: Some(
                var("MUSICBRAINZ_URL").unwrap_or_else(|| "https://musicbrainz.org/ws/2".into()),
            )
            .filter(|u| u != "off"),
            listenbrainz_url: Some(
                var("LISTENBRAINZ_URL").unwrap_or_else(|| "https://api.listenbrainz.org".into()),
            )
            .filter(|u| u != "off"),
            lastfm_url: Some(
                var("LASTFM_URL").unwrap_or_else(|| "https://ws.audioscrobbler.com/2.0/".into()),
            )
            .filter(|u| u != "off"),
            lastfm_key: var("LASTFM_KEY"),
            places_url: Some(
                var("PLACES_URL")
                    .unwrap_or_else(|| "https://overpass-api.de/api/interpreter".into()),
            )
            .filter(|u| u != "off"),
            wikipedia_url: Some(
                var("WIKIPEDIA_URL").unwrap_or_else(|| "https://de.wikipedia.org".into()),
            )
            .filter(|u| u != "off"),
            soundcloud_url: Some(
                var("SOUNDCLOUD_URL").unwrap_or_else(|| "https://soundcloud.com/oembed".into()),
            )
            .filter(|u| u != "off"),
            search_url: var("SEARCH_URL"),
            brave_key: var("BRAVE_KEY"),
            home: parsed("HOME_LAT")?.zip(parsed("HOME_LON")?),
            radius_km: parsed("RADIUS_KM")?,
            smtp_url: var("SMTP_URL"),
            imap_url: var("IMAP_URL"),
            mail_from: var("MAIL_FROM"),
            invite_to: var("INVITE_TO"),
        })
    }

    #[cfg(test)]
    pub fn for_tests() -> Self {
        Config {
            listen: ([127, 0, 0, 1], 0).into(),
            public_url: "http://happenings.test".into(),
            data_dir: ".".into(),
            backup_dir: None,
            venues_dir: "/nonexistent".into(),
            tz: chrono_tz::Europe::Berlin,
            admin_token: None,
            signup: Signup::Closed,
            demo: false,
            demo_venues: Vec::new(),
            share: false,
            fediverse: false,
            contact: None,
            name: None,
            index: None,
            index_open: false,
            llm_url: None,
            llm_model: None,
            llm_key: None,
            llm_vision: None,
            llm_daily: 100,
            llm_weekly: None,
            llm_window: 16_000,
            llm_parallel: 1,
            embedding_model: None,
            embedding_url: None,
            embedding_key: None,
            agent_key: None,
            follow: Vec::new(),
            sync_every: std::time::Duration::from_secs(1800),
            plugins: None,
            allow_private: true,
            geocoder_url: "http://127.0.0.1:9/".into(),
            musicbrainz_url: None,
            listenbrainz_url: None,
            lastfm_url: None,
            lastfm_key: None,
            places_url: None,
            wikipedia_url: None,
            soundcloud_url: None,
            search_url: None,
            brave_key: None,
            home: None,
            radius_km: None,
            smtp_url: None,
            imap_url: None,
            mail_from: None,
            invite_to: None,
        }
    }
}

/// `config/venues/<id>.toml`, see open-ground.toml.example.
#[derive(Debug, Deserialize)]
struct VenueFile {
    venue: VenueInfo,
    #[serde(default, rename = "channel")]
    channels: Vec<ChannelInfo>,
}

#[derive(Debug, Deserialize)]
struct VenueInfo {
    name: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    address: String,
    lat: Option<f64>,
    lon: Option<f64>,
    url: Option<String>,
    look: Option<Look>,
}

#[derive(Debug, Deserialize)]
struct Look {
    paper: String,
    ink: String,
    #[serde(default)]
    face: happenings_core::look::Face,
}

#[derive(Debug, Deserialize)]
struct ChannelInfo {
    url: Option<String>,
    interval: Option<String>,
    #[serde(default = "yes")]
    enabled: bool,
    /// `ical`, `jsonld` or nothing: found out automatically. Others need a later phase.
    extractor: Option<String>,
}

fn yes() -> bool {
    true
}

/// `12h` or `3d`.
fn hours(s: &str) -> Option<i64> {
    let (number, unit) = s.trim().split_at_checked(s.trim().len().checked_sub(1)?)?;
    let n: i64 = number.parse().ok().filter(|n| *n > 0)?;
    match unit {
        "h" => Some(n),
        "d" => Some(n * 24),
        _ => None,
    }
}

/// Files are the source of truth for the venues they describe and are read at every start.
pub async fn load_venues(app: &App) -> anyhow::Result<()> {
    let Ok(dir) = std::fs::read_dir(&app.config.venues_dir) else {
        return Ok(());
    };
    for path in dir.flatten().map(|e| e.path()) {
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let name = path.display();
        let text = std::fs::read_to_string(&path).with_context(|| format!("{name}"))?;
        let file: VenueFile = toml::from_str(&text).with_context(|| format!("{name}"))?;
        let id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(crate::pages::slug)
            .unwrap_or_default();
        let v = file.venue;
        app.store
            .save_venue(&Venue {
                id: id.clone(),
                name: v.name,
                address: v.address,
                city: v.city,
                lat: v.lat,
                lon: v.lon,
                url: v.url,
                ..Venue::default()
            })
            .await?;
        if let Some(l) = v.look.filter(|l| {
            happenings_core::look::is_colour(&l.paper) && happenings_core::look::is_colour(&l.ink)
        }) {
            app.store
                .set_look(&id, Some((&l.paper, &l.ink, l.face.as_str())))
                .await?;
        }
        for c in file.channels {
            let (Some(url), true) = (c.url, c.enabled) else {
                continue;
            };
            if let Some(other) = c
                .extractor
                .filter(|e| !matches!(e.as_str(), "ical" | "jsonld" | "recipe"))
            {
                tracing::warn!("{name}: extractor {other} is not built yet, channel skipped");
                continue;
            }
            let every = match c.interval.as_deref() {
                None => 72,
                Some(i) => {
                    hours(i).with_context(|| format!("{name}: interval {i}, expected 12h or 3d"))?
                }
            };
            app.store.add_channel(&id, &url, "web", every).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals() {
        assert_eq!(hours("3d"), Some(72));
        assert_eq!(hours("12h"), Some(12));
        assert_eq!(hours("0h"), None);
        assert_eq!(hours("ü"), None);
    }

    #[test]
    fn the_example_file_is_valid() {
        let text = include_str!("../../../config/venues/open-ground.toml.example");
        let file: VenueFile = toml::from_str(text).unwrap();
        assert_eq!(file.venue.name, "Open Ground");
    }
}
