//! Notifications on phones and computers (ADR 0060): what is worth one, and getting it there.
//! A sale, something that is cancelled or has a new date, friends who go. The reminders of
//! `reminders.rs` come this way, too, for whoever wants them.

use crate::present::{Person, World};
use crate::reminders::{self, AWAKE};
use crate::{labels, App};
use anyhow::Context;
use base64::prelude::{Engine, BASE64_STANDARD};
use chrono::{DateTime, Duration, Timelike, Utc};
use chrono_tz::Tz;
use happenings_core::Answer;
use happenings_output_push::{seal, Reader, Sender};
use happenings_store::{CountedOn, EventRow, Profile, PushDevice};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use url::Url;

/// So long before a sale begins somebody can get ready.
const GET_READY: i64 = 15;
/// If nobody was told in time, it still helps for a while.
const JUST_BEGUN: i64 = 30;
/// A friend can change their mind, or keep it to themselves, before anybody hears of it.
const SECOND_THOUGHTS: i64 = 10;
/// A yes older than this is no news, for example if somebody has just become a friend.
const FRESH: i64 = 24;
/// Changes to something this soon also come at night.
const SOON: i64 = 4;
/// More at once become one.
const MOST: usize = 3;
/// So much of a text is shown at best.
const LETTERS: usize = 300;

/// Where the browsers people use have their messages delivered. Nothing goes anywhere else, or
/// a member could make this server knock wherever they like.
const SERVICES: [&str; 5] = [
    "fcm.googleapis.com",
    "jmt17.google.com",
    "push.apple.com",
    "push.services.mozilla.com",
    "notify.windows.com",
];

