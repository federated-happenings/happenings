//! One job per event: what does its own page say (ADR 0025)?
//!
//! It starts at the stored event, so it does not matter whether a venue, a tour or another
//! instance brought it. What others have found out is taken first, after a look at the page.
//! Only then our own model is asked.

use crate::agent::Share;
use crate::progress::{Claim, Kind, Step};
use crate::reader::{Period, ReadError, PAUSE};
use crate::{agent, network, picture, publish, tour, App};
use chrono::{DateTime, Duration, Utc};
use happenings_core::{web_url, Details, SchemaType, Slot, Stock};
use happenings_extract_llm::{details, Page};
use happenings_network::{self as net, Body, Passed};
use happenings_store::{EventRow, Research, PEER};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration as Wait;
use url::Url;

/// Nothing to do: look again after this.
const IDLE: Wait = Wait::from_secs(10);
/// The model does not answer. A computer at home may be switched off for the night.
const OUTAGE: Wait = Wait::from_secs(300);
/// When an event has its next turn after an outage. Others come first, so that no event can
/// hold up the rest.
const BACK_HOURS: i64 = 1;
/// Tries before a job counts as failed.
const TRIES: i64 = 3;
/// So many names are a line-up with hours.
const LONG: usize = 3;

/// How a job ended this time.
enum End {
    /// What it says, who found out, hash of the page, where the page leads, and whether anybody
    /// has looked for a poster.
    Done(Box<Details>, Option<String>, String, String, bool),
    /// Not now: when, and why.
    Later(DateTime<Utc>, String),
    /// Something may be broken for a moment: a few more tries.
    Again(String),
    Failed(String),
    /// Our problem, not the event's.
    Outage(String),
}

/// Does the next job, if there is one. Returns how long to rest.
pub async fn next(app: &App) -> anyhow::Result<Wait> {
    for id in app.store.due_research(Utc::now()).await? {
        let Some(claim) = app.researching.claim(id) else {
            continue;
        };
        // Another worker may have finished it since we asked.
        if !app.store.due_research(Utc::now()).await?.contains(&id) {
            continue;
        }
        let Some(event) = app.store.event(id).await? else {
            continue;
        };
        let url = event.url.clone().unwrap_or_default();
        let before = app.store.research(id).await?.filter(|r| r.url == url);
        let mut slots = Vec::new();
        let mut end = look_into(app, &event, &url, before.as_ref(), &claim, &mut slots).await?;
        if let End::Done(d, ..) = &mut end {
            bill(d, slots, &event);
        }
        let rest = match end {
            End::Outage(_) => OUTAGE,
            End::Later(..) => PAUSE,
            _ => {
                app.count(Kind::Event).await;
                PAUSE
            }
        };
        keep(app, &event, url, before, end).await?;
        return Ok(rest);
    }
    Ok(IDLE)
}

/// What a recipe read counts more than what a model did. Another date on the same page has the
/// names, but not the hours.
fn bill(d: &mut Details, slots: Vec<Slot>, event: &EventRow) {
    if !slots.is_empty() {
        d.lineup.clear();
        for s in &slots {
            let known = |n: &String| n.to_lowercase() == s.name.to_lowercase();
            if !d.lineup.iter().any(known) {
                d.lineup.push(s.name.clone());
            }
        }
        d.slots = slots;
    }
    Slot::fit(&mut d.slots, event.start_date, event.end_date);
}

/// Clubs tell the hours of a long line-up only shortly before (ADR 0072): the next look at one, if
/// there is any left.
fn late(event: &EventRow, names: usize, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let loud = event.kind().stock() == Some(Stock::Loud) && !event.is_run();
    let looks = [72, 36, 6].map(|h| event.start_date - Duration::hours(h));
    let next = looks.into_iter().find(|t| *t > now);
    next.filter(|_| loud && names >= LONG)
}

/// Festivals say who plays and when tickets are sold bit by bit, the line-up sometimes two
/// days before. So their pages are read again.
fn again(event: &EventRow, now: DateTime<Utc>) -> DateTime<Utc> {
    if event.kind() != SchemaType::Festival {
        // Only a poster nobody has looked at yet.
        return now + Duration::days(7);
    }
    let hours = match (event.start_date - now).num_days() {
        ..=4 => 6,
        5..=14 => 24,
        _ => 24 * 7,
    };
    now + Duration::hours(hours)
}

