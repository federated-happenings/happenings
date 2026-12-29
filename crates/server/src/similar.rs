//! Events that are alike, by what a language model makes of their texts (ADR 0046).
//!
//! Such an embedding model turns a text into numbers, and similar texts into similar ones. It
//! only sees texts of public events. Who answered what stays here, and so does the comparing:
//! `core/src/similar.rs` does it, behind the scenes, and pages only look up what came out.

use crate::taste::Genres;
use crate::{labels, App};
use chrono::{DateTime, Utc};
use happenings_core::similar::{alike, centered, programmes_alike, LEAST};
use happenings_core::SchemaType;
use happenings_store::EventRow;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// Texts in one question.
const BATCH: usize = 16;
/// Characters of a description. The first sentences say what it is, and small models read no more.
const TEXT: usize = 2000;
/// Characters of a text that was too long for the model.
const SHORT: usize = 500;
/// So many different texts are compared, each with each. More would take a small machine too long.
const MOST: usize = 3000;
/// A model at home may have to load first.
const PATIENCE: Duration = Duration::from_secs(120);
/// After so many texts in a row that it does not take, it is the model and not the texts.
const TRIES: usize = 3;
/// Numbers in a vector, at most. The biggest models today give 4096.
const LONGEST: usize = 8192;
/// Where the instance keeps what was set in the app: a [`Setup`], or `off`.
const SETUP: &str = "embedding";
const OFF: &str = "off";

