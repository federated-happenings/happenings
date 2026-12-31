//! Searching the web (ADR 0034), for whoever needs it: artists' profiles, new venues.
//!
//! A search engine is somebody's service, so admins choose one: SearXNG on a machine of their
//! own, or Brave with a key. Without one there is still Wikipedia, which asks for nothing. Hits
//! are only addresses to look at. What counts is what the pages say when we open them.

use crate::reader::ReadError;
use crate::App;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::Instant;
use url::Url;

pub const BRAVE: &str = "https://api.search.brave.com/res/v1/web/search";
/// SearXNG asks several others and waits for them.
const PATIENCE: Duration = Duration::from_secs(20);
const HITS: usize = 10;
/// Seconds we wait if a service asks us to come back later.
const LONGEST: u64 = 120;
/// Where the instance keeps what was set in the app: a [`Setup`], or `off`.
const SETUP: &str = "search";
const OFF: &str = "off";
/// Until when the engine is left alone: a [`Rest`].
const REST: &str = "search_rest";
/// The longest rest, in minutes.
const LONG_REST: i64 = 12 * 60;
/// Everybody knows her. An engine that finds nothing about her finds nothing at all.
pub const KNOWN: &str = "Pina Bausch Tanztheater";
/// When we last asked. The engines behind SearXNG take many questions in a row for an attack.
static LAST: Mutex<Option<Instant>> = Mutex::const_new(None);

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub title: String,
    pub url: Url,
    pub snippet: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Searxng,
    Brave,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Setup {
    pub kind: Kind,
    pub url: String,
    pub key: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    #[error("Es ist kein Suchdienst eingetragen")]
    Missing,
    #[error("Der Suchdienst antwortet nicht")]
    Unreachable,
    #[error("Der Suchdienst gibt keine Daten heraus. Bei SearXNG muss in der settings.yml unter search, formats auch json stehen")]
    NoJson,
    #[error("Der Suchdienst lehnt den Schlüssel ab")]
    Key,
    #[error("Der Suchdienst hat gerade genug von uns")]
    Busy,
    #[error("Die Suchmaschinen hinter SearXNG sperren uns gerade")]
    Blocked,
    #[error("Der Suchdienst meldet einen Fehler (Status {0})")]
    Status(u16),
    #[error("{0}")]
    Internal(String),
}

type Result<T, E = SearchError> = std::result::Result<T, E>;

/// What the `.env` says. An address of one's own wins over a key.
fn from_config(app: &App) -> Option<Setup> {
    let searxng = app.config.search_url.clone().map(|url| Setup {
        kind: Kind::Searxng,
        url,
        key: None,
    });
    searxng.or_else(|| {
        Some(Setup {
            kind: Kind::Brave,
            url: BRAVE.into(),
            key: Some(app.config.brave_key.clone()?),
        })
    })
}

pub async fn setup(app: &App) -> anyhow::Result<Option<Setup>> {
    Ok(match app.store.instance(SETUP).await?.as_deref() {
        None | Some("") => from_config(app),
        Some(OFF) => None,
        Some(json) => Some(serde_json::from_str(json)?),
    })
}

/// `None`: no engine at all, whatever the `.env` says.
pub async fn choose(app: &App, setup: Option<Setup>) -> anyhow::Result<()> {
    let value = match setup {
        Some(s) => serde_json::to_string(&s)?,
        None => OFF.into(),
    };
    app.store.set_instance(SETUP, &value).await?;
    app.store.set_instance(REST, "").await?;
    Ok(())
}

/// Is there an engine to ask?
pub async fn ready(app: &App) -> bool {
    matches!(setup(app).await, Ok(Some(_)))
}

#[derive(Serialize, Deserialize)]
struct Rest {
    until: DateTime<Utc>,
    minutes: i64,
}

async fn rest(app: &App) -> anyhow::Result<Option<Rest>> {
    let kept = app.store.instance(REST).await?;
    Ok(kept.and_then(|json| serde_json::from_str(&json).ok()))
}

/// Until when nobody should ask, because the engine has had enough of us.
pub async fn resting(app: &App) -> anyhow::Result<Option<DateTime<Utc>>> {
    let until = rest(app).await?.map(|r| r.until);
    Ok(until.filter(|t| *t > Utc::now()))
}

/// First for half an hour, then for longer.
async fn leave_alone(app: &App, why: &SearchError) -> anyhow::Result<()> {
    let minutes = rest(app).await?.map_or(30, |r| r.minutes * 2);
    let minutes = minutes.min(LONG_REST);
    tracing::warn!("web search: {why}, next try in {minutes} min");
    let until = Utc::now() + chrono::Duration::minutes(minutes);
    let json = serde_json::to_string(&Rest { until, minutes })?;
    app.store.set_instance(REST, &json).await?;
    Ok(())
}

