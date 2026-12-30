//! Events that may be there twice (ADR 0032): finds pairs, lets the model compare them, and
//! merges or keeps apart. What it cannot tell stays two (ADR 0065).

use crate::agent::Share;
use crate::progress::Kind;
use crate::reader::{ReadError, PAUSE};
use crate::{agent, judge, publish, App};
use chrono::{Duration, Utc};
use happenings_extract_llm::doubles::{self, Entry, Verdict};
use happenings_store::{EventRow, Pair, Verdict as Note, PERSON};
use std::time::Duration as Wait;

/// Between two looks at all events.
const IDLE: Wait = Wait::from_secs(300);
/// Useless answers before it stays two.
const TRIES: i64 = 3;
/// What the model decided, for people.
const SAME: &str = "Dasselbe Event";
const TWO: &str = "Zwei Events";

/// Asks about the next pair, if there is one. Returns how long to rest.
pub async fn next(app: &App) -> anyhow::Result<Wait> {
    {
        let _one_at_a_time = app.reading.lock().await;
        app.store.find_pairs(Utc::now()).await?;
    }
    let Some(model) = app.model() else {
        return Ok(IDLE);
    };
    // One look serves for all that wait now.
    let mut merged = false;
    for p in app.store.open_pairs().await? {
        // From before the model had the last word. What a person wants to say themselves stays.
        if p.state == "unsure" && p.decided_by.as_deref() != Some(PERSON) {
            let _one_at_a_time = app.reading.lock().await;
            stay_two(app, &p, &model.name, &p.note).await?;
            continue;
        }
        if p.state != "open" || p.next_at > Utc::now() {
            continue;
        }
        if let Some(period) = agent::used_up(app, &model, Share::Details).await? {
            let next_at = agent::renewed(app, period);
            app.store.save_pair(&Pair { next_at, ..p }).await?;
            continue;
        }
        // One of them may be gone since, or somebody has decided.
        if app.store.pair(p.a, p.b).await?.as_ref() != Some(&p) {
            continue;
        }
        match compare(app, &model, p).await? {
            Some(true) => merged = true,
            Some(false) => {}
            // The model is away. Later.
            None => break,
        }
        tokio::time::sleep(PAUSE).await;
    }
    if merged {
        publish::publish(app).await?;
    }
    Ok(IDLE)
}

/// Asks about one pair and does what the answer says. `None`: no answer. `true`: it is one now.
async fn compare(app: &App, model: &agent::Model, mut p: Pair) -> anyhow::Result<Option<bool>> {
    let (Some(a), Some(b)) = (app.store.event(p.a).await?, app.store.event(p.b).await?) else {
        return Ok(Some(false));
    };
    let page = format!("/event/{}", a.id);
    let _at_work = app.bench.begin(Kind::Double, &a.title, page);
    app.count(Kind::Double).await;
    let (a, b) = (entry(app, &a).await?, entry(app, &b).await?);
    let reply = match agent::ask_same(app, model, &a, &b).await {
        Ok(reply) => reply,
        Err(e) => {
            p.next_at = match e {
                ReadError::Budget(period) => agent::renewed(app, period),
                _ => Utc::now() + Duration::hours(1),
            };
            tracing::info!("pair {} and {}: {e}", p.a, p.b);
            app.store.save_pair(&p).await?;
            return Ok(None);
        }
    };
    let _one_at_a_time = app.reading.lock().await;
    // Somebody may have been faster, or one is another event by now.
    if app.store.pair(p.a, p.b).await?.as_ref() != Some(&p) {
        return Ok(Some(false));
    }
    match doubles::answer(&reply, &a, &b) {
        Some((Verdict::Same, why)) => {
            let kept = app.store.merge(p.a, p.b, &model.name, &why).await?;
            tracing::info!("„{}“ and „{}“ are one: {why}", a.title, b.title);
            if let Some(id) = kept {
                let note = Note {
                    other: if id == p.a { p.b } else { p.a },
                    answer: SAME.into(),
                    reason: why,
                    ..judge::blank(judge::DOUBLE, id, &model.name)
                };
                app.store.save_verdict(&note).await?;
            }
            return Ok(Some(kept.is_some()));
        }
        // A duplicate is a nuisance, but a wrong merger hides an event.
        Some((Verdict::Two | Verdict::Unsure, why)) => {
            stay_two(app, &p, &model.name, &why).await?;
        }
        None => {
            p.tries += 1;
            p.next_at = Utc::now() + Duration::hours(1);
            match p.tries >= TRIES {
                true => stay_two(app, &p, &model.name, "").await?,
                false => app.store.save_pair(&p).await?,
            }
        }
    }
    Ok(Some(false))
}

