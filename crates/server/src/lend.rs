//! Instances with a language model read pages for those without (ADR 0022).
//!
//! Who asks names an address. Who helps opens it with the built-in agent and asks its own
//! question. Who asked opens the pages again and keeps only what is printed there. All of it
//! goes through the index, so neither side needs an open port.

use crate::agent::{self, Memory, MAX_PAGES, MAX_QUESTIONS};
use crate::network::{self, SyncError};
use crate::reader::{parse_address, ReadError, Reading};
use crate::{publish, schedule, App};
use chrono::{DateTime, Duration, Utc};
use happenings_extract_llm::{self as llm, Page};
use happenings_network::{accept_event, fingerprint, is_key, line, Answer, Body, Passed, Record};
use happenings_store::{Channel, RunResult};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use url::Url;

/// Nobody helped for this long: say so, and ask again.
const PATIENCE: i64 = 3;
const MAX_HELPERS: usize = 10;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Lending {
    pub on: bool,
    /// Questions a day for others.
    pub per_day: u32,
}

pub async fn lending(app: &App) -> anyhow::Result<Lending> {
    let known = app.store.instance("lending").await?;
    Ok(known
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or(Lending {
            on: false,
            per_day: 20,
        }))
}

pub async fn set_lending(app: &App, l: Lending) -> anyhow::Result<()> {
    let json = serde_json::to_string(&l)?;
    app.store.set_instance("lending", &json).await?;
    if let Err(e) = offer(app, &l).await {
        tracing::warn!("offering help: {e}");
    }
    Ok(())
}

/// Tells the index that we help, or no longer do.
async fn offer(app: &App, l: &Lending) -> Result<(), SyncError> {
    let Some(index) = publish::index(app).await? else {
        return Ok(());
    };
    let body = match app.model() {
        Some(model) if l.on => Body::Offer {
            model: model.name.clone(),
            per_day: l.per_day,
        },
        _ => Body::Gone,
    };
    say(app, &index, "offer", Utc::now(), body).await
}

/// The model is another one, or gone: whoever counts on it should know.
pub async fn model_changed(app: &App) -> anyhow::Result<()> {
    let l = lending(app).await?;
    if l.on {
        if let Err(e) = offer(app, &l).await {
            tracing::warn!("offering help: {e}");
        }
    }
    Ok(())
}

async fn say(
    app: &App,
    index: &str,
    id: &str,
    at: DateTime<Utc>,
    body: Body,
) -> Result<(), SyncError> {
    let me = network::identity(app).await?;
    // An instance that shares nothing is new to the index: say who is calling.
    let hello = network::hello(app, &me).await?;
    let records = vec![hello, me.sign(id, at, body)];
    let receipt = publish::send(app, index, me.key(), records).await?;
    let state = &receipt.state;
    app.store
        .set_instance("index_state", state)
        .await
        .map_err(anyhow::Error::from)?;
    match receipt.state.as_str() {
        "open" if receipt.refused == 0 => Ok(()),
        _ => Err(SyncError::NoIndex),
    }
}

/// Records from the index whose signature fits.
async fn hear(app: &App, index: &str, what: &str) -> Vec<(Passed, Record)> {
    let address = format!("{index}/net/v1/{what}");
    let list = match app.reader.text(&address, None).await {
        Ok(Some((list, _))) => list,
        Ok(None) => return Vec::new(),
        // An older index does not know these addresses.
        Err(e) => {
            tracing::debug!("{address}: {e}");
            return Vec::new();
        }
    };
    let list: Vec<Passed> = serde_json::from_str(&list).unwrap_or_default();
    list.into_iter()
        .filter_map(|p| {
            let r = p.signed.open(&p.author).ok()?;
            Some((p, r))
        })
        .collect()
}

// Whose help we accept

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Helper {
    pub key: String,
    pub name: String,
}

pub async fn helpers(app: &App) -> anyhow::Result<Vec<Helper>> {
    let known = app.store.instance("helpers").await?;
    Ok(known
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default())
}

