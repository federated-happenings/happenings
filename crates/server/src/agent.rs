//! The built-in agent: finds the programme on a venue's website and reads it (ADR 0019).
//!
//! It comes last, when there is no feed and no event data. It starts at the address people
//! gave, opens at most a few pages of the same site, and remembers where the events were.
//! Next time it only looks there, and asks the model only if the text has changed.

use crate::config::Config;
use crate::progress::{Claim, Step};
use crate::reader::{ReadError, Reading};
use crate::{picture, App};
use chrono::{Duration, NaiveDate, Utc};
use happenings_core::motif::Print;
use happenings_extract_llm::{self as llm, Page};
use happenings_store::Rules;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration as Wait, Instant};
use tokio::sync::{Mutex, Semaphore, SemaphorePermit};
use url::Url;

/// Pages of one site in one visit.
pub const MAX_PAGES: usize = 5;
/// Questions to the model in one visit; long pages take several.
pub const MAX_QUESTIONS: usize = 8;
/// Whoever asks for the same address again soon gets the same answer, without a visit.
const REMEMBER: Wait = Wait::from_secs(600);
/// How long a person waits for a test. A model at home may have to load first.
pub const PATIENCE: Wait = Wait::from_secs(120);

/// The longest a model may take for one answer.
const ANSWER: Wait = Wait::from_secs(300);
/// The longest until a server takes the call at all.
const CONNECT: Wait = Wait::from_secs(10);
/// Tokens and time for a poster. It takes 13 to 33 seconds and up to 2100 tokens, most of them
/// for thinking; a model that loses itself must not hold up the other jobs.
const POSTER: (u32, Wait) = (5000, Wait::from_secs(90));

/// Pauses before asking a busy server again.
const BUSY: [Wait; 3] = if cfg!(test) {
    [Wait::from_millis(1); 3]
} else {
    [Wait::from_secs(5), Wait::from_secs(20), Wait::from_secs(45)]
};
/// However long the server would like us to wait.
const LONGEST: Wait = Wait::from_secs(60);

/// So long a model that did not answer in time is not asked again while somebody waits.
const AWAY: Wait = Wait::from_secs(120);

type Result<T, E = ReadError> = std::result::Result<T, E>;

/// Where the model is. The `.env` gives the starting value, the app can replace it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Setup {
    /// Address of the API, usually ending in `/v1`.
    pub url: String,
    pub name: String,
    pub key: Option<String>,
    /// Questions a day.
    pub limit: u32,
    /// Another model of the same server for pictures. `None`: the same one.
    #[serde(default)]
    pub vision: Option<String>,
}

impl Setup {
    pub fn from_config(c: &Config) -> Option<Setup> {
        Some(Setup {
            url: c.llm_url.clone()?,
            name: c.llm_model.clone()?,
            key: c.llm_key.clone(),
            limit: c.llm_daily,
            vision: c.llm_vision.clone(),
        })
    }
}

/// Where the instance keeps what was set in the app: a [`Setup`], or `off`.
const SETUP: &str = "model";
const OFF: &str = "off";

/// What the app has set. `None`: nothing, the `.env` counts. `Some(None)`: switched off.
pub async fn chosen(app: &App) -> anyhow::Result<Option<Option<Setup>>> {
    Ok(match app.store.instance(SETUP).await?.as_deref() {
        None | Some("") => None,
        Some(OFF) => Some(None),
        Some(json) => Some(Some(serde_json::from_str(json)?)),
    })
}

/// Takes over what the app has set, at the start and after a change.
pub async fn restore(app: &App) -> anyhow::Result<()> {
    let setup = match chosen(app).await? {
        Some(s) => s,
        None => Setup::from_config(&app.config),
    };
    let model = setup
        .map(|s| Model::new(s, app.config.llm_window, app.config.llm_parallel))
        .transpose()?;
    app.set_model(model);
    Ok(())
}

pub enum Choice {
    Use(Setup),
    Off,
    /// What the `.env` says.
    Env,
}

pub async fn choose(app: &App, choice: Choice) -> anyhow::Result<()> {
    let value = match choice {
        Choice::Use(s) => serde_json::to_string(&s)?,
        Choice::Off => OFF.into(),
        Choice::Env => String::new(),
    };
    app.store.set_instance(SETUP, &value).await?;
    restore(app).await
}