/// The model keeps them apart, and says so. Whoever calls this must be alone with matching.
async fn stay_two(app: &App, p: &Pair, model: &str, why: &str) -> anyhow::Result<()> {
    app.store.keep_apart(p.a, p.b, model, why).await?;
    let note = Note {
        other: p.b,
        answer: TWO.into(),
        reason: match why {
            "" => "Das Sprachmodell war nicht sicher.".into(),
            why => why.into(),
        },
        ..judge::blank(judge::DOUBLE, p.a, model)
    };
    Ok(app.store.save_verdict(&note).await?)
}

async fn entry(app: &App, e: &EventRow) -> anyhow::Result<Entry> {
    let venue = app.store.venue(&e.venue_id).await?.unwrap_or_default();
    let read = app.store.research(e.id).await?;
    let read = read.filter(|r| r.state == "done" && Some(&r.url) == e.url.as_ref());
    let sources = app.store.observations(e.id).await?;
    Ok(Entry {
        title: e.title.clone(),
        start: e.start_date,
        all_day: e.all_day,
        until: e.end_date.filter(|_| e.is_run()),
        venue: venue.name,
        kind: e.kind().as_str().into(),
        artists: e.artists.iter().map(|a| a.name.clone()).collect(),
        price: e.price.clone(),
        description: e
            .description
            .clone()
            .or_else(|| read.and_then(|r| r.description)),
        url: e.url.clone(),
        source: sources
            .into_iter()
            .next()
            .map_or(String::new(), |o| o.source),
    })
}

/// Somebody says that these are the same. Returns the event that is left.
pub async fn unite(app: &App, a: i64, b: i64) -> anyhow::Result<Option<i64>> {
    let kept = {
        let _one_at_a_time = app.reading.lock().await;
        app.store
            .forget_verdict(judge::DOUBLE, a.min(b), a.max(b))
            .await?;
        app.store.merge(a, b, PERSON, "").await?
    };
    tell(app);
    Ok(kept)
}

/// Somebody says that these are two.
pub async fn keep_apart(app: &App, a: i64, b: i64) -> anyhow::Result<()> {
    let _one_at_a_time = app.reading.lock().await;
    app.store
        .forget_verdict(judge::DOUBLE, a.min(b), a.max(b))
        .await?;
    Ok(app.store.keep_apart(a, b, PERSON, "").await?)
}

/// Somebody says that a source means another event. Returns the new one.
pub async fn separate(app: &App, event: i64, observation: i64) -> anyhow::Result<Option<i64>> {
    let new = {
        let _one_at_a_time = app.reading.lock().await;
        let new = app.store.split(event, observation, PERSON).await?;
        if let Some(new) = new {
            app.store.forget_verdict(judge::DOUBLE, event, new).await?;
        }
        new
    };
    tell(app);
    Ok(new)
}

fn tell(app: &App) {
    let app = app.clone();
    tokio::spawn(async move {
        if let Err(e) = publish::publish(&app).await {
            tracing::error!("index: {e:#}");
        }
    });
}

/// How well does the model tell pairs apart? Prints every mistake and the numbers.
pub async fn test(app: &App) -> anyhow::Result<()> {
    let Some(model) = app.model() else {
        anyhow::bail!("there is no language model");
    };
    let samples = doubles::samples(app.config.tz);
    let (mut right, mut wrong, mut missed, mut unsure) = (0, 0, 0, 0);
    for s in &samples {
        let reply = agent::ask_same(app, &model, &s.a, &s.b).await?;
        let (verdict, why) =
            doubles::answer(&reply, &s.a, &s.b).unwrap_or((Verdict::Unsure, "no answer".into()));
        let word = match (verdict, s.same) {
            (Verdict::Same, true) | (Verdict::Two, false) => {
                right += 1;
                continue;
            }
            (Verdict::Same, false) => {
                wrong += 1;
                "WRONGLY ONE"
            }
            (Verdict::Two, true) => {
                missed += 1;
                "missed"
            }
            (Verdict::Unsure, _) => {
                unsure += 1;
                "unsure"
            }
        };
        println!("{word}: {} / {}: {why}", s.a.title, s.b.title);
    }
    println!(
        "{}: {} pairs, {right} right, {wrong} wrongly made one, {missed} missed, {unsure} unsure",
        model.name,
        samples.len()
    );
    Ok(())
}