#[derive(Clone, Serialize, Deserialize)]
pub struct Setup {
    /// Address of the API, usually ending in `/v1`. `None`: where the language model is.
    pub url: Option<String>,
    pub model: String,
    pub key: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SimilarError {
    #[error("Ohne Sprachmodell braucht es eine eigene Adresse")]
    NoAddress,
    #[error("Das Modell antwortet nicht")]
    Unreachable,
    #[error("Der Dienst lehnt den Schlüssel ab")]
    Key,
    #[error("Der Dienst kennt dieses Modell nicht, oder es kann keine Texte vergleichen")]
    Unknown,
    #[error("Der Dienst meldet einen Fehler (Status {0})")]
    Status(u16),
    #[error("Das Modell gibt keine brauchbaren Zahlen zurück")]
    Unclear,
    #[error("{0}")]
    Internal(#[from] anyhow::Error),
}

impl SimilarError {
    /// Another text might go through.
    fn about_the_text(&self) -> bool {
        matches!(self, SimilarError::Status(400 | 413 | 422 | 500))
    }
}

type Result<T, E = SimilarError> = std::result::Result<T, E>;

/// Which events are alike, ready to look up.
#[derive(Default)]
pub struct Alike {
    /// The number of its text, by event. Evenings of a series share one.
    texts: HashMap<i64, usize>,
    /// By text, see [`alike`].
    near: Vec<Vec<(usize, f64)>>,
    /// Hashes of all texts in order, to see whether anything has changed.
    from: Vec<String>,
    /// The texts of each venue.
    programmes: BTreeMap<String, Vec<usize>>,
    /// Venues with a similar programme, by the id of the venue.
    venues: HashMap<String, Vec<(String, f64)>>,
}

impl Alike {
    pub fn text(&self, event: i64) -> Option<usize> {
        self.texts.get(&event).copied()
    }

    /// The text itself and those alike, with how much they are.
    pub fn around(&self, text: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        std::iter::once((text, 1.0)).chain(self.near[text].iter().copied())
    }

    /// Venues whose programme is like that of this one, with how much it is.
    pub fn venues(&self, id: &str) -> &[(String, f64)] {
        self.venues.get(id).map(Vec::as_slice).unwrap_or_default()
    }
}

/// What goes on behind the scenes, for the whole instance.
#[derive(Default)]
pub struct Desk {
    alike: RwLock<Arc<Alike>>,
    /// Why the last round did not get through.
    trouble: RwLock<Option<String>>,
    /// Hashes of texts the model does not take. A new start tries them again.
    refused: RwLock<HashSet<String>>,
    /// Only one round at a time.
    round: tokio::sync::Mutex<()>,
}

impl Desk {
    pub fn alike(&self) -> Arc<Alike> {
        self.alike.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_alike(&self, a: Alike) {
        *self.alike.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(a);
    }

    pub fn trouble(&self) -> Option<String> {
        let trouble = self.trouble.read().unwrap_or_else(|e| e.into_inner());
        trouble.clone()
    }

    fn set_trouble(&self, t: Option<String>) {
        *self.trouble.write().unwrap_or_else(|e| e.into_inner()) = t;
    }
}

impl Desk {
    fn refuse(&self, texts: Vec<String>) {
        let mut refused = self.refused.write().unwrap_or_else(|e| e.into_inner());
        refused.extend(texts);
    }

    fn refused(&self) -> HashSet<String> {
        let refused = self.refused.read().unwrap_or_else(|e| e.into_inner());
        refused.clone()
    }
}

/// How far it is, for the settings.
pub struct Status {
    pub events: usize,
    /// Different texts still missing until there is something to compare.
    pub missing: usize,
}

pub fn status(app: &App) -> Status {
    let alike = app.similar.alike();
    Status {
        events: alike.texts.len(),
        missing: LEAST.saturating_sub(alike.near.len()),
    }
}

pub async fn setup(app: &App) -> anyhow::Result<Option<Setup>> {
    Ok(match app.store.instance(SETUP).await?.as_deref() {
        None | Some("") => app.config.embedding_model.clone().map(|model| Setup {
            url: app.config.embedding_url.clone(),
            model,
            key: app.config.embedding_key.clone(),
        }),
        Some(OFF) => None,
        Some(json) => Some(serde_json::from_str(json)?),
    })
}

/// `None`: no model at all, whatever the `.env` says.
pub async fn choose(app: &App, setup: Option<Setup>) -> anyhow::Result<()> {
    let value = match setup {
        Some(s) => serde_json::to_string(&s)?,
        None => OFF.into(),
    };
    app.store.set_instance(SETUP, &value).await?;
    app.similar.set_trouble(None);
    Ok(())
}

/// A server and the name of its model.
struct Model {
    http: reqwest::Client,
    url: String,
    name: String,
    key: Option<String>,
}

impl Model {
    fn new(app: &App, setup: Setup) -> Result<Model> {
        let chat = app.model();
        let (url, key) = match (setup.url, chat) {
            (Some(url), _) => (url, setup.key),
            // Its key belongs to that server too.
            (None, Some(m)) => (m.address.clone(), setup.key.or_else(|| m.key.clone())),
            (None, None) => return Err(SimilarError::NoAddress),
        };
        // It may be in the local network. Only admins can set its address.
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(PATIENCE)
            // The key is for this address only.
            .redirect(match key {
                Some(_) => Policy::none(),
                None => Policy::default(),
            })
            .build()
            .map_err(anyhow::Error::from)?;
        Ok(Model {
            http,
            url: format!("{}/embeddings", url.trim_end_matches('/')),
            name: setup.model,
            key,
        })
    }

    /// One vector for each text, in their order.
    async fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
        let body = json!({"model": self.name, "input": texts, "encoding_format": "float"});
        let mut request = self.http.post(&self.url).json(&body);
        if let Some(key) = &self.key {
            request = request.bearer_auth(key);
        }
        let answer = request.send().await;
        let answer = answer.map_err(|_| SimilarError::Unreachable)?;
        match answer.status().as_u16() {
            200 => {}
            401 | 403 => return Err(SimilarError::Key),
            404 => return Err(SimilarError::Unknown),
            status => return Err(SimilarError::Status(status)),
        }
        let answer: Value = answer.json().await.map_err(|_| SimilarError::Unclear)?;
        vectors(&answer, texts.len()).ok_or(SimilarError::Unclear)
    }
}

fn vectors(answer: &Value, wanted: usize) -> Option<Vec<Vec<f32>>> {
    let data = answer["data"].as_array().filter(|d| d.len() == wanted)?;
    let mut found = vec![Vec::new(); wanted];
    for (i, one) in data.iter().enumerate() {
        let at = one["index"].as_u64().map_or(i, |n| n as usize);
        let numbers = one["embedding"].as_array()?.iter();
        let numbers: Option<Vec<f32>> = numbers.map(|x| Some(x.as_f64()? as f32)).collect();
        *found.get_mut(at)? = numbers?;
    }
    let length = found.first()?.len();
    let fine = |v: &Vec<f32>| v.len() == length && v.iter().all(|x| x.is_finite());
    ((1..=LONGEST).contains(&length) && found.iter().all(fine)).then_some(found)
}

/// Asks about three evenings and sees whether the right two are alike.
pub async fn check(app: &App) -> Result<Option<bool>> {
    let Some(setup) = setup(app).await? else {
        return Ok(None);
    };
    let three = [
        "Clubnacht mit Techno und House bis zum Morgen",
        "Rave im Keller, zwei DJs spielen elektronische Musik",
        "Vorlesestunde mit Bilderbüchern für Kinder ab vier Jahren",
    ];
    let v = Model::new(app, setup)?.embed(&three).await?;
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    let near = |a: usize, b: usize| {
        let lengths = (dot(&v[a], &v[a]) * dot(&v[b], &v[b])).sqrt();
        dot(&v[a], &v[b]) / lengths.max(1e-9)
    };
    Ok(Some(near(0, 1) > near(0, 2) && near(0, 1) > near(1, 2)))
}

/// What the model gets to read. The venue is left out: it is a reason of its own, and with it
/// everything at one place looks alike. So is the date.
fn text(e: &EventRow, genres: &[String]) -> String {
    let mut lines = vec![e.title.clone()];
    if e.kind() != SchemaType::Event {
        lines.push(labels::kind(e.kind()).into());
    }
    lines.push(genres.join(", "));
    let artists: Vec<_> = e.artists.iter().take(10).map(|a| a.name.as_str()).collect();
    lines.push(artists.join(", "));
    let words = e.description.as_deref().unwrap_or_default();
    lines.push(words.trim().chars().take(TEXT).collect());
    lines.retain(|l| !l.is_empty());
    lines.join("\n")
}

fn hash(model: &str, text: &str) -> String {
    let digest = Sha256::digest(format!("{model}\0{text}"));
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Has the model read what is new, and compares again if anything has changed.
pub async fn round(app: &App, now: DateTime<Utc>) -> Result<()> {
    let _one = app.similar.round.lock().await;
    let Some(setup) = setup(app).await? else {
        if !app.similar.alike().from.is_empty() {
            app.similar.set_alike(Alike::default());
        }
        let nothing = app.store.keep_embeddings(&HashSet::new()).await;
        return Ok(nothing.map_err(anyhow::Error::from)?);
    };
    let read = read(app, setup, now).await;
    // What was read before still counts if the model is away.
    app.similar
        .set_trouble(read.as_ref().err().map(|e| e.to_string()));
    read
}

async fn read(app: &App, setup: Setup, now: DateTime<Utc>) -> Result<()> {
    let events = app.store.comparable(now).await;
    let events = events.map_err(anyhow::Error::from)?;
    let genres = Genres::load(app).await.map_err(anyhow::Error::from)?;
    let mut of: HashMap<i64, String> = HashMap::new();
    let mut at: HashMap<i64, String> = HashMap::new();
    let mut texts: Vec<(String, String)> = Vec::new();
    let mut seen = HashSet::new();
    for e in &events {
        let text = text(e, &genres.of_event(e));
        let hash = hash(&setup.model, &text);
        if !seen.contains(&hash) {
            if texts.len() == MOST {
                continue;
            }
            seen.insert(hash.clone());
            texts.push((hash.clone(), text));
        }
        of.insert(e.id, hash);
        at.insert(e.id, e.venue_id.clone());
    }
    let mut known = app.store.embeddings().await.map_err(anyhow::Error::from)?;
    let new: Vec<_> = {
        let refused = app.similar.refused();
        let missing = |t: &&(String, String)| !known.contains_key(&t.0) && !refused.contains(&t.0);
        texts.iter().filter(missing).collect()
    };
    let mut failed = Ok(());
    if !new.is_empty() {
        let model = Model::new(app, setup)?;
        failed = ask(app, &model, &new, &mut known).await;
    }
    let tidied = app.store.keep_embeddings(&seen).await;
    tidied.map_err(anyhow::Error::from)?;
    known.retain(|hash, _| seen.contains(hash));
    compare(app, of, at, known).await?;
    failed
}

/// Saves after every batch, so that nothing is asked twice if it stops in the middle.
async fn ask(
    app: &App,
    model: &Model,
    new: &[&(String, String)],
    known: &mut HashMap<String, Vec<f32>>,
) -> Result<()> {
    let mut refused = Vec::new();
    let mut misses = 0;
    for batch in new.chunks(BATCH) {
        let texts: Vec<&str> = batch.iter().map(|t| t.1.as_str()).collect();
        let read = match model.embed(&texts).await {
            Ok(vectors) => batch.iter().map(|t| t.0.clone()).zip(vectors).collect(),
            // One of them may be too long for a small model. The others still get their turn.
            Err(e) if e.about_the_text() => {
                let mut read = Vec::new();
                for (hash, text) in batch.iter() {
                    match one(model, text).await {
                        Ok(vector) => {
                            misses = 0;
                            read.push((hash.clone(), vector));
                        }
                        Err(e) if e.about_the_text() && misses + 1 < TRIES => {
                            misses += 1;
                            refused.push(hash.clone());
                        }
                        Err(e) => return Err(e),
                    }
                }
                read
            }
            Err(e) => return Err(e),
        };
        let saved = app.store.save_embeddings(&read).await;
        saved.map_err(anyhow::Error::from)?;
        known.extend(read);
    }
    app.similar.refuse(refused);
    Ok(())
}

/// If the whole text is too much, its beginning has to do.
async fn one(model: &Model, text: &str) -> Result<Vec<f32>> {
    let mut read = model.embed(&[text]).await;
    if read.as_ref().is_err_and(SimilarError::about_the_text) {
        let short: String = text.chars().take(SHORT).collect();
        read = model.embed(&[&short]).await;
    }
    read?.pop().ok_or(SimilarError::Unclear)
}

async fn compare(
    app: &App,
    of: HashMap<i64, String>,
    at: HashMap<i64, String>,
    mut known: HashMap<String, Vec<f32>>,
) -> Result<()> {
    // A model that was replaced under the same name may give more or fewer numbers.
    let mut lengths: HashMap<usize, usize> = HashMap::new();
    known
        .values()
        .for_each(|v| *lengths.entry(v.len()).or_default() += 1);
    let usual = lengths.into_iter().max_by_key(|(_, times)| *times);
    known.retain(|_, v| usual.is_some_and(|(length, _)| v.len() == length));

    let mut from: Vec<String> = known.keys().cloned().collect();
    from.sort();
    let number = |(event, hash): (i64, String)| Some((event, from.binary_search(&hash).ok()?));
    let texts: HashMap<i64, usize> = of.into_iter().filter_map(number).collect();
    let mut programmes: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (event, text) in &texts {
        if let Some(venue) = at.get(event) {
            programmes.entry(venue.clone()).or_default().push(*text);
        }
    }
    for all in programmes.values_mut() {
        all.sort_unstable();
        all.dedup();
    }
    let old = app.similar.alike();
    if old.from == from && old.texts == texts && old.programmes == programmes {
        return Ok(());
    }
    let vectors: Vec<Vec<f32>> = from.iter().filter_map(|h| known.remove(h)).collect();
    // Each with each takes a while, and only new texts change what came out.
    let before = (old.from == from).then(|| old.near.clone());
    let numbers: Vec<Vec<usize>> = programmes.values().cloned().collect();
    let compared = tokio::task::spawn_blocking(move || {
        let vectors = centered(vectors);
        let near = before.unwrap_or_else(|| alike(&vectors));
        (near, programmes_alike(&vectors, &numbers))
    });
    let (near, like) = compared.await.map_err(anyhow::Error::from)?;
    let ids: Vec<&String> = programmes.keys().collect();
    let named = |all: Vec<(usize, f64)>| all.into_iter().map(|(n, much)| (ids[n].clone(), much));
    let venues = ids.iter().zip(like).filter(|(_, all)| !all.is_empty());
    let venues = venues.map(|(id, all)| ((*id).clone(), named(all).collect()));
    let venues = venues.collect();
    tracing::info!("compared the texts of {} events", texts.len());
    app.similar.set_alike(Alike {
        texts,
        near,
        from,
        programmes,
        venues,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_sorted_and_checked() {
        let one = |i: usize, v: Value| json!({"index": i, "embedding": v});
        let two = json!({"data": [one(1, json!([0, 1])), one(0, json!([1, 0.5]))]});
        assert_eq!(vectors(&two, 2).unwrap(), [[1.0, 0.5], [0.0, 1.0]]);
        assert!(vectors(&two, 3).is_none());
        let bad = json!({"data": [one(0, json!([1, 2])), one(1, json!([1]))]});
        assert!(vectors(&bad, 2).is_none());
        let words = json!({"data": [one(0, json!(["x"]))]});
        assert!(vectors(&words, 1).is_none());
        assert!(vectors(&json!({"data": [one(0, json!([]))]}), 1).is_none());
        assert!(vectors(&json!({"error": "no"}), 1).is_none());
        assert!(vectors(&json!({"data": [one(7, json!([1]))]}), 1).is_none());
    }
}