/// Any server that speaks the OpenAI chat API: Ollama, vLLM, Melli, or a cloud.
pub struct Model {
    http: reqwest::Client,
    url: String,
    /// Address as it was entered.
    pub address: String,
    pub name: String,
    pub key: Option<String>,
    /// Questions a day.
    pub limit: u32,
    /// Reads pictures, if it is not the same model.
    pub vision: Option<String>,
    /// Characters of page text per question.
    pub window: usize,
    /// A model at home answers one question at a time. Whoever waits here does not use up the
    /// time a question may take, and whoever came first is done first.
    turn: Semaphore,
    recent: Mutex<HashMap<String, (Instant, Reading)>>,
    /// When it last kept a person waiting for nothing.
    silent: Mutex<Option<Instant>>,
}

impl Model {
    pub fn new(setup: Setup, window: usize, parallel: usize) -> anyhow::Result<Model> {
        Ok(Model {
            // A model at home is in the local network, so this client may go there. Only the
            // people who run the instance can set its address.
            http: reqwest::Client::builder()
                .connect_timeout(CONNECT)
                .timeout(ANSWER)
                .build()?,
            url: format!("{}/chat/completions", setup.url.trim_end_matches('/')),
            address: setup.url,
            name: setup.name,
            key: setup.key,
            limit: setup.limit,
            vision: setup.vision,
            window: window.max(2000),
            turn: Semaphore::new(parallel.clamp(1, 16)),
            recent: Mutex::default(),
            silent: Mutex::default(),
        })
    }

    /// Waits until the model has time.
    async fn my_turn(&self, claim: Option<&Claim>) -> Result<SemaphorePermit<'_>> {
        if let Ok(turn) = self.turn.try_acquire() {
            return Ok(turn);
        }
        if let Some(claim) = claim {
            claim.step(Step::Queued);
        }
        let closed = |_| ReadError::Model("wird beendet".into());
        self.turn.acquire().await.map_err(closed)
    }

    /// Sends one question. A server that is busy for a moment gets a few more chances.
    /// `chances`: the pauses before each of them.
    async fn send(
        &self,
        body: &Value,
        patience: Wait,
        chances: &[Wait],
    ) -> Result<(StatusCode, String)> {
        let mut pauses = chances.iter().copied();
        loop {
            let mut request = self.http.post(&self.url).timeout(patience).json(body);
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
            let wished = answer
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok()?.parse().ok())
                .map(Wait::from_secs);
            let unclear = |_| ReadError::Model("unverständliche Antwort".into());
            let text = answer.text().await.map_err(unclear)?;
            if !matches!(status.as_u16(), 429 | 502..=504) || is_misformed(&text) {
                return Ok((status, text));
            }
            let Some(pause) = pauses.next() else {
                return Ok((status, text));
            };
            tracing::info!("{}: {status}, asking again", self.name);
            tokio::time::sleep(pause.max(wished.unwrap_or_default()).min(LONGEST)).await;
        }
    }

    async fn ask(&self, system: &str, schema: Value, question: &str) -> Result<String> {
        self.ask_with(system, schema, question, &BUSY).await
    }

    async fn ask_with(
        &self,
        system: &str,
        schema: Value,
        question: &str,
        chances: &[Wait],
    ) -> Result<String> {
        // Strict answers where the server can, plain JSON where it cannot.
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
            let (status, answer) = self.send(&body, ANSWER, chances).await?;
            let refused = matches!(
                status,
                StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY
            ) || (!status.is_success() && is_misformed(&answer));
            if refused && !last {
                continue;
            }
            if !status.is_success() {
                let hint = match status.as_u16() {
                    401 | 403 => ", der Schlüssel passt nicht",
                    404 => ", Adresse oder Modell gibt es dort nicht",
                    _ => "",
                };
                return Err(ReadError::Model(format!(
                    "Status {}{hint}",
                    status.as_u16()
                )));
            }
            let answer: Value = serde_json::from_str(&answer)
                .map_err(|_| ReadError::Model("unverständliche Antwort".into()))?;
            return answer["choices"][0]["message"]["content"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| ReadError::Model("leere Antwort".into()));
        }
        Err(ReadError::Model("lehnt die Frage ab".into()))
    }

    /// Shows a picture, given as a `data:` address, and asks about it. `brief`: at most so many
    /// tokens and so much time.
    async fn see(
        &self,
        picture: &str,
        question: &str,
        brief: Option<(u32, Wait)>,
    ) -> Result<String> {
        let mut body = json!({
            "model": self.vision.as_ref().unwrap_or(&self.name),
            "temperature": 0,
            "messages": [{"role": "user", "content": [
                {"type": "text", "text": question},
                {"type": "image_url", "image_url": {"url": picture}}
            ]}]
        });
        let patience = brief.map_or(ANSWER, |b| b.1);
        if let Some((tokens, _)) = brief {
            body["max_tokens"] = tokens.into();
        }
        let (mut status, mut answer) = self.send(&body, patience, &BUSY).await?;
        // Some servers do not know the limit, or call it something else.
        if brief.is_some() && status == StatusCode::BAD_REQUEST && answer.contains("max_tokens") {
            if let Some(b) = body.as_object_mut() {
                b.remove("max_tokens");
            }
            (status, answer) = self.send(&body, patience, &BUSY).await?;
        }
        if !status.is_success() {
            return Err(ReadError::Model(format!(
                "es kann keine Bilder lesen, Status {}",
                status.as_u16()
            )));
        }
        let answer: Value = serde_json::from_str(&answer)
            .map_err(|_| ReadError::Model("unverständliche Antwort".into()))?;
        let text = answer["choices"][0]["message"]["content"].as_str();
        let text = text.ok_or_else(|| ReadError::Model("leere Antwort".into()))?;
        let text = text.rsplit("</think>").next().unwrap_or(text);
        Ok(text.chars().take(20_000).collect())
    }
}