async fn keep(
    app: &App,
    event: &EventRow,
    url: String,
    before: Option<Research>,
    end: End,
) -> anyhow::Result<()> {
    let now = Utc::now();
    let tries = before.as_ref().map_or(0, |r| r.tries);
    if let (Some(mut r), false) = (
        before.filter(|r| r.state == "done"),
        matches!(end, End::Done(..)),
    ) {
        // What we know stays, whatever is wrong with the page today.
        let (at, why, over) = match end {
            End::Later(at, why) => (at, why, false),
            End::Outage(why) => (now + Duration::hours(BACK_HOURS), why, false),
            End::Again(why) | End::Failed(why) => (again(event, now), why, true),
            End::Done(..) => unreachable!("is told apart above"),
        };
        r.next_at = at;
        // Whoever asked for it wants to know.
        if r.again {
            r.note = why;
            r.again = !over;
        }
        app.store.save_research(&r).await?;
        return Ok(());
    }
    let mut r = Research {
        event_id: event.id,
        url,
        state: "waiting".into(),
        note: String::new(),
        tries,
        next_at: now,
        changed_at: now,
        description: None,
        genres: String::new(),
        source: String::new(),
        model: None,
        raw_hash: String::new(),
        via: None,
        links: String::new(),
        sales: String::new(),
        lineup: String::new(),
        poster: String::new(),
        again: false,
        slots: String::new(),
        late: false,
    };
    match end {
        End::Done(d, via, raw_hash, links, looked) => {
            let d = *d;
            app.store.learn_lineup(event.id, &d.lineup).await?;
            if let Some(start) = d.start {
                app.store.learn_start(event.id, start).await?;
            }
            r.next_at = again(event, now);
            if raw_hash.is_empty() && app.model().is_some() {
                // The model has not seen it yet.
                r.next_at = now + Duration::days(1);
            }
            if let Some(next) = late(event, d.lineup.len(), now) {
                r.late = true;
                // The other reasons for another look are in `again`.
                let other = event.kind() == SchemaType::Festival || !looked && d.poster.is_none();
                r.next_at = if other { next.min(r.next_at) } else { next };
            }
            if !d.slots.is_empty() {
                r.slots = serde_json::to_string(&d.slots)?;
            }
            r.lineup = d.lineup.join("\n");
            if !d.sales.is_empty() {
                r.sales = serde_json::to_string(&d.sales)?;
            }
            r.poster = match &d.poster {
                Some(p) => serde_json::to_string(p)?,
                None if looked => "-".into(),
                None => String::new(),
            };
            if d.description.is_none()
                && d.genres.is_empty()
                && d.sales.is_empty()
                && d.lineup.is_empty()
                && d.start.is_none()
            {
                r.note = "Auf der Seite steht nicht mehr".into();
            }
            r.state = "done".into();
            r.description = d.description;
            r.genres = d.genres.join("\n");
            r.source = d.source;
            r.model = d.model;
            (r.via, r.raw_hash, r.links) = (via, raw_hash, links);
        }
        End::Later(at, why) => (r.next_at, r.note) = (at, why),
        End::Outage(why) => {
            r.next_at = now + Duration::hours(BACK_HOURS);
            r.note = why;
        }
        End::Again(why) if tries + 1 < TRIES => {
            r.tries = tries + 1;
            r.next_at = now + Duration::hours(6);
            r.note = why;
        }
        End::Again(why) | End::Failed(why) => {
            r.state = "failed".into();
            r.note = why;
        }
    }
    app.store.save_research(&r).await?;
    Ok(())
}

