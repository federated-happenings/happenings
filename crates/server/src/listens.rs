//! Whom somebody listens to, from ListenBrainz and Last.fm. They only tell us their name there:
//! what they hear is public at these services. We ask for their top artists once a week and keep
//! them here. Last.fm wants a key, one for the whole instance.

use crate::App;
use chrono::{DateTime, Duration, Utc};
use happenings_network::is_mbid;
use happenings_store::{Artist, Heard, Result, TasteSource};
use reqwest::RequestBuilder;
use serde_json::Value;
use std::collections::HashMap;
use url::Url;

/// So many artists say enough about a taste.
const MOST: usize = 100;
const AGAIN_DAYS: i64 = 7;
const RETRY_HOURS: i64 = 6;
/// Where the instance keeps the key for Last.fm: the key, or `off`.
const KEY: &str = "lastfm_key";
const OFF: &str = "off";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    ListenBrainz,
    LastFm,
}

impl Service {
    pub const ALL: [Service; 2] = [Service::ListenBrainz, Service::LastFm];

    /// As in the database and in forms.
    pub fn id(self) -> &'static str {
        match self {
            Service::ListenBrainz => "listenbrainz",
            Service::LastFm => "lastfm",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Service::ListenBrainz => "ListenBrainz",
            Service::LastFm => "Last.fm",
        }
    }

    pub fn of(id: &str) -> Option<Service> {
        Service::ALL.into_iter().find(|s| s.id() == id)
    }

    /// A year says more about today than all of it. New accounts only have the second.
    fn ranges(self) -> [&'static str; 2] {
        match self {
            Service::ListenBrainz => ["year", "all_time"],
            Service::LastFm => ["12month", "overall"],
        }
    }
}

/// What it takes to ask a service.
struct Access {
    service: Service,
    api: Url,
    key: String,
}

/// The key for Last.fm: what was set in the app, else what the `.env` says.
pub async fn key(app: &App) -> Result<Option<String>> {
    Ok(match app.store.instance(KEY).await?.as_deref() {
        None => app.config.lastfm_key.clone(),
        Some(OFF) => None,
        Some(key) => Some(key.to_owned()),
    })
}

/// `None`: Last.fm is not asked, whatever the `.env` says.
pub async fn set_key(app: &App, key: Option<&str>) -> Result<()> {
    app.store.set_instance(KEY, key.unwrap_or(OFF)).await
}

async fn access(app: &App, service: Service) -> Result<Option<Access>> {
    let (api, key) = match service {
        Service::ListenBrainz => (&app.config.listenbrainz_url, Some(String::new())),
        Service::LastFm => (&app.config.lastfm_url, key(app).await?),
    };
    let api = api.as_ref().and_then(|a| Url::parse(a).ok());
    Ok(api.zip(key).map(|(api, key)| Access { service, api, key }))
}

/// Can people name an account there?
pub async fn asks(app: &App, service: Service) -> Result<bool> {
    Ok(access(app, service).await?.is_some())
}

fn request(app: &App, to: &Access, account: &str, range: &str) -> Option<RequestBuilder> {
    let http = app.reader.http();
    let most = MOST.to_string();
    Some(match to.service {
        Service::ListenBrainz => {
            let mut url = to.api.clone();
            url.path_segments_mut()
                .ok()?
                .pop_if_empty()
                .extend(["1", "stats", "user", account, "artists"]);
            http.get(url).query(&[("range", range), ("count", &most)])
        }
        Service::LastFm => http.get(to.api.clone()).query(&[
            ("method", "user.gettopartists"),
            ("format", "json"),
            ("user", account),
            ("period", range),
            ("limit", &most),
            ("api_key", &to.key),
        ]),
    })
}

#[derive(Debug, PartialEq)]
enum Answer {
    Top(Vec<Heard>),
    /// Nobody has this name there.
    Unknown,
    /// They do not show others what they hear.
    Hidden,
    /// Our key is wrong.
    Key,
    Nonsense,
}

fn heard(place: usize, name: &Value, mbid: &Value, listens: &Value) -> Option<Heard> {
    let name = name.as_str()?.trim();
    // Last.fm writes numbers as text.
    let number = listens.as_i64();
    let number = number.or_else(|| listens.as_str()?.parse().ok());
    (!name.is_empty()).then(|| Heard {
        place: place as i64,
        name: name.chars().take(200).collect(),
        mbid: mbid.as_str().filter(|m| is_mbid(m)).map(str::to_owned),
        listens: number.unwrap_or(0),
    })
}

