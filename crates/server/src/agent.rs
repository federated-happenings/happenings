//! The built-in agent: finds the programme on a venue's website and reads it (ADR 0019).
//!
//! It comes last, when there is no feed and no event data. It starts at the address people
//! gave, opens at most a few pages of the same site, and remembers where the events were.
//! Next time it only looks there, and asks the model only if the text has changed.

use crate::reader::{ReadError, Reading};
use crate::App;
use chrono::{Duration, Utc};
use happenings_extract_llm::{self as llm, Page};
use reqwest::StatusCode;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration as Wait, Instant};
use tokio::sync::Mutex;
use url::Url;

/// Pages of one site in one visit.
pub const MAX_PAGES: usize = 5;
/// Questions to the model in one visit; long pages take several.
pub const MAX_QUESTIONS: usize = 8;
/// Trying a venue and then adding it should cost one visit.
const REMEMBER: Wait = Wait::from_secs(600);

type Result<T, E = ReadError> = std::result::Result<T, E>;

/// Any server that speaks the OpenAI chat API: Ollama, vLLM, Melli, or a cloud.
pub struct Model {
    http: reqwest::Client,
    url: String,
    pub name: String,
    key: Option<String>,
    /// Questions a day.
    pub limit: u32,
    /// Characters of page text per question.
    window: usize,
    recent: Mutex<HashMap<String, (Instant, Reading)>>,
}

impl Model {
    pub fn new(
        url: &str,
        name: &str,
        key: Option<String>,
        limit: u32,
        window: usize,
    ) -> anyhow::Result<Model> {
        Ok(Model {
            // A model at home is in the local network, so this client may go there. Only the
            // person who runs the instance can set its address.
            http: reqwest::Client::builder()
                .timeout(Wait::from_secs(300))
                .build()?,
            url: format!("{}/chat/completions", url.trim_end_matches('/')),
            name: name.to_owned(),
            key,
            limit,
            window: window.max(2000),
            recent: Mutex::default(),
        })
    }

    async fn ask(&self, question: &str, tour: bool) -> Result<String> {
        // Strict answers where the server can, plain JSON where it cannot.
        let (system, schema) = match tour {
            true => (llm::tour_system(), llm::tour_schema()),
            false => (llm::system(), llm::schema()),
        };
        let strict = json!({"type": "json_schema", "json_schema": {
            "name": "events", "strict": true, "schema": schema
        }});
        for format in [Some(strict), Some(json!({"type": "json_object"})), None] {
            let last = format.is_none();
            let mut body = json!({
                "model": self.name,
                "temperature": 0,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": question}
                ]
            });
            if let Some(f) = format {
                body["response_format"] = f;
            }
            let mut request = self.http.post(&self.url).json(&body);
            if let Some(key) = &self.key {
                request = request.bearer_auth(key);
            }
            let answer = request.send().await.map_err(|e| {
                ReadError::Model(if e.is_timeout() {
                    "Zeit abgelaufen".into()
                } else {
                    "keine Verbindung".into()
                })
            })?;
            let status = answer.status();
            let refused = matches!(
                status,
                StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY
            );
            if refused && !last {
                continue;
            }
            if !status.is_success() {
                return Err(ReadError::Model(format!("Status {}", status.as_u16())));
            }
            let answer: Value = answer
                .json()
                .await
                .map_err(|_| ReadError::Model("unverständliche Antwort".into()))?;
            return answer["choices"][0]["message"]["content"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| ReadError::Model("leere Antwort".into()));
        }
        Err(ReadError::Model("lehnt die Frage ab".into()))
    }
}

/// Questions asked today, all of them or those for others.
pub async fn used_today(app: &App) -> anyhow::Result<u32> {
    counted(app, "model_day").await
}

pub async fn lent_today(app: &App) -> anyhow::Result<u32> {
    counted(app, "lent_day").await
}