pub async fn accept(app: &App, key: &str, name: &str, on: bool) -> anyhow::Result<()> {
    let mut all = helpers(app).await?;
    all.retain(|h| h.key != key);
    if on && is_key(key) && all.len() < MAX_HELPERS {
        all.push(Helper {
            key: key.into(),
            name: line(name, 60).unwrap_or_else(|| "Ohne Namen".into()),
        });
    }
    let json = serde_json::to_string(&all)?;
    app.store.set_instance("helpers", &json).await?;
    if !on {
        return Ok(());
    }
    // Whoever waits need not wait for the next turn.
    for c in app.store.channels().await? {
        if c.kind == "web" && c.enabled && c.last_error == Some(ReadError::Nothing.to_string()) {
            if let Err(ReadError::Asked) = instead(app, &c).await? {
                let asked = RunResult::Asked(ReadError::Asked.to_string());
                app.store.finish_run(c.id, &asked).await?;
            }
        }
    }
    Ok(())
}

/// Somebody on our index who offers help, or whose help we accepted.
pub struct Offered {
    pub key: String,
    pub name: String,
    pub fingerprint: String,
    /// Empty if they offer nothing at the moment.
    pub model: String,
    pub accepted: bool,
}

pub async fn offers(app: &App) -> anyhow::Result<Vec<Offered>> {
    let accepted = helpers(app).await?;
    let mut out: Vec<Offered> = accepted
        .into_iter()
        .map(|h| Offered {
            fingerprint: fingerprint(&h.key),
            key: h.key,
            name: h.name,
            model: String::new(),
            accepted: true,
        })
        .collect();
    let Some(index) = publish::index(app).await? else {
        return Ok(out);
    };
    let me = network::identity(app).await?.key();
    for (p, r) in hear(app, &index, "offers").await {
        let Body::Offer { model, .. } = r.body else {
            continue;
        };
        let model = line(&model, 80).unwrap_or_else(|| "Sprachmodell".into());
        if let Some(known) = out.iter_mut().find(|o| o.key == p.author) {
            known.model = model;
        } else if p.author != me {
            out.push(Offered {
                fingerprint: fingerprint(&p.author),
                name: line(&p.name, 60).unwrap_or_else(|| "Ohne Namen".into()),
                key: p.author,
                model,
                accepted: false,
            });
        }
    }
    Ok(out)
}

// Asking

/// What to do with a page that needs a model when we have none: nothing if it is the same as
/// last time, ask if somebody helps us, or say that we cannot read it.
pub async fn instead(app: &App, c: &Channel) -> anyhow::Result<Result<Reading, ReadError>> {
    let pages: Vec<Url> = addresses(c.pages.as_deref().unwrap_or_default().lines(), &c.url);
    if let (false, Some(hash)) = (pages.is_empty(), &c.raw_hash) {
        if let Ok(read) = open_again(app, pages.clone()).await {
            if agent::fingerprint(read.iter().map(|p| p.text.as_str())) == *hash {
                return Ok(Ok(Reading {
                    candidates: Vec::new(),
                    extractor: "llm",
                    feed_url: None,
                    raw_hash: hash.clone(),
                    site_name: None,
                    pages: Vec::new(),
                    quiet: None,
                }));
            }
        }
    }
    let helpers: Vec<String> = helpers(app).await?.into_iter().map(|h| h.key).collect();
    let (Some(index), false) = (publish::index(app).await?, helpers.is_empty()) else {
        return Ok(Err(ReadError::Nothing));
    };
    // Addresses at home are nobody's business.
    let public = |u: &Url| matches!(u.host(), Some(url::Host::Domain(d)) if d.contains('.') && !d.ends_with(".local"));
    if !app.config.allow_private && !parse_address(&c.url).is_ok_and(|u| public(&u)) {
        return Ok(Err(ReadError::Nothing));
    }
    let now = Utc::now();
    if let Some(at) = app.store.wish(c.id).await? {
        if now - at < Duration::days(PATIENCE) {
            return Ok(Err(ReadError::Asked));
        }
    }
    let venue = app.store.venue(&c.venue_id).await?.unwrap_or_default();
    let wish = Body::Wish {
        url: c.url.clone(),
        venue: venue.name,
        pages: pages.iter().map(Url::to_string).collect(),
        helpers,
    };
    if let Err(e) = say(app, &index, &wish_id(c.id), now, wish).await {
        tracing::warn!("asking for help with {}: {e}", c.url);
        return Ok(Err(ReadError::Nothing));
    }
    app.store.set_wish(c.id, Some(now)).await?;
    Ok(Err(ReadError::Asked))
}