/// Asks the search engine, slowly, and not at all while it has had enough of us. At most ten
/// hits, the best first. Nothing found means that there is nothing, not that nobody looked.
pub async fn web(app: &App, query: &str) -> Result<Vec<Hit>> {
    let internal = |e: anyhow::Error| SearchError::Internal(format!("{e:#}"));
    if resting(app).await.map_err(internal)?.is_some() {
        return Err(SearchError::Blocked);
    }
    let setup = setup(app).await.map_err(internal)?;
    let gap = match setup.map(|s| s.kind) {
        _ if cfg!(test) => Duration::ZERO,
        Some(Kind::Searxng) => Duration::from_secs(60),
        _ => Duration::from_millis(1100),
    };
    let mut last = LAST.lock().await;
    if let Some(t) = *last {
        tokio::time::sleep_until(t + gap).await;
    }
    let found = match ask(app, query).await {
        // Silent engines and an unknown name look the same. One question tells them apart.
        Ok((hits, true)) if hits.is_empty() => match ask(app, KNOWN).await {
            Ok((known, _)) if known.is_empty() => Err(SearchError::Blocked),
            Ok(_) => Ok(hits),
            Err(e) => Err(e),
        },
        Ok((hits, _)) => Ok(hits),
        Err(e) => Err(e),
    };
    *last = Some(Instant::now());
    match &found {
        Ok(_) => app
            .store
            .set_instance(REST, "")
            .await
            .map_err(|e| internal(e.into()))?,
        Err(e) => leave_alone(app, e).await.map_err(internal)?,
    }
    found
}

/// Asks once, now. Also says whether some engine behind it did not answer.
pub async fn ask(app: &App, query: &str) -> Result<(Vec<Hit>, bool)> {
    let internal = |e: anyhow::Error| SearchError::Internal(format!("{e:#}"));
    let setup = setup(app).await.map_err(internal)?;
    let setup = setup.ok_or(SearchError::Missing)?;
    // Like a model, an engine may be in the local network. Only admins can set its address.
    let http = reqwest::Client::builder()
        .timeout(PATIENCE)
        // The key is for this address only.
        .redirect(match setup.key {
            Some(_) => reqwest::redirect::Policy::none(),
            None => reqwest::redirect::Policy::default(),
        })
        .build()
        .map_err(|e| SearchError::Internal(e.to_string()))?;
    let request = match setup.kind {
        Kind::Searxng => {
            let url = format!("{}/search", setup.url.trim_end_matches('/'));
            http.get(url)
                .query(&[("q", query), ("format", "json"), ("language", "de")])
        }
        Kind::Brave => http
            .get(&setup.url)
            .query(&[("q", query), ("count", "10"), ("country", "DE")])
            .header("accept", "application/json")
            .header("x-subscription-token", setup.key.unwrap_or_default()),
    };
    let answer = request.send().await.map_err(|_| SearchError::Unreachable)?;
    match (answer.status().as_u16(), setup.kind) {
        (200, _) => {}
        (403, Kind::Searxng) => return Err(SearchError::NoJson),
        (401 | 403 | 422, Kind::Brave) => return Err(SearchError::Key),
        (429, _) => return Err(SearchError::Busy),
        (status, _) => return Err(SearchError::Status(status)),
    }
    let answer: Value = answer.json().await.map_err(|_| SearchError::NoJson)?;
    Ok(match setup.kind {
        Kind::Searxng => {
            let silent = answer["unresponsive_engines"].as_array();
            let silent = silent.is_some_and(|s| !s.is_empty());
            (hits(&answer["results"], "content"), silent)
        }
        Kind::Brave => (hits(&answer["web"]["results"], "description"), false),
    })
}

fn hits(list: &Value, snippet: &str) -> Vec<Hit> {
    let text = |v: &Value, max: usize| -> String {
        let s = v.as_str().unwrap_or_default();
        s.chars().take(max).collect()
    };
    let hit = |v: &Value| {
        Some(Hit {
            title: text(&v["title"], 200),
            url: Url::parse(v["url"].as_str()?)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))?,
            snippet: text(&v[snippet], 500),
        })
    };
    let all = list.as_array().map(Vec::as_slice).unwrap_or_default();
    all.iter().filter_map(hit).take(HITS).collect()
}