async fn look_into(
    app: &App,
    event: &EventRow,
    url: &str,
    before: Option<&Research>,
    claim: &Claim,
    slots: &mut Vec<Slot>,
) -> anyhow::Result<End> {
    let Some(address) = web_url(url).and_then(|u| Url::parse(&u).ok()) else {
        return Ok(End::Failed("Der Link zur Eventseite ist keiner".into()));
    };
    let known = before.filter(|r| r.state == "done");
    // Then neither another date nor what we know already is an answer.
    let asked = known.is_some_and(|r| r.again);
    let twin = app.store.twin(event.id, url, &event.title).await?;
    let twin = twin.filter(|_| !asked);
    // Another date may have been read long ago, and this one has its turn for a reason.
    let anew = event.kind() == SchemaType::Festival || known.is_some();
    let twin = twin.filter(|t| !anew || Utc::now() - t.changed_at < Duration::hours(5));
    if let Some(twin) = twin {
        return Ok(End::Done(
            Box::new(twin.details()),
            twin.via,
            twin.raw_hash,
            twin.links,
            !twin.poster.is_empty(),
        ));
    }
    let mut offers = app.store.offered(event.id).await?;
    if offers.is_empty() {
        offers = ask_index(app, &address, &event.title).await?;
    }
    let tomorrow = Utc::now() + Duration::days(1);
    // What is used up, if there is nothing left for this.
    let mut spent = None;
    let model = app.model();
    if let Some(model) = &model {
        spent = agent::used_up(app, model, Share::Details).await?;
    }
    let room = model.is_some() && spent.is_none();
    // A recipe needs neither a model nor others.
    if offers.is_empty() && !app.reader.knows_lineup(&address) {
        let readers = app.store.readers(event.id).await?;
        if before.is_none() && readers.iter().all(|(kind, ..)| kind == PEER) {
            // Whoever told us is probably reading the page right now.
            let why = "Vielleicht liest das gerade die Instanz, von der es kommt";
            return Ok(End::Later(tomorrow, why.into()));
        }
        if model.is_none() {
            let why = "Wartet auf ein Sprachmodell oder eine Instanz, die es schon weiß";
            return Ok(End::Later(tomorrow, why.into()));
        }
        if let Some(period) = spent {
            return Ok(out_of_questions(app, period));
        }
    }

    claim.step(Step::Opening);
    let page = match app.reader.allowed_page(address).await {
        Ok((url, html)) => {
            if event.spot().is_some() {
                tour::move_in(app, event, app.reader.declared(&url, &html)).await?;
            }
            *slots = app.reader.lineup(&url, &html);
            Page::of(url, &html)
        }
        Err(e @ ReadError::Unreachable(_)) => return Ok(End::Again(e.to_string())),
        Err(e @ ReadError::Status(500..)) => return Ok(End::Again(e.to_string())),
        Err(e) => return Ok(End::Failed(e.to_string())),
    };
    if page.text.len() < 80 {
        return Ok(End::Failed(ReadError::Empty.to_string()));
    }
    if !details::about(&event.title, &page) {
        let why = "Auf der verlinkten Seite steht dieses Event nicht";
        return Ok(End::Failed(why.into()));
    }
    let raw_hash = agent::fingerprint([page.text.as_str()].into_iter());
    if let Some(r) = known.filter(|r| r.raw_hash == raw_hash && !asked) {
        let (mut d, mut looked) = (r.details(), !r.poster.is_empty());
        if !looked {
            (d, looked) = with_poster(app, event, &page, d, room, claim).await;
        }
        let links = r.links.clone();
        return Ok(End::Done(
            Box::new(d),
            r.via.clone(),
            raw_hash,
            links,
            looked,
        ));
    }
    // Hours that came late are no reason to ask a model again.
    if let Some(r) = known.filter(|r| !r.raw_hash.is_empty() && !slots.is_empty() && !asked) {
        let (d, looked) = match r.poster.is_empty() {
            true => with_poster(app, event, &page, r.details(), room, claim).await,
            false => (r.details(), true),
        };
        let (via, links) = (r.via.clone(), r.links.clone());
        return Ok(End::Done(Box::new(d), via, raw_hash, links, looked));
    }
    let elsewhere = page.links.iter().filter(|l| l.host() != page.url.host());
    let links: Vec<&str> = elsewhere.map(Url::as_str).take(60).collect();
    let links = links.join("\n");
    for (offer, who) in offers {
        let known = details::confirm(offer, &page, app.config.tz);
        let festive = !known.sales.is_empty() || !known.lineup.is_empty();
        if known.description.is_some() || !known.genres.is_empty() || festive {
            let (d, looked) = with_poster(app, event, &page, known, room, claim).await;
            return Ok(End::Done(Box::new(d), Some(who), raw_hash, links, looked));
        }
    }
    if !slots.is_empty() && !room {
        // Who plays is worth more than waiting. An empty hash has the model asked later.
        let d = known.map(Research::details).unwrap_or_default();
        let looked = d.poster.is_some();
        return Ok(End::Done(Box::new(d), None, String::new(), links, looked));
    }
    let Some(model) = &model else {
        let why = "Was andere Instanzen wissen, steht nicht auf der Seite";
        return Ok(End::Later(tomorrow, why.into()));
    };
    if let Some(period) = spent {
        return Ok(out_of_questions(app, period));
    }
    let venue = app.store.venue(&event.venue_id).await?.unwrap_or_default();
    let text = page.pieces(model.window).into_iter().next();
    let question = details::question(
        &event.title,
        event.start_date.with_timezone(&app.config.tz).date_naive(),
        &venue.name,
        page.url.as_str(),
        !slots.is_empty(),
        &text.unwrap_or_default(),
    );
    let reply = match agent::ask_details(app, model, &question, &event.venue_id, claim).await {
        Ok(reply) => {
            app.misses.store(0, Relaxed);
            reply
        }
        Err(ReadError::Budget(period)) => return Ok(out_of_questions(app, period)),
        // The first failure may be about this event. If the next one fails, too, it is the model.
        Err(e) if app.misses.fetch_add(1, Relaxed) == 0 => return Ok(End::Again(e.to_string())),
        Err(e) => return Ok(End::Outage(e.to_string())),
    };
    Ok(match details::answer(&reply, &page, app.config.tz) {
        Some(mut d) => {
            d.model = Some(model.name.clone());
            // A poster that was looked at is not what they asked about.
            d.poster = known.filter(|_| asked).and_then(|r| r.details().poster);
            let (d, looked) = with_poster(app, event, &page, d, true, claim).await;
            End::Done(Box::new(d), None, raw_hash, links, looked)
        }
        None => End::Again("Das Sprachmodell hat nichts Brauchbares geantwortet".into()),
    })
}