/// The model is there, but could not keep to the format. Waiting does not help, asking for
/// less strict answers may.
fn is_misformed(error: &str) -> bool {
    error.contains("structured_output")
}

/// Questions a day for the pages of single events. The rest is kept for programmes: without
/// them there are no events.
pub fn for_details(model: &Model) -> u32 {
    model.limit - model.limit / 4
}

/// One question about the page of one event.
pub async fn ask_details(
    app: &App,
    model: &Model,
    question: &str,
    claim: &Claim,
) -> Result<String> {
    let _my_turn = model.my_turn(Some(claim)).await?;
    claim.step(Step::Model {
        page: 1,
        part: 1,
        parts: 1,
        found: 0,
    });
    spend(app, model, None).await?;
    model
        .ask(llm::details::system(), llm::details::schema(), question)
        .await
}

/// Are these two the same event? One question.
pub async fn ask_same(
    app: &App,
    model: &Model,
    a: &llm::doubles::Entry,
    b: &llm::doubles::Entry,
) -> Result<String> {
    let _my_turn = model.my_turn(None).await?;
    spend(app, model, None).await?;
    let question = llm::doubles::question(a, b, app.config.tz);
    model
        .ask(llm::doubles::system(), llm::doubles::schema(), &question)
        .await
}

/// One question with a schema of its own, for whatever is not worth a function here.
pub async fn ask_json(
    app: &App,
    model: &Model,
    system: &str,
    schema: Value,
    question: &str,
) -> Result<String> {
    let _my_turn = model.my_turn(None).await?;
    spend(app, model, None).await?;
    model.ask(system, schema, question).await
}

/// The same while a person waits: a busy server gets no second chance, and one that was silent
/// a moment ago is not asked at all.
pub async fn ask_at_once(
    app: &App,
    model: &Model,
    system: &str,
    schema: Value,
    question: &str,
    patience: Wait,
) -> Result<String> {
    if model
        .silent
        .lock()
        .await
        .is_some_and(|t| t.elapsed() < AWAY)
    {
        return Err(ReadError::Model("antwortet gerade nicht".into()));
    }
    let asked = async {
        let _my_turn = model.my_turn(None).await?;
        spend(app, model, None).await?;
        model.ask_with(system, schema, question, &[]).await
    };
    let reply = tokio::time::timeout(patience, asked)
        .await
        .unwrap_or_else(|_| Err(ReadError::Model("Zeit abgelaufen".into())));
    let silent = matches!(reply, Err(ReadError::Model(_)));
    *model.silent.lock().await = silent.then(Instant::now);
    reply
}