fn wish_id(channel: i64) -> String {
    format!("wish/{channel}")
}

/// Only pages of the same site, and not many.
pub fn addresses<'a>(list: impl Iterator<Item = &'a str>, site: &str) -> Vec<Url> {
    let host = |u: &Url| {
        u.host_str()
            .map(|h| h.trim_start_matches("www.").to_owned())
    };
    let home = parse_address(site).ok().and_then(|u| host(&u));
    list.filter_map(|p| parse_address(p).ok())
        .filter(|u| home.is_some() && host(u) == home)
        .take(MAX_PAGES)
        .collect()
}

async fn open_again(app: &App, pages: Vec<Url>) -> Result<Vec<Page>, ReadError> {
    let mut out = Vec::new();
    for url in pages {
        if !out.is_empty() {
            tokio::time::sleep(crate::reader::PAUSE).await;
        }
        let (url, html) = app.reader.allowed_page(url).await?;
        out.push(Page::of(url, &html));
    }
    Ok(out)
}

/// Both sides, a few times an hour.
pub async fn round(app: &App) -> anyhow::Result<()> {
    let Some(index) = publish::index(app).await? else {
        return Ok(());
    };
    collect(app, &index).await?;
    let l = lending(app).await?;
    if l.on && app.model().is_some() {
        if let Err(e) = offer(app, &l).await {
            tracing::warn!("offering help: {e}");
        }
        help(app, &index, &l).await?;
    }
    Ok(())
}

/// Takes in what others have read for us.
async fn collect(app: &App, index: &str) -> anyhow::Result<()> {
    let open = app.store.wishes().await?;
    if open.is_empty() {
        return Ok(());
    }
    let me = network::identity(app).await?.key();
    let helpers = helpers(app).await?;
    let mut heard = hear(app, index, &format!("answers/{me}")).await;
    // Of several helpers, one who found something.
    heard.sort_by_key(|(_, r)| matches!(&r.body, Body::Answer(a) if a.problem.is_some()));
    let mut done = HashSet::new();
    for (p, r) in heard {
        let Body::Answer(a) = r.body else { continue };
        let Some(helper) = helpers.iter().find(|h| h.key == p.author) else {
            continue;
        };
        let wanted = open.iter().find(|(id, at)| {
            a.to == me
                && a.wish == wish_id(*id)
                && a.asked.timestamp_millis() == at.timestamp_millis()
        });
        let Some((id, _)) = wanted.filter(|(id, _)| !done.contains(id)) else {
            continue;
        };
        if let Some(c) = app.store.channel(*id).await? {
            take(app, &c, *a, helper).await?;
        }
        app.store.set_wish(*id, None).await?;
        done.insert(*id);
    }
    for (id, at) in open {
        if !done.contains(&id) && Utc::now() - at > Duration::days(PATIENCE) {
            let nobody = "Keine Instanz hat geholfen. Es wird noch einmal gefragt".into();
            app.store.finish_run(id, &RunResult::Failed(nobody)).await?;
            app.store.set_wish(id, None).await?;
        }
    }
    Ok(())
}

