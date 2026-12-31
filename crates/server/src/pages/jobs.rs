//! What is being worked on right now, what waits for whom and what went wrong.

use super::{html, Page};
use crate::auth::Curator;
use crate::error::Result;
use crate::present::Person;
use crate::progress::{Kind, Step};
use crate::reader::ReadError;
use crate::{agent, errands, judge, labels, seek, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::{Html, Redirect};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use happenings_store::{EventRow, Job, Verdict, PERSON};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Rows of one kind on the page.
const ROWS: usize = 30;
/// Nothing can be done about what waits, so the next ones are enough.
const WAITING: usize = 10;
/// What comes first on a day is shown, the rest is folded.
const SOON: usize = 5;
/// Decisions of the model that can be looked at, and how many of them at once.
const DECIDED: i64 = 50;
const LATEST: usize = 5;
/// Events of an agent that a person compares with the website.
const SAMPLES: usize = 3;
/// So many artists are looked up in one go; there may be more.
const MOST_ARTISTS: usize = 50;

#[derive(Default)]
struct Row {
    icon: &'static str,
    href: String,
    name: String,
    /// Date and venue, or what is done.
    place: String,
    state: String,
    since: String,
    /// How far it is, if we know.
    percent: Option<usize>,
    /// Where to start it again.
    again: Option<String>,
}

/// What waits, by kind.
struct Group {
    key: &'static str,
    label: &'static str,
    rows: Vec<Row>,
    number: usize,
    /// There may be some we did not count.
    more: bool,
    /// Why they wait, if there is a reason.
    why: String,
}

impl Group {
    fn rest(&self) -> usize {
        self.number - self.rows.len()
    }
}

/// What the model decided in the place of a person.
struct Decided {
    icon: &'static str,
    href: String,
    /// Whom it is about, and the second event of a pair.
    name: String,
    answer: String,
    reason: String,
    quote: String,
    /// When, and which model.
    when: String,
    /// Where to take it back.
    undo: String,
}

/// Something only a person can say.
pub struct Question {
    icon: &'static str,
    /// Whom it is about. Two, if they may be one.
    sides: Vec<Side>,
    what: String,
    answer: Answer,
    /// Some of what it is about, to compare with the page.
    samples: Vec<String>,
    /// The page to compare it with.
    site: Option<String>,
    /// About an artist. There may be many of these.
    who: bool,
}

struct Side {
    href: String,
    title: String,
    place: String,
}

enum Answer {
    /// With one tap.
    Here {
        action: String,
        fields: Vec<(&'static str, i64)>,
        buttons: Vec<Button>,
    },
    /// There is more to see first.
    There(String),
}

struct Button {
    name: &'static str,
    value: String,
    label: String,
    /// The model proposes this one.
    best: bool,
}

impl Button {
    fn new(name: &'static str, value: impl Into<String>, label: impl Into<String>) -> Button {
        Button {
            name,
            value: value.into(),
            label: label.into(),
            best: false,
        }
    }
}

#[derive(Template)]
#[template(path = "pages/jobs.html")]
struct JobsPage {
    page: Page,
    calendar: Calendar,
    running: Vec<Row>,
    asked: Vec<Question>,
    /// The same about artists.
    people: Vec<Question>,
    decided: Vec<Decided>,
    /// The same from before.
    earlier: Vec<Decided>,
    /// What an agent has read for us, and before.
    brought: Vec<Decided>,
    brought_before: Vec<Decided>,
    failed: Vec<Row>,
    waiting: Vec<Group>,
    /// Why all event pages wait, if it is the same for each.
    why: String,
    done: Vec<Row>,
    done_count: usize,
    /// How many artists are known, unclear and not to be found.
    artists: String,
    /// Label and number.
    counts: [(&'static str, usize); 4],
    has_model: bool,
    /// How many questions were asked, and how many may be.
    questions: String,
}

/// Everything a person has to decide, the most important first.
pub async fn questions(app: &App) -> Result<Vec<Question>> {
    Ok(open_questions(app).await?.0)
}

/// Questions for people, and those the model will have a look at first.
async fn open_questions(app: &App) -> Result<(Vec<Question>, Vec<Row>)> {
    let tz = app.config.tz;
    let has_model = app.model().is_some();
    let venues = app.store.venues().await?.into_iter();
    let venues: HashMap<_, _> = venues.map(|v| (v.id.clone(), v)).collect();
    let named = |id: &str| venues.get(id).map_or(String::new(), |v| v.name.clone());
    let place = |e: &EventRow| {
        let time = match e.all_day {
            true => String::new(),
            false => format!(", {}", labels::time(e.start_date, tz)),
        };
        let day = labels::date(e.start_date, tz);
        format!("{day}{time}, {}", named(&e.venue_id))
    };
    let side = |e: &EventRow| Side {
        href: format!("/event/{}", e.id),
        title: e.title.clone(),
        place: place(e),
    };
    let mut all = Vec::new();
    let mut soon = Vec::new();

    // Nothing of these is on the wall yet.
    for c in app.store.channels().await? {
        let Some(doubt) = c.doubt.as_ref().filter(|_| c.is_own()) else {
            continue;
        };
        let name = named(&c.venue_id);
        let mut buttons = vec![
            Button::new("art", judge::WRONG, "Falscher Link"),
            Button::new("art", judge::ROAD, "Wechselnde Orte"),
            Button::new("art", judge::HERE, format!("Alles bei {name}")),
        ];
        let mut what = format!("{doubt} Eingetragen ist davon noch nichts.");
        if let Some(v) = app.store.verdict(judge::LINK, c.id, 0).await? {
            for b in &mut buttons {
                b.best = b.value == v.answer;
            }
            if let Some(b) = buttons.iter().find(|b| b.best) {
                what.push_str(&format!(" Vorschlag der KI: {}. {}", b.label, v.reason));
            }
        }
        all.push(Question {
            icon: "links",
            what,
            answer: Answer::Here {
                action: format!("/ort/{}/quelle/{}/antwort", c.venue_id, c.id),
                fields: Vec::new(),
                buttons,
            },
            sides: vec![Side {
                href: format!("/ort/{}", c.venue_id),
                title: name,
                place: String::new(),
            }],
            samples: Vec::new(),
            site: None,
            who: false,
        });
    }
    for e in app.store.errands(errands::ASKED).await? {
        let Some(c) = app.store.channel(e.channel_id).await? else {
            continue;
        };
        let events = errands::delivery(&e).events;
        let found = labels::count(events.len(), "Event", "Events");
        let whence = match &e.feed {
            Some(feed) => format!("in einem Kalender auf einer anderen Website ({feed})"),
            None => "die ohne Browser nicht zu sehen sind".into(),
        };
        let shown = events.iter().take(SAMPLES);
        all.push(Question {
            icon: "ort",
            what: format!("{} hat {found} gefunden, {whence}. Stimmt das?", e.agent),
            samples: shown.map(|x| super::errands::sample(x, tz)).collect(),
            answer: Answer::Here {
                action: format!("/jobs/auftrag/{}/antwort", e.id),
                fields: Vec::new(),
                buttons: vec![
                    Button::new("stimmt", "ja", "Stimmt"),
                    Button::new("stimmt", "nein", "Stimmt nicht"),
                ],
            },
            sides: vec![Side {
                href: format!("/ort/{}", c.venue_id),
                title: named(&c.venue_id),
                place: String::new(),
            }],
            site: Some(c.url),
            who: false,
        });
    }
    let mut houses = HashMap::new();
    for (id, venue) in app.store.house_questions(Utc::now()).await? {
        let Some(event) = app.store.event(id).await? else {
            continue;
        };
        let said = app.store.verdict(judge::HOUSE, id, 0).await?;
        if has_model && !judge::is_up_to_people(said.as_ref()) {
            soon.push(Row {
                icon: "museen",
                href: format!("/event/{id}"),
                name: event.title.clone(),
                place: "In welchem Haus?".into(),
                ..Row::default()
            });
            continue;
        }
        if !houses.contains_key(&venue) {
            houses.insert(venue.clone(), app.store.houses(&venue).await?);
        }
        let of = &houses[&venue];
        let mut buttons: Vec<Button> = of
            .iter()
            .map(|h| Button::new("haus", &h.id, &h.name))
            .collect();
        match of.len() {
            0 | 1 => {}
            2 => buttons.push(Button::new("haus", "", "In beiden")),
            _ => buttons.push(Button::new("haus", "", "In mehreren")),
        }
        all.push(Question {
            icon: "museen",
            sides: vec![side(&event)],
            what: "In welchem Haus? Auf der Website steht es nicht eindeutig.".into(),
            answer: Answer::Here {
                action: format!("/event/{id}/haus"),
                fields: Vec::new(),
                buttons,
            },
            samples: Vec::new(),
            site: None,
            who: false,
        });
    }
    for p in app.store.open_pairs().await? {
        // The model decides, unless a person wants to.
        let mine = p.decided_by.as_deref() == Some(PERSON);
        if has_model && !mine {
            continue;
        }
        let (Some(a), Some(b)) = (app.store.event(p.a).await?, app.store.event(p.b).await?) else {
            continue;
        };
        let what = match (&*p.state, p.note.is_empty()) {
            (state, _) if state == "open" || mine => "Hängt das doppelt?".into(),
            (_, true) => "Hängt das doppelt? Das Sprachmodell ist nicht sicher.".into(),
            _ => format!(
                "Hängt das doppelt? Das Sprachmodell ist nicht sicher: {}",
                p.note
            ),
        };
        all.push(Question {
            icon: "quellen",
            sides: vec![side(&a), side(&b)],
            what,
            answer: Answer::Here {
                action: "/doppelt".into(),
                fields: vec![("a", a.id), ("b", b.id)],
                buttons: vec![
                    Button::new("was", "eins", "Dasselbe"),
                    Button::new("was", "zwei", "Zwei Events"),
                ],
            },
            samples: Vec::new(),
            site: None,
            who: false,
        });
    }
    for r in app.store.open_recipes().await? {
        let Some(c) = app.store.channel(r.channel_id).await? else {
            continue;
        };
        if !judge::asks_for_recipe(app, c.id).await? {
            continue;
        }
        let found = labels::count(r.found().len(), "Event", "Events");
        all.push(Question {
            icon: "reihen",
            sides: vec![Side {
                href: format!("/ort/{}", c.venue_id),
                title: named(&c.venue_id),
                place: String::new(),
            }],
            what: format!("Ohne Sprachmodell lesen? Der Probelauf hat {found} gefunden."),
            answer: Answer::There(format!("/ort/{}/rezept/{}", c.venue_id, c.id)),
            samples: Vec::new(),
            site: None,
            who: false,
        });
    }
    let person = |id: i64, name: String, what: String, part: &str| Question {
        icon: "kuenstler",
        sides: vec![Side {
            href: format!("/kuenstler/{id}"),
            title: name,
            place: String::new(),
        }],
        what,
        answer: Answer::There(format!("/kuenstler/{id}#{part}")),
        samples: Vec::new(),
        site: None,
        who: true,
    };
    let someone = |id: i64, name: String| Row {
        icon: "kuenstler",
        href: format!("/kuenstler/{id}"),
        name,
        place: "Welche Künstler*in ist das?".into(),
        ..Row::default()
    };
    for (name, m) in app.store.matches().await? {
        if m.state != "open" {
            continue;
        }
        let said = app.store.verdict(judge::ARTIST, m.artist_id, 0).await?;
        if has_model && !judge::is_up_to_people(said.as_ref()) {
            soon.push(someone(m.artist_id, name));
            continue;
        }
        let what = match m.choices().as_slice() {
            [one] => format!("Ist es {}?", or_name(one)),
            many => format!("{} mit diesem Namen.", many.len()),
        };
        let what = what + &guess(said.as_ref());
        all.push(person(m.artist_id, name, what, "wer"));
    }
    for (id, name, what) in app.store.open_profiles().await? {
        let said = app.store.verdict(judge::PROFILE, id, 0).await?;
        if has_model && !judge::is_up_to_people(said.as_ref()) {
            soon.push(someone(id, name));
            continue;
        }
        let what = match what.is_empty() {
            true => "Im Netz gefunden. Ist es diese Person?".into(),
            false => format!("Im Netz gefunden. Ist es {what}?"),
        };
        let what = what + &guess(said.as_ref());
        all.push(person(id, name, what, "profil"));
    }
    Ok((all, soon))
}

/// Whom the model named without a proof that holds.
fn guess(v: Option<&Verdict>) -> String {
    match v.filter(|v| v.state == "unsure") {
        Some(v) => format!(
            " Vorschlag der KI, ohne sicheren Beleg: {}. {}",
            v.answer, v.reason
        ),
        None => String::new(),
    }
}

/// What the model decided, the latest first.
async fn decided(app: &App) -> Result<Vec<Decided>> {
    let mut all = Vec::new();
    for v in app.store.decided(DECIDED).await? {
        if let Some((name, href)) = whom(app, &v).await? {
            let icon = match v.kind.as_str() {
                judge::HOUSE => "museen",
                judge::DOUBLE => "quellen",
                judge::RECIPE => "reihen",
                _ => "kuenstler",
            };
            all.push(Decided {
                icon,
                href,
                name,
                answer: match v.answer.is_empty() {
                    true => "Kein Profil".into(),
                    false => v.answer,
                },
                reason: v.reason,
                quote: v.quote,
                when: match v.model.is_empty() {
                    true => format!("{}, nach fester Regel ohne KI", labels::ago(v.changed_at)),
                    false => format!("{}, {}", labels::ago(v.changed_at), v.model),
                },
                undo: format!("/jobs/ki/{}/zurueck", v.id),
            });
        }
    }
    Ok(all)
}

/// What an agent brought, the latest first.
async fn brought(app: &App) -> Result<Vec<Decided>> {
    let mut all = Vec::new();
    for e in app.store.errands_done(DECIDED).await? {
        let Some(c) = app.store.channel(e.channel_id).await? else {
            continue;
        };
        let venue = app.store.venue(&c.venue_id).await?.unwrap_or_default();
        let ended = e.ended_at.unwrap_or(e.started_at);
        all.push(Decided {
            icon: "ort",
            href: format!("/ort/{}", venue.id),
            name: venue.name,
            answer: match e.feed {
                Some(_) => "Kalender gefunden".into(),
                None => labels::count(e.found as usize, "Event", "Events"),
            },
            reason: e.note,
            quote: String::new(),
            when: match e.model.is_empty() {
                true => format!("{}, {}", labels::ago(ended), e.agent),
                false => format!("{}, {} mit {}", labels::ago(ended), e.agent, e.model),
            },
            undo: format!("/jobs/auftrag/{}/zurueck", e.id),
        });
    }
    Ok(all)
}

/// Name and page of what a decision is about, if it is still there.
async fn whom(app: &App, v: &Verdict) -> Result<Option<(String, String)>> {
    Ok(match v.kind.as_str() {
        judge::HOUSE | judge::DOUBLE => {
            let Some(e) = app.store.event(v.about).await? else {
                return Ok(None);
            };
            // After a merger the other one is gone.
            let other = app.store.event(v.other).await?.filter(|o| o.id != e.id);
            let name = match other {
                Some(o) => format!("{} / {}", e.title, o.title),
                None => e.title,
            };
            Some((name, format!("/event/{}", e.id)))
        }
        judge::RECIPE => match app.store.channel(v.about).await? {
            Some(c) => app
                .store
                .venue(&c.venue_id)
                .await?
                .map(|venue| (venue.name, format!("/ort/{}/rezept/{}", venue.id, c.id))),
            None => None,
        },
        _ => app
            .store
            .artist(v.about)
            .await?
            .map(|a| (a.name, format!("/kuenstler/{}", a.id))),
    })
}

/// How far the model is with a page.
fn percent(s: Step) -> Option<usize> {
    match s {
        Step::Model { part, parts, .. } if parts > 1 => Some(part.saturating_sub(1) * 100 / parts),
        _ => None,
    }
}

/// Two weeks of jobs: what ran and what has a time already.
struct Calendar {
    days: Vec<Day>,
    /// Of the chosen day: what ran, and what is planned.
    ran: Vec<Row>,
    planned: Vec<Row>,
    rest: Vec<Row>,
    /// All that is planned, and how much that is a day.
    ahead: String,
    title: String,
}

struct Day {
    date: NaiveDate,
    label: String,
    /// The same in full, for whoever hears it.
    about: String,
    ran: usize,
    planned: usize,
    /// Heights in pixels.
    bars: (usize, usize),
    chosen: bool,
}

const WEEK: i64 = 7;
const TALLEST: usize = 64;

/// What is read at a set time. New events and artists come on top.
async fn planned(
    app: &App,
    now: DateTime<Utc>,
    until: DateTime<Utc>,
) -> Result<Vec<(DateTime<Utc>, Row)>> {
    let mut all = Vec::new();
    let every = |hours: i64| match hours {
        h if h % 24 == 0 && h > 24 => format!("alle {} Tage", h / 24),
        24 => "jeden Tag".into(),
        h => format!("alle {h} Stunden"),
    };
    let names = app.store.venues().await?.into_iter();
    let names: HashMap<String, String> = names.map(|v| (v.id, v.name)).collect();
    for c in app.store.channels().await? {
        for at in c.runs(now, until) {
            let row = Row {
                icon: "ort",
                href: format!("/ort/{}", c.venue_id),
                name: names.get(&c.venue_id).cloned().unwrap_or_default(),
                place: format!("Programm lesen, {}", every(c.interval_hours)),
                ..Row::default()
            };
            all.push((at, row));
        }
    }
    for a in app.store.touring().await? {
        for url in crate::tour::pages(&a) {
            for at in app.store.tour(a.id, &url).await?.runs(now, until) {
                let row = Row {
                    icon: "kuenstler",
                    href: format!("/kuenstler/{}", a.id),
                    name: a.name.clone(),
                    place: labels::task(Kind::Tour).0.into(),
                    ..Row::default()
                };
                all.push((at, row));
            }
        }
    }
    for p in app.store.planned(now, until).await? {
        let what = match p.waits {
            true => "Eventseite lesen",
            false => "Eventseite noch einmal lesen",
        };
        let row = Row {
            icon: "dabei",
            href: format!("/event/{}", p.event_id),
            name: p.title,
            place: format!("{what}, {}", p.venue),
            ..Row::default()
        };
        all.push((p.next_at, row));
    }
    all.sort_by_key(|(at, _)| *at);
    Ok(all)
}

async fn calendar(app: &App, chosen: Option<NaiveDate>) -> Result<Calendar> {
    let tz = app.config.tz;
    let now = Utc::now();
    let day_of = |t: DateTime<Utc>| t.with_timezone(&tz).date_naive();
    let today = day_of(now);
    let first = today - chrono::Duration::days(WEEK);
    let last = today + chrono::Duration::days(WEEK - 1);
    let chosen = chosen.filter(|d| (first..=last).contains(d));
    let chosen = chosen.unwrap_or(today);
    let mut planned = planned(app, now, now + chrono::Duration::days(WEEK)).await?;
    // The seventh day is not over in seven times 24 hours.
    planned.retain(|(at, _)| day_of(*at) <= last);
    let log = app.store.jobs_since(first).await?;
    let counted: Vec<(NaiveDate, usize, usize)> = first
        .iter_days()
        .take(2 * WEEK as usize)
        .map(|d| {
            let ran: i64 = log.iter().filter(|l| l.0 == d).map(|l| l.2).sum();
            let ahead = planned.iter().filter(|(at, _)| day_of(*at) == d).count();
            (d, ran as usize, ahead)
        })
        .collect();
    let most = counted.iter().map(|(_, a, b)| a + b).max().unwrap_or(0);
    // One job among hundreds can still be seen.
    let tall = |n: usize| match n {
        0 => 0,
        n => (n * TALLEST / most.max(1)).max(3),
    };
    let days = counted.into_iter().map(|(date, ran, planned)| {
        let weekday = labels::WEEKDAYS[date.weekday().num_days_from_monday() as usize];
        let label = match date == today {
            true => "Heute",
            false => weekday,
        };
        let day = format!("{weekday} {}", date.format("%-d.%-m."));
        Day {
            about: match (ran, planned) {
                (n, 0) => format!("{day}, {n} gelaufen"),
                (0, n) => format!("{day}, {n} geplant"),
                (a, b) => format!("{day}, {a} gelaufen, {b} geplant"),
            },
            label: label.into(),
            bars: (tall(ran), tall(planned)),
            chosen: date == chosen,
            date,
            ran,
            planned,
        }
    });
    let days = days.collect();
    let ahead = match planned.len() {
        0 => "In den nächsten sieben Tagen ist noch nichts geplant.".into(),
        n => format!(
            "In den nächsten sieben Tagen mindestens {}, im Schnitt {} am Tag. Neue Events und Künstler*innen kommen dazu.",
            labels::count(n, "Job", "Jobs"),
            // Rather one too many than none.
            n.div_ceil(WEEK as usize)
        ),
    };
    let ran = log.iter().filter(|l| l.0 == chosen);
    let ran = ran.filter_map(|(_, kind, n)| {
        let kind = Kind::ALL.into_iter().find(|k| k.id() == kind)?;
        let (one, many) = labels::tasks_done(kind);
        Some(Row {
            icon: labels::task(kind).1,
            name: labels::count(*n as usize, one, many),
            ..Row::default()
        })
    });
    let ran = ran.collect();
    let on_day = planned.into_iter().filter(|(at, _)| day_of(*at) == chosen);
    let mut on_day = on_day.map(|(at, row)| Row {
        since: match at <= now {
            true => "gleich".into(),
            false => format!("ab {}", labels::time(at, tz)),
        },
        ..row
    });
    let title = match chosen == today {
        true => "Heute".into(),
        false => {
            let weekday = labels::WEEKDAYS[chosen.weekday().num_days_from_monday() as usize];
            format!("{weekday} {}", chosen.format("%-d.%-m."))
        }
    };
    Ok(Calendar {
        days,
        ran,
        planned: on_day.by_ref().take(SOON).collect(),
        rest: on_day.collect(),
        ahead,
        title,
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Which {
    /// The day somebody looks at.
    tag: String,
}

pub async fn show(
    State(app): State<App>,
    Curator(me): Curator,
    Query(q): Query<Which>,
) -> Result<Html<String>> {
    let person = Person::load(&app, me).await?;
    let tz = app.config.tz;
    let model = app.model();
    let row = |j: &Job, state: String, again: bool| Row {
        icon: "dabei",
        href: format!("/event/{}", j.event_id),
        name: j.title.clone(),
        place: format!("{}, {}", labels::date(j.start_date, tz), j.venue),
        state,
        again: again.then(|| format!("/jobs/{}/nochmal", j.event_id)),
        ..Row::default()
    };

    // Venues first: they bring the events.
    let mut running = Vec::new();
    let of_channel = |(id, step, since): (i64, Step, Duration)| (id, (step, since));
    let reading: HashMap<i64, _> = app.progress.running().into_iter().map(of_channel).collect();
    let (mut queued, mut broken) = (Vec::new(), Vec::new());
    let asked = ReadError::Asked.to_string();
    // What the agent looks after is not stuck, unless the agent is.
    let mut with_agent = HashSet::new();
    let mut orders = Vec::new();
    let mut hindrance = String::new();
    if let Some(setup) = errands::setup(&app).await? {
        hindrance = errands::hindrance(&app, &setup).await?.unwrap_or_default();
        for (c, s) in errands::queue(&app, &setup).await? {
            let venue = app.store.venue(&c.venue_id).await?.unwrap_or_default();
            with_agent.insert(c.id);
            let row = Row {
                icon: "agenten",
                href: format!("/ort/{}", venue.id),
                name: venue.name,
                state: s.note,
                ..Row::default()
            };
            match s.paused || s.next_at > Utc::now() {
                true => broken.push(Row {
                    again: Some(format!("/jobs/quelle/{}/auftrag", c.id)),
                    ..row
                }),
                false => orders.push(Row {
                    place: c.last_error.unwrap_or_default(),
                    ..row
                }),
            }
        }
        for (id, name) in seek::queue(&app, &setup, MOST_ARTISTS as i64).await? {
            orders.push(Row {
                icon: "agenten",
                href: format!("/kuenstler/{id}"),
                name,
                place: "Im Netz suchen".into(),
                ..Row::default()
            });
        }
    }
    for e in app.store.errands("running").await? {
        let Some(c) = app.store.channel(e.channel_id).await? else {
            continue;
        };
        let venue = app.store.venue(&c.venue_id).await?.unwrap_or_default();
        with_agent.insert(c.id);
        running.push(Row {
            icon: "agenten",
            href: format!("/ort/{}", venue.id),
            name: venue.name,
            place: format!("{} liest das Programm im Browser", e.agent),
            since: labels::since((Utc::now() - e.started_at).to_std().unwrap_or_default()),
            ..Row::default()
        });
    }
    for s in app.store.seeks(seek::RUNNING).await? {
        let artist = app.store.artist(s.artist_id).await?.unwrap_or_default();
        running.push(Row {
            icon: "agenten",
            href: format!("/kuenstler/{}", s.artist_id),
            name: artist.name,
            place: format!("{} sucht im Netz", s.agent),
            since: labels::since((Utc::now() - s.started_at).to_std().unwrap_or_default()),
            ..Row::default()
        });
    }
    let open = app.store.errands(errands::ASKED).await?;
    with_agent.extend(open.iter().map(|e| e.channel_id));
    for c in app.store.channels().await? {
        let step = reading.get(&c.id);
        // A doubt is a question, see above.
        let problem = c.last_error.as_ref().filter(|e| **e != asked);
        let problem = problem.filter(|_| !with_agent.contains(&c.id));
        let new = c.last_run.is_none();
        if step.is_none() && (!c.enabled || !c.is_own() || (!new && problem.is_none())) {
            continue;
        }
        let venue = app.store.venue(&c.venue_id).await?.unwrap_or_default();
        let mut row = Row {
            icon: "ort",
            href: format!("/ort/{}", venue.id),
            name: venue.name,
            place: "Programm lesen".into(),
            ..Row::default()
        };
        match (step, problem) {
            (Some((step, since)), _) => {
                row.state = labels::step(*step);
                row.percent = percent(*step);
                row.since = labels::since(*since);
                running.push(row);
            }
            (None, Some(problem)) if !new => {
                row.state = problem.clone();
                row.again = Some(format!("/ort/{}/lesen", venue.id));
                broken.push(row);
            }
            _ => queued.push(row),
        }
    }
    let busy = app.researching.running().into_iter().map(of_channel);
    let busy: HashMap<i64, _> = busy.collect();
    let jobs = app.store.jobs(Utc::now()).await?;
    let (now, rest): (Vec<Job>, Vec<Job>) = jobs
        .into_iter()
        .partition(|j| busy.contains_key(&j.event_id));
    running.extend(now.iter().map(|j| {
        let (step, since) = busy[&j.event_id];
        Row {
            since: labels::since(since),
            ..row(j, labels::detail_step(step).into(), false)
        }
    }));
    let tasks = app.bench.tasks();
    let at_work: HashSet<String> = tasks.iter().map(|t| t.href.clone()).collect();
    running.extend(tasks.into_iter().map(|t| {
        let (what, icon) = labels::task(t.kind);
        Row {
            icon,
            href: t.href,
            name: t.name,
            place: what.into(),
            since: labels::since(t.since.elapsed()),
            ..Row::default()
        }
    }));

    let matches = app.store.matches().await?;
    let number = |state: &str| matches.iter().filter(|(_, m)| m.state == state).count();
    let artists = match app.config.musicbrainz_url {
        Some(_) if !matches.is_empty() => format!(
            "{} erkannt, {} unklar, {} nicht gefunden.",
            number("done"),
            number("open"),
            number("none")
        ),
        _ => String::new(),
    };

    let of = |state: &str| -> Vec<&Job> { rest.iter().filter(|j| j.state == state).collect() };
    let (pages, failed, mut done) = (of("waiting"), of("failed"), of("done"));
    done.sort_by_key(|j| std::cmp::Reverse(j.changed_at));
    let why = match pages.split_first() {
        Some((first, others)) if others.iter().all(|j| j.note == first.note) => first.note.clone(),
        _ => String::new(),
    };
    let mut waiting = Vec::new();
    let n = orders.len();
    orders.truncate(WAITING);
    if n > 0 {
        waiting.push(Group {
            key: "auftraege",
            label: "Aufträge an den Agenten",
            rows: orders,
            number: n,
            more: false,
            why: hindrance,
        });
    }
    let mut wait = |key, label, number: usize, more, rows: Vec<Row>| {
        if number > 0 {
            waiting.push(Group {
                key,
                label,
                rows,
                number,
                more,
                why: String::new(),
            });
        }
    };
    let n = queued.len();
    queued.truncate(WAITING);
    wait("programme", "Programme lesen", n, false, queued);
    let next = pages.iter().take(WAITING).map(|j| {
        let state = if why.is_empty() { &j.note } else { "" };
        row(j, state.into(), false)
    });
    let next = next.collect();
    wait("seiten", "Eventseiten lesen", pages.len(), false, next);
    if app.config.musicbrainz_url.is_some() {
        let mut due = app.store.due_matches(Utc::now()).await?;
        let more = due.len() >= MOST_ARTISTS;
        due.retain(|id| !at_work.contains(&format!("/kuenstler/{id}")));
        let mut rows = Vec::new();
        for id in due.iter().take(WAITING) {
            if let Some(a) = app.store.artist(*id).await? {
                rows.push(Row {
                    icon: "kuenstler",
                    href: format!("/kuenstler/{id}"),
                    name: a.name,
                    ..Row::default()
                });
            }
        }
        wait("suchen", "Künstler*innen suchen", due.len(), more, rows);
    }
    if model.is_some() {
        let mut pairs = app.store.open_pairs().await?;
        pairs.retain(|p| p.state == "open" && !at_work.contains(&format!("/event/{}", p.a)));
        let mut rows = Vec::new();
        for p in pairs.iter().take(WAITING) {
            if let Some(e) = app.store.event(p.a).await? {
                rows.push(Row {
                    icon: "quellen",
                    href: format!("/event/{}", e.id),
                    name: e.title,
                    place: labels::date(e.start_date, tz),
                    ..Row::default()
                });
            }
        }
        wait("paare", "Doppelte vergleichen", pairs.len(), false, rows);
    }

    let questions = match &model {
        Some(m) => {
            let asked = agent::asked(&app).await?;
            let week = m.week.map_or(String::new(), |w| {
                format!(", diese Woche {} von {w}", asked.week)
            });
            format!(
                "Heute {} von {} Fragen ans Sprachmodell{week}.",
                asked.today, m.limit
            )
        }
        None => String::new(),
    };
    let (all, mut soon) = open_questions(&app).await?;
    let (people, asked): (Vec<_>, Vec<_>) = all.into_iter().partition(|q| q.who);
    soon.retain(|r| !at_work.contains(&r.href));
    let n = soon.len();
    soon.truncate(WAITING);
    if n > 0 {
        waiting.push(Group {
            key: "rueckfragen",
            label: "Rückfragen an die KI",
            rows: soon,
            number: n,
            more: false,
            why: String::new(),
        });
    }
    let mut decided = decided(&app).await?;
    let earlier = decided.split_off(decided.len().min(LATEST));
    let mut brought = brought(&app).await?;
    let brought_before = brought.split_off(brought.len().min(LATEST));
    html(&JobsPage {
        page: Page::settings(&app, "Jobs", "jobs", &person).await?,
        calendar: calendar(&app, q.tag.parse().ok()).await?,
        counts: [
            ("Läuft", running.len()),
            ("Wartet", waiting.iter().map(|g| g.number).sum()),
            ("Klemmt", failed.len() + broken.len()),
            ("Braucht dich", asked.len() + people.len()),
        ],
        failed: broken
            .into_iter()
            .chain(failed.iter().map(|j| row(j, j.note.clone(), true)))
            .take(ROWS)
            .collect(),
        done_count: done.len(),
        done: done
            .iter()
            .take(ROWS)
            .map(|j| {
                let mut state = j.changed_at.map(labels::ago).unwrap_or_default();
                if let Some(via) = &j.via {
                    state.push_str(&format!(", schon bekannt von {via}"));
                }
                if !j.note.is_empty() {
                    state.push_str(&format!(". {}", j.note));
                }
                row(j, state, false)
            })
            .collect(),
        running,
        decided,
        earlier,
        brought,
        brought_before,
        asked,
        people,
        waiting,
        why,
        artists,
        has_model: model.is_some(),
        questions,
    })
}

fn or_name(n: &happenings_store::Namesake) -> &str {
    if n.about.is_empty() {
        &n.name
    } else {
        &n.about
    }
}

/// Takes back what the model decided.
pub async fn undo(State(app): State<App>, _: Curator, Path(id): Path<i64>) -> Result<Redirect> {
    // Somebody else may have been faster, which is just as well.
    judge::undo(&app, id).await?;
    Ok(Redirect::to("/jobs#entschieden"))
}

/// Everything that waits or failed, at once.
pub async fn again(State(app): State<App>, _: Curator) -> Result<Redirect> {
    app.store.hurry_failed().await?;
    app.store.research_again(None).await?;
    errands::hurry(&app).await?;
    Ok(Redirect::to("/jobs"))
}

pub async fn once_more(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
) -> Result<Redirect> {
    app.store.research_again(Some(id)).await?;
    Ok(Redirect::to("/jobs"))
}