/// The words on a picture (picture.rs).
pub async fn look(app: &App, model: &Model, picture: &str) -> Result<String> {
    let _my_turn = model.my_turn(None).await?;
    spend(app, model, None).await?;
    model.see(picture, llm::note::transcribe(), None).await
}

/// What a poster could look like in our shapes. One question.
pub async fn ask_poster(
    app: &App,
    model: &Model,
    picture: &str,
    claim: &Claim,
) -> Result<Option<Print>> {
    let _my_turn = model.my_turn(Some(claim)).await?;
    claim.step(Step::Poster);
    spend(app, model, None).await?;
    let reply = model
        .see(picture, &llm::poster::question(), Some(POSTER))
        .await?;
    llm::poster::answer(&reply).ok_or_else(|| ReadError::Model("Antwort ohne Daten".into()))
}

/// What somebody wrote or photographed, as entries for a form.
pub async fn read_note(app: &App, model: &Model, text: &str) -> Result<Vec<llm::note::Note>> {
    let _my_turn = model.my_turn(None).await?;
    spend(app, model, None).await?;
    let today = Utc::now().with_timezone(&app.config.tz).date_naive();
    let text: String = text.chars().take(model.window).collect();
    let question = llm::note::question(today, &text);
    let reply = model
        .ask(llm::note::system(), llm::note::schema(), &question)
        .await?;
    llm::note::answer(&reply).ok_or_else(|| ReadError::Model("Antwort ohne Daten".into()))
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

/// Asks the model to read a small made-up programme. `true`: it found the event on it.
/// Costs one question.
pub async fn check(app: &App, model: &Model) -> Result<bool> {
    let today = Utc::now().with_timezone(&app.config.tz).date_naive();
    let day = (today + Duration::days(6)).format("%d.%m.%Y");
    let url = Url::parse("https://example.org/programm").map_err(|_| ReadError::Address)?;
    let page = Page::of(
        url,
        &format!("<h1>Programm</h1><p>Plattenabend, {day}, 20 Uhr, Eintritt frei</p>"),
    );
    spend(app, model, None).await?;
    let question = llm::question("Beispiel", today, page.url.as_str(), &page.text);
    let busy = model.turn.available_permits() == 0;
    let trial = async {
        let _turn = model.my_turn(None).await?;
        model.ask(llm::system(), llm::schema(), &question).await
    };
    let reply = tokio::time::timeout(PATIENCE, trial).await.map_err(|_| {
        ReadError::Model(if busy {
            "es liest noch eine Website, versuch es später noch einmal".into()
        } else {
            "Zeit abgelaufen".into()
        })
    })??;
    Ok(llm::answer(&reply, &page, &page.text, app.config.tz).is_some_and(|a| !a.events.is_empty()))
}

/// What the agent knows from its last visit.
#[derive(Debug, Default)]
pub struct Memory<'a> {
    /// Pages with events, one per line.
    pub pages: Option<&'a str>,
    pub hash: Option<&'a str>,
    /// We read for somebody else, with this many questions a day.
    pub lent: Option<u32>,
    /// Where to say how far we are.
    pub claim: Option<&'a Claim>,
    /// It is the website of an artist: every date has its own place (ADR 0024).
    pub tour: bool,
    /// What people told us about the page.
    pub rules: Option<&'a Rules>,
    /// The website speaks for these houses, so the place of an event matters (ADR 0038).
    pub houses: Vec<String>,
}