/// Opens the pages ourselves and keeps what is really there.
async fn take(app: &App, c: &Channel, a: Answer, helper: &Helper) -> anyhow::Result<()> {
    let failed = |text: String| async move {
        tracing::info!("{}: {text}", c.url);
        app.store.finish_run(c.id, &RunResult::Failed(text)).await
    };
    if let Some(problem) = a.problem {
        let problem = line(&problem, 200).unwrap_or_default();
        failed(format!(
            "{} konnte die Seite nicht lesen: {problem}",
            helper.name
        ))
        .await?;
        return Ok(());
    }
    let pages = addresses(a.pages.iter().map(String::as_str), &c.url);
    let read = match open_again(app, pages).await {
        Ok(r) => r,
        Err(e) => {
            failed(e.to_string()).await?;
            return Ok(());
        }
    };
    let (now, said) = (Utc::now(), a.events.len());
    let raw_hash = agent::fingerprint(read.iter().map(|p| p.text.as_str()));
    let model = line(&a.model, 60).unwrap_or_else(|| "Sprachmodell".into());
    let events: Vec<_> = a.events.into_iter().take(500).collect();
    let events: Vec<_> = llm::confirm(events, &read, app.config.tz)
        .into_iter()
        .filter_map(|e| accept_event(e, now))
        .map(|mut e| {
            e.provenance.extractor = "llm".into();
            e.provenance.model = Some(format!("{model}, über {}", helper.name));
            e.provenance.raw_hash = raw_hash.clone();
            e
        })
        .collect();
    if events.len() < said {
        tracing::info!(
            "{}: {} of {said} events from {} are not on the page or over",
            c.url,
            said - events.len(),
            helper.name
        );
    }
    if events.is_empty() {
        failed(format!(
            "{} hat auf der Seite keine Events gefunden",
            helper.name
        ))
        .await?;
        return Ok(());
    }
    let result = RunResult::Read {
        extractor: "llm".into(),
        raw_hash,
        feed_url: None,
        pages: Some(
            read.iter()
                .map(|p| p.url.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    };
    let events = schedule::wanted(app, c, events).await?;
    schedule::settle(app, c, events, &result).await?;
    Ok(())
}

// Helping

/// Reads for others until today's questions are used up.
async fn help(app: &App, index: &str, l: &Lending) -> anyhow::Result<()> {
    let Some(model) = &app.model() else {
        return Ok(());
    };
    let me = network::identity(app).await?.key();
    let mut turn = std::collections::HashMap::<String, usize>::new();
    let mut wishes: Vec<_> = hear(app, index, &format!("wishes/{me}"))
        .await
        .into_iter()
        .map(|w| {
            let n = turn.entry(w.0.author.clone()).or_default();
            *n += 1;
            (*n, w)
        })
        .collect();
    // Everybody's first wish before anybody's second.
    wishes.sort_by_key(|(n, _)| *n);
    for (_, (p, r)) in wishes {
        // A visit that runs out of questions half-way helps nobody.
        let asked = agent::asked(app).await?;
        let lent = asked.lent;
        let room = (l.per_day.saturating_sub(lent))
            .min(model.limit.saturating_sub(asked.today))
            .min(
                model
                    .week
                    .map_or(u32::MAX, |w| w.saturating_sub(asked.week)),
            );
        if room == 0 || (lent > 0 && (room as usize) < MAX_QUESTIONS) {
            break;
        }
        let Body::Wish {
            url,
            venue,
            pages,
            helpers,
        } = r.body
        else {
            continue;
        };
        if p.author == me || !helpers.contains(&me) {
            continue;
        }
        let known: Vec<String> = addresses(pages.iter().map(String::as_str), &url)
            .iter()
            .map(Url::to_string)
            .collect();
        let known = known.join("\n");
        let memory = Memory {
            pages: Some(&known).filter(|k| !k.is_empty()).map(String::as_str),
            hash: None,
            lent: Some(l.per_day),
            cause: agent::Cause::lent(),
            ..Memory::default()
        };
        let venue = line(&venue, 80).unwrap_or_default();
        let mut answer = Answer {
            to: p.author.clone(),
            wish: r.id.clone(),
            asked: r.at,
            events: Vec::new(),
            pages: Vec::new(),
            model: model.name.clone(),
            problem: None,
        };
        match agent::visit(app, model, &url, &venue, memory).await {
            Ok(found) if found.candidates.is_empty() => {
                answer.problem = Some(ReadError::Nothing.to_string());
            }
            Ok(found) => (answer.events, answer.pages) = (found.candidates, found.pages),
            // Our problem, not theirs: somebody else may answer, or we do later.
            Err(ReadError::Budget(_) | ReadError::Model(_) | ReadError::Away(_)) => break,
            Err(e) => answer.problem = Some(e.to_string()),
        }
        while serde_json::to_string(&answer)?.len() > happenings_index::MAX_ANSWER - 4096 {
            let half = answer.events.len() / 2;
            answer.events.truncate(half);
        }
        tracing::info!("read {url} for {}: {} events", p.name, answer.events.len());
        // Not before the wish, whatever the two clocks say.
        let at = Utc::now().max(r.at);
        let short: String = p.author.chars().take(16).collect();
        let id = format!("answer/{short}/{}", r.id);
        if let Err(e) = say(app, index, &id, at, Body::Answer(Box::new(answer))).await {
            tracing::warn!("answer for {}: {e}", p.name);
            break;
        }
    }
    Ok(())
}