/// The address of somebody's profile at SoundCloud, also from the address of one of their tracks.
pub fn at_soundcloud(url: &Url) -> Option<Url> {
    const OTHERS: [&str; 10] = [
        "discover", "search", "tags", "charts", "stream", "you", "pages", "upload", "jobs",
        "oembed",
    ];
    let host = url.host_str()?;
    if !["soundcloud.com", "www.soundcloud.com", "m.soundcloud.com"].contains(&host) {
        return None;
    }
    let who = url.path_segments()?.next()?;
    if who.is_empty() || who.contains('.') || OTHERS.contains(&who) {
        return None;
    }
    Url::parse(&format!("https://soundcloud.com/{who}")).ok()
}

/// Name and description of a profile at SoundCloud, as HTML, from the address SoundCloud has for
/// programs. The profile itself is empty without a browser.
pub async fn soundcloud(app: &App, profile: &Url) -> Result<String, ReadError> {
    let base = app.config.soundcloud_url.as_deref();
    let mut url = Url::parse(base.ok_or(ReadError::Address)?).map_err(|_| ReadError::Address)?;
    url.query_pairs_mut()
        .extend_pairs([("format", "json"), ("url", profile.as_str())]);
    let answer = patiently(app, url).await?;
    let text = |key: &str| answer[key].as_str().unwrap_or_default().to_owned();
    let plain = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('"', "&quot;")
    };
    let about = text("description");
    let links = about.split_whitespace().filter(|w| w.starts_with("http"));
    let links: String = links
        .map(|l| format!("<a href=\"{}\">Link</a> ", plain(l)))
        .collect();
    let lines: String = about
        .lines()
        .map(|l| format!("<p>{}</p>", plain(l)))
        .collect();
    Ok(format!("<h1>{}</h1>{lines}{links}", plain(&text("title"))))
}

/// Wikipedia says how long to wait when it has had enough, and we do.
async fn patiently(app: &App, url: Url) -> Result<Value, ReadError> {
    let unclear = |_| ReadError::Unreachable("unverständliche Antwort".into());
    let mut tries = 0;
    loop {
        let answer = app.reader.http().get(url.clone()).send().await;
        let answer = answer.map_err(|_| ReadError::Unreachable("keine Verbindung".into()))?;
        let status = answer.status();
        if status.is_success() {
            return answer.json().await.map_err(unclear);
        }
        let wished = answer.headers().get("retry-after");
        let wished: Option<u64> = wished.and_then(|v| v.to_str().ok()?.parse().ok());
        match (status.as_u16(), wished) {
            (429 | 503, Some(wait)) if tries < 2 && wait <= LONGEST => {
                tries += 1;
                tokio::time::sleep(Duration::from_secs(wait + 1)).await;
            }
            (status, _) => return Err(ReadError::Status(status)),
        }
    }
}

/// Articles about somebody or something of this name. Lists of namesakes are left out.
pub async fn wikipedia(app: &App, name: &str) -> Result<Vec<Hit>, ReadError> {
    let Some(base) = &app.config.wikipedia_url else {
        return Ok(Vec::new());
    };
    let search = format!("intitle:\"{}\"", name.replace(['"', '\\'], " "));
    let mut url = Url::parse(&format!("{}/w/api.php", base.trim_end_matches('/')))
        .map_err(|_| ReadError::Address)?;
    url.query_pairs_mut().extend_pairs([
        ("action", "query"),
        ("format", "json"),
        ("formatversion", "2"),
        ("generator", "search"),
        ("gsrsearch", search.as_str()),
        ("gsrlimit", "3"),
        ("prop", "info|pageprops"),
        ("inprop", "url"),
        ("ppprop", "disambiguation"),
    ]);
    let answer = patiently(app, url).await?;
    let mut pages = answer["query"]["pages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    pages.retain(|p| p["pageprops"]["disambiguation"].is_null());
    pages.sort_by_key(|p| p["index"].as_i64());
    let hit = |p: &Value| {
        Some(Hit {
            title: p["title"].as_str()?.to_owned(),
            url: Url::parse(p["fullurl"].as_str()?).ok()?,
            snippet: String::new(),
        })
    };
    Ok(pages.iter().filter_map(hit).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_that_can_be_opened_are_hits() {
        let list = serde_json::json!([
            {"title": "Ina", "url": "https://ina.example/", "content": "Glas"},
            {"title": "Böse", "url": "javascript:alert(1)"},
            {"title": "Ohne"}
        ]);
        let found = hits(&list, "content");
        assert_eq!(found.len(), 1);
        assert_eq!((&*found[0].title, &*found[0].snippet), ("Ina", "Glas"));
        assert!(hits(&Value::Null, "content").is_empty());
    }
}