async fn counted(app: &App, counter: &str) -> anyhow::Result<u32> {
    let today = Utc::now().with_timezone(&app.config.tz).date_naive();
    let counted = app.store.instance(counter).await?.unwrap_or_default();
    Ok(match counted.split_once(' ') {
        Some((day, n)) if day == today.to_string() => n.parse().unwrap_or(0),
        _ => 0,
    })
}

/// Counts a question before it is asked. Those for others count twice: they have a limit of
/// their own, and they never go beyond ours.
async fn spend(app: &App, model: &Model, lent: Option<u32>) -> Result<()> {
    let internal = |_| ReadError::Model("Zähler nicht lesbar".into());
    let today = Utc::now().with_timezone(&app.config.tz).date_naive();
    let counters = [("model_day", Some(model.limit)), ("lent_day", lent)];
    let mut next = Vec::new();
    for (counter, limit) in counters {
        let Some(limit) = limit else { continue };
        let used = counted(app, counter).await.map_err(internal)?;
        if used >= limit {
            return Err(ReadError::Budget);
        }
        next.push((counter, format!("{today} {}", used + 1)));
    }
    for (counter, value) in next {
        app.store
            .set_instance(counter, &value)
            .await
            .map_err(|e| internal(e.into()))?;
    }
    Ok(())
}

/// What the agent knows from its last visit.
#[derive(Debug, Default)]
pub struct Memory<'a> {
    /// Pages with events, one per line.
    pub pages: Option<&'a str>,
    pub hash: Option<&'a str>,
    /// We read for somebody else, with this many questions a day.
    pub lent: Option<u32>,
    /// It is the website of an artist: every date has its own place (ADR 0024).
    pub tour: bool,
}

/// Looks for events at an address. If nothing has changed since last time, the reading is
/// empty and has the same hash.
pub async fn visit(
    app: &App,
    model: &Model,
    address: &str,
    venue: &str,
    memory: Memory<'_>,
) -> Result<Reading> {
    // The same page read for a venue and for an artist gives two answers.
    let key = format!("{address} {}", if memory.tour { venue } else { "" });
    if memory.hash.is_none() && memory.pages.is_none() {
        let recent = model.recent.lock().await;
        if let Some((when, reading)) = recent.get(&key) {
            if when.elapsed() < REMEMBER {
                return Ok(reading.clone());
            }
        }
    }
    let start = crate::reader::parse_address(address)?;
    let known: Vec<Url> = memory
        .pages
        .unwrap_or_default()
        .lines()
        .filter_map(|l| Url::parse(l).ok())
        .collect();
    let reading = if known.is_empty() {
        browse(
            app,
            model,
            venue,
            vec![start],
            memory.hash,
            memory.lent,
            memory.tour,
        )
        .await?
    } else {
        match browse(
            app,
            model,
            venue,
            known,
            memory.hash,
            memory.lent,
            memory.tour,
        )
        .await
        {
            // The programme has moved: look for it again.
            Ok(r) if r.candidates.is_empty() && Some(r.raw_hash.as_str()) != memory.hash => {
                browse(
                    app,
                    model,
                    venue,
                    vec![start],
                    None,
                    memory.lent,
                    memory.tour,
                )
                .await?
            }
            Err(ReadError::Status(_)) => {
                browse(
                    app,
                    model,
                    venue,
                    vec![start],
                    None,
                    memory.lent,
                    memory.tour,
                )
                .await?
            }
            other => other?,
        }
    };
    let mut recent = model.recent.lock().await;
    recent.retain(|_, (when, _)| when.elapsed() < REMEMBER);
    recent.insert(key, (Instant::now(), reading.clone()));
    Ok(reading)
}