impl Memory<'_> {
    /// Pictures of a page worth looking at. Whoever reads for others leaves them: the others
    /// could not check what is on them.
    fn pictures(&self, page: &Page, today: NaiveDate) -> Vec<Url> {
        let sure = self.rules.is_some_and(|r| r.pictures);
        if self.lent.is_some() || (!sure && page.dated()) {
            return Vec::new();
        }
        page.programme(today, sure)
    }

    /// What has to stay the same, so that nobody asks again.
    fn state(&self, page: &Page, today: NaiveDate) -> String {
        let mut state = page.text.clone();
        for url in self.pictures(page, today) {
            state.push_str(url.as_str());
        }
        state
    }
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
    let start = crate::reader::parse_address(address)?;
    // "hof12.de" and "https://hof12.de/" are the same place.
    // Read for a venue and for an artist, it gives two answers.
    let rules = memory.rules.filter(|r| r.any());
    let whose = if memory.tour { venue } else { "" };
    let key = format!("{start} {whose} {rules:?} {:?}", memory.houses);
    if memory.hash.is_none() && memory.pages.is_none() {
        let recent = model.recent.lock().await;
        if let Some((when, reading)) = recent.get(&key) {
            if when.elapsed() < REMEMBER {
                return Ok(reading.clone());
            }
        }
    }
    let known: Vec<Url> = memory
        .pages
        .unwrap_or_default()
        .lines()
        .filter_map(|l| Url::parse(l).ok())
        .collect();
    let hash = memory.hash;
    let reading = if known.is_empty() {
        browse(app, model, venue, vec![start], hash, &memory).await?
    } else {
        match browse(app, model, venue, known, hash, &memory).await {
            // The programme has moved: look for it again.
            Ok(r) if r.candidates.is_empty() && Some(r.raw_hash.as_str()) != memory.hash => {
                browse(app, model, venue, vec![start], None, &memory).await?
            }
            Err(ReadError::Status(_)) => {
                browse(app, model, venue, vec![start], None, &memory).await?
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
    memory: &Memory<'_>,
) -> Result<Reading> {
    let (lent, claim, tour) = (memory.lent, memory.claim, memory.tour);
    let roams = memory.rules.is_some_and(|r| r.roams) || !memory.houses.is_empty();
    let hint = memory.rules.map_or("", |r| r.hint.as_str());
    let remark = llm::remark(&match memory.houses.as_slice() {
        [] => hint.to_owned(),
        all => format!("The venues are the houses {}. {hint}", all.join(", ")),
    });
    let now = Utc::now();
    let today = now.with_timezone(&app.config.tz).date_naive();
    let state = |p: &Page| memory.state(p, today);
    let fetched = |url: Url| async move {
        let (url, html) = app.reader.allowed_page(url).await?;
        Ok::<_, ReadError>(Page::of(url, &html))
    };
    let mut first: Vec<Page> = Vec::new();
    for url in from {
        let page = fetched(url).await?;
        if !first.iter().any(|p| same(p, &page)) {
            first.push(page);
        }
    }
    let states: Vec<String> = first.iter().map(state).collect();
    let raw_hash = fingerprint(states.iter().map(String::as_str));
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
    let bare = |p: &Page| p.text.len() < 80 && memory.pictures(p, today).is_empty();
    if first.iter().all(bare) {
        // The site draws itself with scripts. An agent with a browser can read it, we cannot.
        return Err(ReadError::Empty);
    }

    let _my_turn = model.my_turn(claim).await?;
    let mut seen: Vec<Url> = first.iter().map(|p| p.url.clone()).collect();
    let mut known = first.clone();
    let mut queue: VecDeque<Page> = first.into();
    let mut questions = 0;
    let mut doubtful = 0;
    let mut programme = Vec::new();
    let mut number = 0;
    while let Some(page) = queue.pop_front() {
        number += 1;
        let mut hits = 0;
        let mut open = Vec::new();
        let mut pieces = page.pieces(model.window);
        let mut looked = false;
        let mut i = 0;
        while let Some(piece) = pieces.get(i).cloned() {
            let piece = &piece;
            i += 1;
            if questions >= MAX_QUESTIONS {
                break;
            }
            if let Some(claim) = claim {
                claim.step(Step::Model {
                    page: number,
                    part: i,
                    parts: pieces.len(),
                    found: reading.candidates.len(),
                });
            }
            spend(app, model, lent).await?;
            questions += 1;
            let (address, tz) = (page.url.as_str(), app.config.tz);
            let question = match tour {
                true => llm::tour_question(venue, today, address, piece),
                false => llm::question(venue, today, address, piece),
            };
            let question = format!("{remark}{question}");
            let (system, schema) = match (tour, roams) {
                (true, _) => (llm::tour_system(), llm::tour_schema()),
                (_, true) => (llm::roaming_system(), llm::tour_schema()),
                _ => (llm::system(), llm::schema()),
            };
            let reply = model.ask(system, schema, &question).await?;
            let answer = match (tour, roams) {
                (true, _) => llm::tour_answer(&reply, venue, &page, piece, tz),
                (_, true) => llm::roaming_answer(&reply, &page, piece, tz),
                _ => llm::answer(&reply, &page, piece, tz),
            };
            let Some(a) = answer else {
                return Err(ReadError::Model("Antwort ohne Daten".into()));
            };
            hits += a.events.len();
            doubtful += a.doubtful;
            open.extend(a.open);
            reading.candidates.extend(a.events);
            // The text is read. Nothing in it, or not all: now the pictures.
            let sure = memory.rules.is_some_and(|r| r.pictures);
            if i == pieces.len() && !looked && (hits == 0 || sure) {
                looked = true;
                let urls = memory.pictures(&page, today);
                let room = MAX_QUESTIONS.saturating_sub(questions + 1);
                let (words, asked) = on_pictures(app, model, urls, room, sure).await?;
                questions += asked;
                pieces.extend(words.pieces(model.window));
            }
        }
        if hits > 0 {
            reading.pages.push(page.url.to_string());
            programme.push(state(&page));
        }
        for url in open {
            if seen.len() >= MAX_PAGES || seen.contains(&url) {
                continue;
            }
            seen.push(url.clone());
            tokio::time::sleep(crate::reader::PAUSE).await;
            // A dead link is no reason to give up on the rest.
            if let Ok(p) = fetched(url).await {
                // Two links may lead to one page. Reading it once is enough.
                if !known.iter().any(|k| same(k, &p)) {
                    known.push(p.clone());
                    queue.push_back(p);
                }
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
    reading.candidates.retain(|c| {
        let house = c.venue_name.clone().filter(|_| !memory.houses.is_empty());
        once.insert((c.title.to_lowercase(), c.start_date, c.city.clone(), house))
    });
    Ok(reading)
}

/// The words on pictures of a programme, as a page of their own. Returns the questions, too.
async fn on_pictures(
    app: &App,
    model: &Model,
    urls: Vec<Url>,
    room: usize,
    sure: bool,
) -> Result<(Page, usize)> {
    let mut page = Page::empty(Url::parse("about:blank").map_err(|_| ReadError::Address)?);
    let mut asked = 0;
    for url in urls.into_iter().take(room) {
        tokio::time::sleep(crate::reader::PAUSE).await;
        let name = url.path().rsplit('/').next().unwrap_or_default().to_owned();
        let picture = match picture::fetch(app, url).await {
            Ok(Some(p)) => p,
            Ok(None) => continue,
            Err(e) => {
                tracing::info!("{name}: {e}");
                continue;
            }
        };
        spend(app, model, None).await?;
        asked += 1;
        match model.see(&picture, llm::note::transcribe(), None).await {
            // The name often says which month it is.
            Ok(words) => page.text.push_str(&format!("Picture {name}\n{words}\n\n")),
            // Nobody promised that there is something in it.
            Err(e) if !sure => {
                tracing::info!("{name}: {e}");
                break;
            }
            Err(e) => return Err(e),
        }
    }
    Ok((page, asked))
}

/// The same page: one address after all redirects, or the same words.
fn same(a: &Page, b: &Page) -> bool {
    let plain = |u: &Url| {
        let host = u.host_str().unwrap_or_default();
        let path = u.path().trim_end_matches('/');
        let host = host.trim_start_matches("www.").to_owned();
        (
            host,
            u.port(),
            path.to_owned(),
            u.query().map(str::to_owned),
        )
    };
    // Link numbers and the spaces around them differ, because a page does not number links
    // to itself.
    let words = |p: &Page| -> String {
        let number = |w: &&str| !(w.starts_with('[') && w.ends_with(']'));
        p.text.split_whitespace().filter(number).collect()
    };
    plain(&a.url) == plain(&b.url) || words(a) == words(b)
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
    match (app.reader.read(address).await, &app.model()) {
        (Err(ReadError::Nothing), Some(model)) => {
            let found = visit(app, model, address, venue, Memory::default()).await?;
            if found.candidates.is_empty() {
                Err(ReadError::Unseen)
            } else {
                Ok(found)
            }
        }
        (other, _) => other,
    }
}