/// What to write down once somebody was told.
#[derive(Debug, Clone, PartialEq)]
pub enum After {
    /// A line of `reminded`.
    Told(i64, String),
    /// How they know the event now. `None`: they do not want to go any more.
    Knows(i64, Option<CountedOn>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// Within this instance.
    pub path: String,
    /// A newer one with the same tag takes its place.
    pub tag: String,
    pub urgent: bool,
    pub after: Vec<After>,
}

/// What there is to do for one person.
#[derive(Debug, Default)]
pub struct Due {
    pub notices: Vec<Notice>,
    /// Nothing to say, only to write down.
    pub quietly: Vec<After>,
}

/// "Hinterhof-Session, Hof, Do 14.1., 20:00"
fn line(e: &EventRow, at: &str, tz: Tz) -> String {
    let when = labels::moment(e.start_date, e.all_day || e.is_run(), tz);
    let all = [e.title.as_str(), at, when.as_str()];
    let all: Vec<_> = all.into_iter().filter(|s| !s.is_empty()).collect();
    all.join(", ")
}

/// Another day, or clearly another time. Of what runs for weeks nobody waits for the first day.
fn moved(old: &CountedOn, e: &EventRow, tz: Tz) -> bool {
    if e.is_run() {
        return false;
    }
    let day = |t: DateTime<Utc>| t.with_timezone(&tz).date_naive();
    let times = !old.all_day && !e.all_day;
    let apart = (old.start_date - e.start_date).abs() >= Duration::minutes(15);
    day(old.start_date) != day(e.start_date) || times && apart
}

/// Compares what somebody counts on with how it is now.
fn change(
    person: &Person,
    e: &EventRow,
    at: &str,
    old: Option<&CountedOn>,
    tz: Tz,
) -> (Option<Notice>, Option<After>) {
    let answer = person.answer(e.id);
    let wants = matches!(answer, Answer::Yes | Answer::Maybe) || person.tickets.contains(&e.id);
    let now = CountedOn {
        start_date: e.start_date,
        all_day: e.all_day,
        cancelled: e.cancelled(),
    };
    let knows = After::Knows(e.id, wants.then_some(now));
    let Some(old) = old else {
        return (None, wants.then_some(knows));
    };
    let off = now.cancelled && !old.cancelled;
    let moved = !now.cancelled && moved(old, e, tz);
    // Whoever entered it knows, and whoever said no does not mind.
    let theirs = e.profile_id == Some(person.profile.id);
    let hears = person.profile.settings.push.changes && !theirs && answer != Answer::No;
    if hears && (off || moved) {
        let was = labels::moment(old.start_date, old.all_day || e.is_run(), tz);
        let title = if off { "Abgesagt" } else { "Neuer Termin" };
        let body = match off {
            true => format!("{} fällt aus.", line(e, at, tz)),
            false => format!("{} statt {was}.", line(e, at, tz)),
        };
        let notice = Notice {
            title: title.into(),
            body,
            path: format!("/event/{}", e.id),
            tag: format!("change-{}", e.id),
            urgent: true,
            after: vec![knows],
        };
        return (Some(notice), None);
    }
    (None, (!wants || *old != now).then_some(knows))
}

/// The sale begins in a moment.
fn begins(person: &Person, e: &EventRow, at: &str, now: DateTime<Utc>, tz: Tz) -> Option<Notice> {
    let s = person.sale(e, now)?;
    let near = s.start < now + Duration::minutes(GET_READY)
        && s.start > now - Duration::minutes(JUST_BEGUN);
    let start = s.start.timestamp();
    (near && !s.all_day).then(|| Notice {
        title: "Gleich gibt es Karten".into(),
        body: format!("{}, {at}: {}.", e.title, labels::sale(s, now, tz)),
        path: format!("/event/{}", e.id),
        tag: format!("sale-{}", e.id),
        urgent: true,
        after: vec![
            After::Told(e.id, format!("begins:{start}")),
            // The one two days before has nothing to add now.
            After::Told(e.id, format!("sale:{start}")),
        ],
    })
}

/// What to tell this person now. Separate from sending, so it can be tested.
pub async fn due(app: &App, p: &Profile, now: DateTime<Utc>) -> anyhow::Result<Due> {
    let tz = app.config.tz;
    let about = p.settings.push.clone();
    let awake = AWAKE.contains(&now.with_timezone(&tz).hour());
    let known = app.store.reminded(p.id).await?;
    let known: HashSet<(i64, &str)> = known.iter().map(|k| (k.0, k.1.as_str())).collect();
    let counted = app.store.counted_on(p.id).await?;
    let world = World::load(app, Some(p.id)).await?;
    let person = Person::load(app, p.clone()).await?;
    let mut out = Due::default();

    // Only what they may see: the store asks friends and circles (ADR 0050, 0051).
    let mut friends: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
    if about.friends {
        for g in app.store.company(p.id, now).await? {
            let old = now - g.answered_at;
            let news = old >= Duration::minutes(SECOND_THOUGHTS) && old < Duration::hours(FRESH);
            if news && !known.contains(&(g.event_id, &format!("goes:{}", g.friend_id))) {
                let there = friends.entry(g.event_id).or_default();
                there.push((g.friend_id, g.name));
            }
        }
    }
    for e in &world.events {
        let at = world.place(e).map(|v| v.name.as_str()).unwrap_or_default();
        let old = counted.get(&e.id);
        let (notice, quietly) = change(&person, e, at, old, tz);
        out.quietly.extend(quietly);
        if let Some(n) = notice {
            let first = old.map_or(e.start_date, |o| o.start_date.min(e.start_date));
            if awake || first < now + Duration::hours(SOON) {
                out.notices.push(n);
            }
        }
        if !awake {
            continue;
        }
        if about.sales {
            out.notices.extend(begins(&person, e, at, now, tz));
        }
        let over = !e.is_run() && e.start_date < now;
        let there = friends.remove(&e.id).unwrap_or_default();
        let minds = person.answer(e.id) == Answer::No || person.hides(e);
        if !there.is_empty() && !minds && !over && !e.cancelled() {
            let names: Vec<&str> = there.iter().map(|f| f.1.as_str()).collect();
            let told = |f: &(i64, String)| After::Told(e.id, format!("goes:{}", f.0));
            out.notices.push(Notice {
                title: labels::company(&names),
                body: line(e, at, tz),
                path: format!("/event/{}", e.id),
                tag: format!("goes-{}", e.id),
                urgent: false,
                after: there.iter().map(told).collect(),
            });
        }
    }
    if awake {
        for r in reminders::all(&world, &person, tz, now) {
            let sale = r.what.starts_with("sale:");
            if !(if sale { about.sales } else { about.more }) {
                continue;
            }
            let title = match &r.what {
                _ if sale => "Vorverkauf",
                w if w.starts_with("ends:") => "Letzte Tage",
                _ => "Etwas Neues",
            };
            out.notices.push(Notice {
                title: title.into(),
                body: r.text,
                path: format!("/event/{}", r.event),
                tag: format!("{}-{}", if sale { "sale" } else { "more" }, r.event),
                urgent: false,
                after: vec![After::Told(r.event, r.what)],
            });
        }
    }
    // The first key names a notice, the others are what it covers as well.
    let mut said: HashSet<(i64, String)> = HashSet::new();
    out.notices.retain(|n| {
        if let Some(After::Told(e, what)) = n.after.first() {
            if known.contains(&(*e, what)) || said.contains(&(*e, what.clone())) {
                return false;
            }
        }
        said.extend(n.after.iter().filter_map(|a| match a {
            After::Told(e, what) => Some((*e, what.clone())),
            After::Knows(..) => None,
        }));
        true
    });
    out.notices = together(out.notices);
    Ok(out)
}

/// Nobody wants a phone that buzzes ten times in a row.
fn together(all: Vec<Notice>) -> Vec<Notice> {
    if all.len() <= MOST {
        return all;
    }
    let lines = all.iter().take(MOST);
    let mut lines: Vec<_> = lines.map(|n| format!("{}: {}", n.title, n.body)).collect();
    lines.push(format!("und {} weitere", all.len() - MOST));
    vec![Notice {
        title: format!("{} Neuigkeiten", all.len()),
        body: lines.join("\n"),
        path: "/dabei".into(),
        tag: "news".into(),
        urgent: all.iter().any(|n| n.urgent),
        after: all.into_iter().flat_map(|n| n.after).collect(),
    }]
}

#[derive(Debug, thiserror::Error)]
pub enum PushError {
    /// Nobody will ever read this there again.
    #[error("the browser is gone")]
    Gone,
    #[error("push service: {0}")]
    Refused(String),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// Signatures by push service, with the time they end. Apple wants the same one for an hour.
#[derive(Default)]
pub struct Signatures(Mutex<HashMap<String, (i64, String)>>);

const KEY: &str = "push_key";

pub async fn sender(app: &App) -> anyhow::Result<Sender> {
    if app.store.instance(KEY).await?.is_none() {
        let drawn = BASE64_STANDARD.encode(Sender::draw()?);
        app.store.keep_instance(KEY, &drawn).await?;
    }
    let kept = app.store.instance(KEY).await?.context("no push key")?;
    Ok(Sender::read(&BASE64_STANDARD.decode(kept)?)?)
}

/// The address of a push service we know.
pub fn service(app: &App, endpoint: &str) -> Option<Url> {
    let url = Url::parse(endpoint).ok()?;
    if app.config.allow_private {
        return Some(url);
    }
    let host = url.host_str()?;
    let known = SERVICES.iter().any(|s| {
        host.strip_suffix(s)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    });
    let plain = url.scheme() == "https" && url.port().is_none() && url.username().is_empty();
    (known && plain && endpoint.len() < 2000).then_some(url)
}

async fn signature(app: &App, service: &Url, now: DateTime<Utc>) -> anyhow::Result<String> {
    let origin = service.origin().ascii_serialization();
    let kept = |all: &HashMap<String, (i64, String)>| {
        let (until, signed) = all.get(&origin)?;
        (*until > now.timestamp() + 3600).then(|| signed.clone())
    };
    let lock = || {
        app.push_signatures
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    };
    if let Some(s) = kept(&lock()) {
        return Ok(s);
    }
    let until = now.timestamp() + 12 * 3600;
    let sender = sender(app).await?;
    let signed = sender.sign(&origin, &app.config.public_url, until)?;
    lock().insert(origin, (until, signed.clone()));
    Ok(signed)
}

fn short(s: &str) -> String {
    match s.chars().count() > LETTERS {
        true => s.chars().take(LETTERS).chain(['…']).collect(),
        false => s.into(),
    }
}

/// Hands one notice to the push service of one browser.
pub async fn send(app: &App, to: &PushDevice, n: &Notice) -> Result<(), PushError> {
    let now = Utc::now();
    let url = service(app, &to.endpoint).ok_or(PushError::Gone)?;
    let message = serde_json::json!({
        "title": short(&n.title), "body": short(&n.body), "path": n.path, "tag": n.tag,
    });
    let reader = Reader::new(&to.p256dh, &to.auth).map_err(|_| PushError::Gone)?;
    let body = seal(&reader, message.to_string().as_bytes()).map_err(anyhow::Error::from)?;
    let signed = signature(app, &url, now).await?;
    let sent = app.reader.http().post(url);
    let sent = sent
        .header("TTL", if n.urgent { "14400" } else { "86400" })
        .header("Urgency", if n.urgent { "high" } else { "normal" })
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .header("Authorization", signed)
        .body(body);
    let done = match sent.send().await.map(|r| r.status()) {
        Ok(s) if s.is_success() => Ok(()),
        Ok(s) if s.as_u16() == 404 || s.as_u16() == 410 => Err(PushError::Gone),
        Ok(s) => Err(PushError::Refused(s.to_string())),
        // The address is a secret: whoever has it can knock there.
        Err(e) => Err(PushError::Refused(e.without_url().to_string())),
    };
    let kept = match &done {
        Err(PushError::Gone) => app.store.remove_push_device(to.profile_id, to.id).await,
        done => app.store.push_went(to.id, done.is_ok(), now).await,
    };
    kept.map_err(anyhow::Error::from)?;
    done
}

async fn write_down(app: &App, who: i64, all: &[After], now: DateTime<Utc>) -> anyhow::Result<()> {
    for a in all {
        match a {
            After::Told(event, what) => {
                app.store.remind_by_push(who, *event, what, now).await?;
            }
            After::Knows(event, known) => app.store.count_on(who, *event, *known).await?,
        }
    }
    Ok(())
}

pub async fn round(app: &App, now: DateTime<Utc>) -> anyhow::Result<()> {
    let mut devices: HashMap<i64, Vec<PushDevice>> = HashMap::new();
    for d in app.store.push_devices(None).await? {
        devices.entry(d.profile_id).or_default().push(d);
    }
    if devices.is_empty() {
        return Ok(());
    }
    for p in app.store.profiles().await? {
        let Some(devices) = devices.get(&p.id) else {
            continue;
        };
        if let Err(e) = tell(app, &p, devices, now).await {
            tracing::error!("notifications for {}: {e:#}", p.id);
        }
    }
    Ok(())
}

async fn tell(
    app: &App,
    p: &Profile,
    devices: &[PushDevice],
    now: DateTime<Utc>,
) -> anyhow::Result<()> {
    let due = due(app, p, now).await?;
    write_down(app, p.id, &due.quietly, now).await?;
    for n in &due.notices {
        let mut arrived = false;
        for d in devices {
            match send(app, d, n).await {
                Ok(()) => arrived = true,
                Err(PushError::Other(e)) => return Err(e),
                Err(e) => tracing::warn!("{} of {}: {e}", d.device, p.id),
            }
        }
        // Otherwise it has its turn again in the next round.
        if arrived {
            write_down(app, p.id, &n.after, now).await?;
        }
    }
    Ok(())
}