/// Looks at the poster on the page and lets the model propose one of ours (ADR 0031). Whatever
/// goes wrong here is no reason to lose what the page says: then it is tried again in a week.
/// Returns whether anybody has looked.
async fn with_poster(
    app: &App,
    event: &EventRow,
    page: &Page,
    mut d: Details,
    room: bool,
    claim: &Claim,
) -> (Details, bool) {
    if d.poster.is_some() {
        return (d, true);
    }
    let (Some(model), true) = (app.model(), room) else {
        return (d, false);
    };
    for url in page.posters(&event.title) {
        let Ok(Some(picture)) = picture::fetch(app, url).await else {
            continue;
        };
        return match agent::ask_poster(app, &model, &picture, &event.venue_id, claim).await {
            Ok(print) => {
                d.poster = print;
                (d, true)
            }
            Err(e) => {
                tracing::info!("poster of {}: {e}", event.id);
                (d, false)
            }
        };
    }
    (d, true)
}

fn out_of_questions(app: &App, period: Period) -> End {
    End::Later(agent::renewed(app, period), period.used_up().into())
}

/// Has anybody on our index read this page? Only its public address is told.
async fn ask_index(app: &App, page: &Url, title: &str) -> anyhow::Result<Vec<(Details, String)>> {
    let Some(index) = publish::index(app).await? else {
        return Ok(Vec::new());
    };
    // Addresses at home are nobody's business.
    let public = matches!(page.host(), Some(url::Host::Domain(d)) if d.contains('.') && !d.ends_with(".local"));
    if !public && !app.config.allow_private {
        return Ok(Vec::new());
    }
    let mut ask = Url::parse(&format!("{index}/net/v1/details"))?;
    ask.query_pairs_mut().append_pair("url", page.as_str());
    let list = match app.reader.text(ask.as_str(), None).await {
        Ok(Some((list, _))) => list,
        Ok(None) => return Ok(Vec::new()),
        // An older index does not know this address.
        Err(e) => {
            tracing::debug!("{ask}: {e}");
            return Ok(Vec::new());
        }
    };
    let me = network::identity(app).await?.key();
    let list: Vec<Passed> = serde_json::from_str(&list).unwrap_or_default();
    Ok(list
        .into_iter()
        .filter(|p| p.author != me)
        .filter_map(|p| {
            let Body::Event { event, .. } = p.signed.open(&p.author).ok()?.body else {
                return None;
            };
            let e = net::accept_event(*event, Utc::now())?;
            let same = e.title.to_lowercase() == title.to_lowercase();
            let who = net::line(&p.name, 60).unwrap_or_else(|| "Ohne Namen".into());
            Some((e.details.filter(|_| same)?, who))
        })
        .collect())
}