fn understand(service: Service, account: &str, status: u16, body: &Value) -> Answer {
    let (all, [name, mbid, listens]) = match service {
        Service::ListenBrainz => match status {
            204 => return Answer::Top(Vec::new()),
            404 => return Answer::Unknown,
            200 => (
                &body["payload"]["artists"],
                ["artist_name", "artist_mbid", "listen_count"],
            ),
            _ => return Answer::Nonsense,
        },
        // It has numbers of its own for errors, whatever the status.
        Service::LastFm => match body["error"].as_i64() {
            Some(6) => return Answer::Unknown,
            Some(17) => return Answer::Hidden,
            Some(10 | 26) => return Answer::Key,
            Some(_) => return Answer::Nonsense,
            None => {
                let top = &body["topartists"];
                // It is said to mix up people now and then.
                let whose = top["@attr"]["user"].as_str();
                if whose.is_some_and(|w| w.to_lowercase() != account.to_lowercase()) {
                    return Answer::Nonsense;
                }
                (&top["artist"], ["name", "mbid", "playcount"])
            }
        },
    };
    let all = match all {
        Value::Array(all) => all.as_slice(),
        // Made from XML, a list of one may be no list.
        one @ Value::Object(_) => std::slice::from_ref(one),
        _ => return Answer::Nonsense,
    };
    let named = all.iter().take(MOST).enumerate();
    let named = named.filter_map(|(i, a)| heard(i, &a[name], &a[mbid], &a[listens]));
    Answer::Top(named.collect())
}

/// `Err` is a sentence for the person.
async fn ask(app: &App, to: &Access, account: &str) -> std::result::Result<Vec<Heard>, String> {
    let name = to.service.name();
    let away = || format!("{name} antwortet gerade nicht. Wir versuchen es später noch mal.");
    let failed = |e: reqwest::Error| {
        // Without the address: the key is in it.
        tracing::warn!("{name}: {}", e.without_url());
        away()
    };
    for range in to.service.ranges() {
        let request = request(app, to, account, range).ok_or_else(away)?;
        let response = request.send().await.map_err(failed)?;
        let status = response.status().as_u16();
        let body = response.bytes().await.map_err(failed)?;
        let body = serde_json::from_slice(&body).unwrap_or_default();
        match understand(to.service, account, status, &body) {
            Answer::Top(all) if all.is_empty() => continue,
            Answer::Top(all) => return Ok(all),
            Answer::Unknown => return Err(format!("„{account}“ kennt {name} nicht.")),
            Answer::Hidden => {
                return Err(format!(
                    "Was du hörst, ist bei {name} nicht öffentlich. Das kannst du dort in den Einstellungen zur Privatsphäre ändern."
                ))
            }
            Answer::Key => {
                tracing::warn!("{name} does not accept our key");
                return Err(format!(
                    "{name} lehnt den Schlüssel dieser Instanz ab. Wer sie betreibt, kann ihn ändern."
                ));
            }
            Answer::Nonsense => {
                tracing::warn!("{name}: status {status}, error {}", body["error"]);
                return Err(away());
            }
        }
    }
    Err(format!(
        "{name} hat noch keine Auswertung für dich. Wir schauen später wieder nach."
    ))
}

pub async fn read(app: &App, source: &TasteSource) -> Result<()> {
    let Some(service) = Service::of(&source.plugin) else {
        return Ok(());
    };
    let Some(to) = access(app, service).await? else {
        return Ok(());
    };
    let now = Utc::now();
    match ask(app, &to, &source.account).await {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn last_fm_is_understood() {
        let read = |v: Value| understand(Service::LastFm, "Lena", 200, &v);
        let ada = json!({"name": "Ada", "mbid": "", "playcount": "90", "@attr": {"rank": "1"}});
        let of =
            |who: &str, all: Value| json!({"topartists": {"artist": all, "@attr": {"user": who}}});
        let top = Answer::Top(vec![Heard {
            place: 0,
            name: "Ada".into(),
            mbid: None,
            listens: 90,
        }]);
        assert_eq!(read(of("lena", json!([ada]))), top);
        assert_eq!(read(of("lena", ada.clone())), top);
        assert_eq!(read(of("lena", json!([]))), Answer::Top(Vec::new()));
        assert_eq!(read(of("otto", json!([ada]))), Answer::Nonsense);
        for (error, means) in [
            (6, Answer::Unknown),
            (17, Answer::Hidden),
            (10, Answer::Key),
            (29, Answer::Nonsense),
        ] {
            assert_eq!(read(json!({"error": error, "message": "x"})), means);
        }
        assert_eq!(read(Value::Null), Answer::Nonsense);
    }
}