async fn browse(
    app: &App,
    model: &Model,
    venue: &str,
    from: Vec<Url>,
    hash: Option<&str>,
    lent: Option<u32>,
    tour: bool,
) -> Result<Reading> {
    let fetched = |url: Url| async move {
        let (url, html) = app.reader.allowed_page(url).await?;
        Ok::<_, ReadError>(Page::of(url, &html))
    };
    let mut first = Vec::new();
    for url in from {
        first.push(fetched(url).await?);
    }
    let raw_hash = fingerprint(first.iter().map(|p| p.text.as_str()));
    let mut reading = Reading {
        candidates: Vec::new(),
        extractor: "llm",
        feed_url: None,
        raw_hash,
        site_name: None,
        pages: Vec::new(),
    };
    if hash == Some(reading.raw_hash.as_str()) {
        return Ok(reading);
    }
    if first.iter().all(|p| p.text.len() < 80) {
        // The site draws itself with scripts. An agent with a browser can read it, we cannot.
        return Err(ReadError::Empty);
    }

    let now = Utc::now();
    let today = now.with_timezone(&app.config.tz).date_naive();
    let mut seen: Vec<Url> = first.iter().map(|p| p.url.clone()).collect();
    let mut queue: VecDeque<Page> = first.into();
    let mut questions = 0;
    let mut doubtful = 0;
    let mut programme = Vec::new();
    while let Some(page) = queue.pop_front() {
        let mut hits = 0;
        let mut open = Vec::new();
        for piece in page.pieces(model.window) {
            if questions >= MAX_QUESTIONS {
                break;
            }
            spend(app, model, lent).await?;
            questions += 1;
            let (address, tz) = (page.url.as_str(), app.config.tz);
            let question = match tour {
                true => llm::tour_question(venue, today, address, &piece),
                false => llm::question(venue, today, address, &piece),
            };
            let reply = model.ask(&question, tour).await?;
            let answer = match tour {
                true => llm::tour_answer(&reply, venue, &page, &piece, tz),
                false => llm::answer(&reply, &page, &piece, tz),
            };
            let Some(a) = answer else {
                return Err(ReadError::Model("Antwort ohne Daten".into()));
            };
            hits += a.events.len();
            doubtful += a.doubtful;
            open.extend(a.open);
            reading.candidates.extend(a.events);
        }
        if hits > 0 {
            reading.pages.push(page.url.to_string());
            programme.push(page.text.clone());
        }
        for url in open {
            if seen.len() >= MAX_PAGES || seen.contains(&url) {
                continue;
            }
            seen.push(url.clone());
            tokio::time::sleep(crate::reader::PAUSE).await;
            // A dead link is no reason to give up on the rest.
            if let Ok(p) = fetched(url).await {
                queue.push_back(p);
            }
        }
    }
    if !programme.is_empty() {
        // Next time only these pages are opened, so they are what has to stay the same.
        reading.raw_hash = fingerprint(programme.iter().map(String::as_str));
    }
    if doubtful > 0 {
        tracing::info!("{venue}: {doubtful} events left out, they are not on the page");
    }
    for c in &mut reading.candidates {
        c.provenance.extractor = "llm".into();
        c.provenance.model = Some(model.name.clone());
        c.provenance.raw_hash = reading.raw_hash.clone();
    }
    reading.candidates.retain(|c| {
        let end = c.end_date.unwrap_or(c.start_date + Duration::hours(24));
        end >= now && c.start_date < now + Duration::days(400)
    });
    let mut once = std::collections::HashSet::new();
    reading
        .candidates
        .retain(|c| once.insert((c.title.to_lowercase(), c.start_date, c.city.clone())));
    Ok(reading)
}

pub fn fingerprint<'a>(texts: impl Iterator<Item = &'a str>) -> String {
    let mut digest = Sha256::new();
    for t in texts {
        digest.update(t);
    }
    digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Reads an address with everything we have: feed, event data, then the agent.
pub async fn read(app: &App, address: &str, venue: &str) -> Result<Reading> {
    match (app.reader.read(address).await, &app.model) {
        (Err(ReadError::Nothing), Some(model)) => {
            let found = visit(app, model, address, venue, Memory::default()).await?;
            if found.candidates.is_empty() {
                Err(ReadError::Nothing)
            } else {
                Ok(found)
            }
        }
        (other, _) => other,
    }
}
