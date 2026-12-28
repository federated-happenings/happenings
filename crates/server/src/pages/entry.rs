//! Events people enter themselves, from a message, a picture or by hand (ADR 0027).
//!
//! Whatever a model reads only fills in the form. What is sent back is what counts.

use super::{html, slug, Page};
use crate::agent::{self, PATIENCE};
use crate::auth::Me;
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::reader::{parse_address, ReadError};
use crate::{labels, picture, whereabouts, App};
use askama::Template;
use axum::extract::{Multipart, Path, Query, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use chrono::{Datelike, Duration, Utc};
use chrono_tz::Tz;
use happenings_core::{
    classify, web_url, Answer, EventCandidate, EventStatus, Sale, SchemaType, Visibility,
};
use happenings_extract_llm::note::Note;
use happenings_extract_llm::{self as llm, when};
use happenings_network::{line, text};
use happenings_store::{EventRow, Profile, Role, Venue};
use serde::Deserialize;

/// Photos of a phone fit in.
pub const MAX_PICTURE: usize = 25 * 1024 * 1024;

/// One event in the form, as people type it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Draft {
    take: bool,
    title: String,
    date: String,
    time: String,
    until: String,
    until_time: String,
    kind: String,
    price: String,
    venue: String,
    address: String,
    city: String,
    artists: String,
    description: String,
    url: String,
    ticket_url: String,
    sales: Vec<Round>,
}

/// When tickets go on sale, as people type it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Round {
    date: String,
    time: String,
    label: String,
}

/// Empty lines for so many rounds.
const ROUNDS: usize = 3;

/// What the whole form says, with one or more events.
#[derive(Debug, Default)]
struct Sheet {
    drafts: Vec<Draft>,
    visibility: Visibility,
    /// Private, but for this circle, too.
    circle: Option<i64>,
    going: bool,
    cancelled: bool,
    /// Model that filled in the form.
    model: String,
}

impl Sheet {
    /// Fields come in the order of the page; every `title` begins another event.
    fn of(pairs: Vec<(String, String)>) -> Sheet {
        let mut s = Sheet {
            visibility: Visibility::Private,
            ..Sheet::default()
        };
        for (key, value) in pairs {
            let value = value.trim().to_owned();
            if key == "title" {
                s.drafts.push(Draft::default());
            }
            let Some(d) = s.drafts.last_mut() else {
                match key.as_str() {
                    "wer" => {
                        s.circle = value.strip_prefix("kreis-").and_then(|id| id.parse().ok());
                        s.visibility = match value.as_str() {
                            "alle" => Visibility::Public,
                            "hier" => Visibility::Circle,
                            _ => Visibility::Private,
                        }
                    }
                    "dabei" => s.going = true,
                    "abgesagt" => s.cancelled = true,
                    "model" => s.model = value.chars().take(80).collect(),
                    _ => {}
                }
                continue;
            };
            let field = match key.as_str() {
                "take" => {
                    d.take = true;
                    continue;
                }
                "sale_date" => {
                    d.sales.push(Round {
                        date: value,
                        ..Round::default()
                    });
                    continue;
                }
                "sale_time" | "sale_label" => {
                    match (d.sales.last_mut(), key.as_str()) {
                        (Some(r), "sale_time") => r.time = value,
                        (Some(r), _) => r.label = value,
                        _ => {}
                    }
                    continue;
                }
                "title" => &mut d.title,
                "date" => &mut d.date,
                "time" => &mut d.time,
                "until" => &mut d.until,
                "until_time" => &mut d.until_time,
                "kind" => &mut d.kind,
                "price" => &mut d.price,
                "venue" => &mut d.venue,
                "address" => &mut d.address,
                "city" => &mut d.city,
                "artists" => &mut d.artists,
                "description" => &mut d.description,
                "url" => &mut d.url,
                "ticket_url" => &mut d.ticket_url,
                _ => continue,
            };
            *field = value;
        }
        s
    }
}

fn split(moment: &str) -> (String, String) {
    let (day, time) = moment.split_once(['T', ' ']).unwrap_or((moment, ""));
    let time = time.get(..5).unwrap_or_default();
    (day.trim().to_owned(), time.to_owned())
}

impl Draft {
    fn from_note(n: Note) -> Draft {
        let (date, time) = split(&n.start);
        let (until, until_time) = split(&n.end);
        Draft {
            take: true,
            until: if until == date { String::new() } else { until },
            title: n.title,
            date,
            time,
            until_time,
            kind: n.kind,
            price: n.price,
            venue: n.venue,
            address: n.address,
            city: n.city,
            artists: n.artists.join(", "),
            description: n.description,
            sales: n
                .sales
                .into_iter()
                .map(|s| {
                    let (date, time) = split(&s.start);
                    Round {
                        date,
                        time,
                        label: s.label,
                    }
                })
                .collect(),
            ..Draft::default()
        }
    }

    fn from_candidate(c: EventCandidate, tz: Tz) -> Draft {
        let local = |t: chrono::DateTime<Utc>| {
            let t = t.with_timezone(&tz);
            (
                t.format("%Y-%m-%d").to_string(),
                t.format("%H:%M").to_string(),
            )
        };
        let (date, time) = local(c.start_date);
        let round = |s: Sale| {
            let (date, time) = local(s.start);
            Round {
                date,
                time: if s.all_day { String::new() } else { time },
                label: [Some(s.label).filter(|l| !l.is_empty()), s.note]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(", "),
            }
        };
        let (until, until_time) = c.end_date.map(local).unwrap_or_default();
        Draft {
            take: true,
            title: c.title,
            time: if c.all_day { String::new() } else { time },
            until: if until == date { String::new() } else { until },
            until_time: if c.all_day || until_time == "23:59" {
                String::new()
            } else {
                until_time
            },
            date,
            kind: c.schema_type.as_str().into(),
            price: c.price.unwrap_or_default(),
            venue: c.venue_name.unwrap_or_default(),
            address: String::new(),
            city: c.city.unwrap_or_default(),
            artists: c.performers.join(", "),
            description: c.description.unwrap_or_default(),
            url: c.url.unwrap_or_default(),
            ticket_url: c.ticket_url.unwrap_or_default(),
            sales: c.sales.into_iter().map(round).collect(),
        }
    }

    /// The rounds typed so far and empty ones for more.
    fn rounds(&self) -> Vec<Round> {
        let mut all = self.sales.clone();
        all.retain(|r| *r != Round::default());
        all.resize(all.len().max(ROUNDS), Round::default());
        all
    }

    /// Says in the person's words what is missing.
    fn candidate(&self, sheet: &Sheet, tz: Tz) -> Result<EventCandidate, String> {
        let title = line(&self.title, 200).ok_or("Das Event braucht einen Namen.")?;
        let say = |what: &str| format!("{title}: {what}");
        let today = Utc::now().with_timezone(&tz).date_naive();
        let run = !self.until.is_empty() && self.until != self.date;
        // Of an exhibition people often know only how long it is still on.
        let day = match self.date.as_str() {
            "" if run => today.to_string(),
            "" => return Err(say("Wann ist es?")),
            d => d.to_owned(),
        };
        let moment = |day: &str, time: &str| match time {
            "" => when(day, tz),
            t => when(&format!("{day}T{t}"), tz),
        };
        let (start, all_day) =
            moment(&day, &self.time).ok_or_else(|| say("Dieses Datum gibt es nicht."))?;
        let end = match (run, self.until_time.as_str()) {
            (false, "") => None,
            (false, t) => {
                let end = moment(&day, t).ok_or_else(|| say("Diese Uhrzeit gibt es nicht."))?;
                // "22 bis 4 Uhr" ends the next morning.
                Some(if end.0 > start {
                    end.0
                } else {
                    end.0 + Duration::hours(24)
                })
            }
            (true, "") => moment(&self.until, "23:59").map(|e| e.0),
            (true, t) => moment(&self.until, t).map(|e| e.0),
        };
        if end.is_some_and(|e| e <= start) || (run && end.is_none()) {
            return Err(say("Das Ende liegt vor dem Anfang."));
        }
        let over = end.unwrap_or(start + Duration::hours(24)) < Utc::now();
        if over {
            return Err(say("Das ist schon vorbei."));
        }
        if start.year() > today.year() + 5 {
            return Err(say("Das ist zu weit weg."));
        }
        let mut sales = Vec::new();
        for r in self.sales.iter().filter(|r| !r.date.is_empty()) {
            let (start, all_day) = moment(&r.date, &r.time)
                .ok_or_else(|| say("Diesen Tag für den Vorverkauf gibt es nicht."))?;
            sales.push(Sale {
                label: line(&r.label, 80).unwrap_or_default(),
                start,
                all_day,
                ..Sale::default()
            });
        }
        sales.sort_by_key(|s| s.start);
        sales.truncate(Sale::MOST);
        let description = text(&self.description, 2000);
        let kind: SchemaType = self.kind.parse().unwrap_or_default();
        let mut c = EventCandidate {
            source_uid: None,
            sales,
            schema_type: match kind {
                SchemaType::Event => {
                    classify::guess(&title, description.as_deref().unwrap_or_default())
                }
                k => k,
            },
            end_date: end,
            all_day,
            price: line(&self.price, 40),
            performers: self
                .artists
                .split(',')
                .filter_map(|a| line(a, 100))
                .take(30)
                .collect(),
            url: address(&self.url),
            ticket_url: address(&self.ticket_url),
            description,
            status: if sheet.cancelled {
                EventStatus::Cancelled
            } else {
                EventStatus::Scheduled
            },
            visibility: sheet.visibility,
            ..EventCandidate::new(title, start)
        };
        c.provenance.source = "Eintrag".into();
        c.provenance.extractor = "hand".into();
        c.provenance.model = Some(sheet.model.clone()).filter(|m| !m.is_empty());
        Ok(c)
    }
}

/// People leave out the https.
fn address(s: &str) -> Option<String> {
    let s = line(s, 500)?;
    web_url(parse_address(&s).ok()?.as_str())
}

#[derive(Template)]
#[template(path = "pages/entry.html")]
struct EntryPage {
    page: Page,
    drafts: Vec<Draft>,
    several: bool,
    /// Event that is being changed.
    edit: Option<i64>,
    problem: String,
    note: String,
    /// What was typed for the model.
    words: String,
    model: Option<String>,
    filled_by: String,
    /// Who sees it: a value of the choice.
    who: String,
    /// Their circles, as values of the choice, and their names.
    circles: Vec<(String, String)>,
    curator: bool,
    going: bool,
    cancelled: bool,
    venues: Vec<String>,
    kinds: Vec<(&'static str, &'static str)>,
}

impl EntryPage {
    async fn new(app: &App, me: Profile, mut drafts: Vec<Draft>) -> Result<EntryPage> {
        let mut known = app.store.venues_for(Some(me.id)).await?;
        // Not the homes of others, known from an event for a circle.
        known.retain(|v| v.profile_id.is_none_or(|p| p == me.id));
        let circles = app.store.circles(me.id).await?.into_iter();
        let circles = circles
            .map(|c| (format!("kreis-{}", c.id), c.name))
            .collect();
        let person = Person::load(app, me).await?;
        if drafts.is_empty() {
            drafts.push(Draft::default());
        }
        Ok(EntryPage {
            page: Page::new("Event hinzufügen", "neu", &person).back("/", "Aktuell"),
            several: drafts.len() > 1,
            going: drafts.len() == 1,
            drafts,
            edit: None,
            problem: String::new(),
            note: String::new(),
            words: String::new(),
            model: app.model().map(|m| m.name.clone()),
            filled_by: String::new(),
            who: "ich".into(),
            circles,
            curator: person.profile.role >= Role::Curator,
            cancelled: false,
            venues: known.into_iter().map(|v| v.name).collect(),
            kinds: SchemaType::ALL
                .iter()
                .filter(|t| **t != SchemaType::Event)
                .map(|t| (t.as_str(), labels::kind(*t)))
                .collect(),
        })
    }

    /// The form as it was sent, with what is wrong about it.
    async fn again(app: &App, me: Profile, s: Sheet, problem: String) -> Result<EntryPage> {
        let who = who(s.visibility, s.circle);
        Ok(EntryPage {
            problem,
            who,
            going: s.going,
            cancelled: s.cancelled,
            filled_by: s.model,
            ..EntryPage::new(app, me, s.drafts).await?
        })
    }
}

fn who(v: Visibility, circle: Option<i64>) -> String {
    match (v, circle) {
        (Visibility::Public, _) => "alle".into(),
        (Visibility::Circle | Visibility::Unlisted, _) => "hier".into(),
        (Visibility::Private, Some(id)) => format!("kreis-{id}"),
        (Visibility::Private, None) => "ich".into(),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Shared {
    title: String,
    text: String,
    url: String,
    /// From the page of a circle.
    kreis: Option<i64>,
    /// So many were entered a moment ago.
    fertig: usize,
}

pub async fn new(
    State(app): State<App>,
    Me(me): Me,
    Query(q): Query<Shared>,
) -> Result<Html<String>> {
    let mut words: Vec<&str> = Vec::new();
    for part in [&q.title, &q.text, &q.url] {
        let part = part.trim();
        if !part.is_empty() && !words.iter().any(|w| w.contains(part)) {
            words.push(part);
        }
    }
    html(&EntryPage {
        note: match q.fertig {
            0 => String::new(),
            n => format!("{} eingetragen.", labels::count(n, "Event", "Events")),
        },
        words: words.join("\n"),
        who: who(Visibility::Private, q.kreis),
        ..EntryPage::new(&app, me, Vec::new()).await?
    })
}

/// Reads a text or a picture and shows the form filled in.
pub async fn read(State(app): State<App>, Me(me): Me, mut form: Multipart) -> Result<Html<String>> {
    let broken = || AppError::Invalid("Das Bild ist nicht angekommen oder zu groß.".into());
    let (mut words, mut photo) = (String::new(), None);
    while let Some(field) = form.next_field().await.map_err(|_| broken())? {
        match field.name() {
            Some("text") => words = field.text().await.map_err(|_| broken())?,
            Some("bild") => photo = Some(field.bytes().await.map_err(|_| broken())?),
            _ => {}
        }
    }
    let words: String = words.trim().chars().take(20_000).collect();
    let photo = photo.filter(|p| !p.is_empty());
    let found = tokio::time::timeout(PATIENCE, make_out(&app, &words, photo.as_deref())).await;
    let model = app.model().map(|m| m.name.clone()).unwrap_or_default();
    let (drafts, problem) = match found {
        Ok(Ok(d)) if d.is_empty() => (d, "Darin steht kein Event. Trag es von Hand ein.".into()),
        Ok(Ok(d)) => (d, String::new()),
        Ok(Err(why)) => (Vec::new(), why),
        Err(_) => (
            Vec::new(),
            "Das Sprachmodell braucht zu lange. Versuch es später oder trag es von Hand ein."
                .into(),
        ),
    };
    let nothing = drafts.is_empty();
    html(&EntryPage {
        note: match drafts.len() {
            0 => String::new(),
            1 => "Ausgefüllt. Schau kurz drüber, bevor du es einträgst.".into(),
            n => format!("{n} Events gefunden. Wähl aus, was du eintragen möchtest."),
        },
        filled_by: if nothing { String::new() } else { model },
        problem,
        words: if nothing { words } else { String::new() },
        ..EntryPage::new(&app, me, drafts).await?
    })
}

async fn make_out(app: &App, words: &str, photo: Option<&[u8]>) -> Result<Vec<Draft>, String> {
    let tz = app.config.tz;
    let say = |e: ReadError| e.to_string();
    let missing =
        || "Dafür ist auf dieser Instanz kein Sprachmodell eingerichtet. Trag es von Hand ein.";
    let mut all = words.to_owned();
    if let Some(photo) = photo {
        let model = app.model().ok_or_else(missing)?;
        let bytes = photo.to_vec();
        let small = tokio::task::spawn_blocking(move || picture::prepare(&bytes)).await;
        let small = small.ok().flatten().ok_or(
            "Dieses Bild lässt sich nicht lesen. JPEG, PNG, WebP und GIF gehen, am besten als Bildschirmfoto.",
        )?;
        let seen = picture::words(app, &model, &small).await.map_err(say)?;
        all = format!("{all}\n{seen}");
    }
    let link = words
        .split_whitespace()
        .find(|w| w.starts_with("https://") || w.starts_with("http://"))
        .map(str::to_owned);
    // Only a link: the page says it better than anybody.
    if let (Some(link), None, 1) = (&link, photo, words.split_whitespace().count()) {
        match app.reader.read(link).await {
            Ok(r) => {
                let found = r.candidates.into_iter().take(30);
                return Ok(found.map(|c| Draft::from_candidate(c, tz)).collect());
            }
            Err(ReadError::Nothing) => {}
            Err(e) => return Err(say(e)),
        }
        let url = parse_address(link).map_err(say)?;
        let (url, body) = app.reader.allowed_page(url).await.map_err(say)?;
        all = llm::Page::of(url, &body).text;
    }
    if all.trim().is_empty() {
        return Err("Füg einen Text ein oder wähl ein Bild.".into());
    }
    let model = app.model().ok_or_else(missing)?;
    let notes = agent::read_note(app, &model, &all).await.map_err(say)?;
    let mut drafts: Vec<Draft> = notes.into_iter().map(Draft::from_note).collect();
    if let ([only], Some(link)) = (drafts.as_mut_slice(), link) {
        only.url = link;
    }
    Ok(drafts)
}

pub async fn create(
    State(app): State<App>,
    Me(me): Me,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<Response> {
    let mut sheet = Sheet::of(pairs);
    allowed(&app, &me, &sheet).await?;
    if sheet.drafts.len() > 1 {
        sheet.drafts.retain(|d| d.take);
    }
    let mut good = Vec::new();
    let mut problem = String::new();
    for d in &sheet.drafts {
        match d.candidate(&sheet, app.config.tz) {
            Ok(c) => good.push((d.clone(), c)),
            Err(why) => problem = why,
        }
    }
    if good.is_empty() && problem.is_empty() {
        problem = "Wähl mindestens ein Event aus.".into();
    }
    if !problem.is_empty() {
        return Ok(html(&EntryPage::again(&app, me, sheet, problem).await?)?.into_response());
    }
    let mut last = 0;
    let n = good.len();
    for (d, mut c) in good {
        c.source_uid = Some(format!("hand:{}", crate::auth::token()?));
        let venue = venue(&app, &me, &d, sheet.visibility).await?;
        discreet(&app, &mut c).await?;
        let _one_at_a_time = app.reading.lock().await;
        last = app.store.enter(me.id, &venue, &c).await?;
        app.store.set_circle(last, sheet.circle).await?;
        if sheet.going {
            app.store.answer(me.id, last, Answer::Yes, "web").await?;
        }
    }
    tell(&app, sheet.visibility);
    let to = match n {
        1 => format!("/event/{last}"),
        n => format!("/neu?fertig={n}"),
    };
    Ok(Redirect::to(&to).into_response())
}

/// The index hears of public events. Nobody waits for that.
fn tell(app: &App, v: Visibility) {
    if v == Visibility::Public {
        let app = app.clone();
        tokio::spawn(async move {
            if let Err(e) = crate::publish::publish(&app).await {
                tracing::error!("index: {e:#}");
            }
        });
    }
}

/// Everybody may keep events for themselves. What others see is up to those who look after
/// the venues, and those in a circle speak to their circle.
async fn allowed(app: &App, me: &Profile, sheet: &Sheet) -> Result<()> {
    if sheet.visibility != Visibility::Private && me.role < Role::Curator {
        return Err(AppError::Forbidden);
    }
    if let Some(id) = sheet.circle {
        let theirs = app.store.circle(id, me.id).await?;
        theirs.ok_or(AppError::NotFound)?;
    }
    Ok(())
}

/// Who comes to a private party is nobody's artist: names we do not know stay in the text.
async fn discreet(app: &App, c: &mut EventCandidate) -> Result<()> {
    if c.visibility != Visibility::Private {
        return Ok(());
    }
    let known = app.store.known_artists(&c.performers).await?;
    let unknown: Vec<String> = std::mem::take(&mut c.performers)
        .into_iter()
        .filter(|p| !known.iter().any(|k| k.to_lowercase() == p.to_lowercase()))
        .collect();
    c.performers = known;
    let said = c.description.clone().unwrap_or_default();
    let new: Vec<String> = unknown
        .into_iter()
        .filter(|p| !said.contains(p.as_str()) && !c.title.contains(p.as_str()))
        .collect();
    if !new.is_empty() {
        c.description = Some(format!("{said}\nMit {}", new.join(", ")).trim().to_owned());
    }
    Ok(())
}

/// The venue of this name, or a new one. A place for a private event belongs to its person.
async fn venue(app: &App, me: &Profile, d: &Draft, v: Visibility) -> Result<String> {
    let private = v == Visibility::Private;
    let either = [&d.venue, &d.address, &d.city]
        .into_iter()
        .find_map(|s| line(s, 80));
    let name = match either {
        Some(n) => n,
        None if private => "Privat".into(),
        None => return Err(AppError::Invalid("Wo ist es? Trag einen Ort ein.".into())),
    };
    let (address, city) = (
        line(&d.address, 120).unwrap_or_default(),
        line(&d.city, 80).unwrap_or_default(),
    );
    let plain = |s: &str| s.trim().to_lowercase();
    let known = app.store.venues_for(private.then_some(me.id)).await?;
    let same = known.iter().find(|k| {
        plain(&k.name) == plain(&name)
            && (city.is_empty() || k.city.is_empty() || plain(&k.city) == plain(&city))
            && k.profile_id.is_none_or(|p| p == me.id)
            // Two parties at "Privat" may be at two homes.
            && (k.profile_id.is_none() || plain(&k.address) == plain(&address))
    });
    if let Some(k) = same {
        return Ok(k.id.clone());
    }
    let mut place = Venue {
        name,
        address,
        city,
        ..Venue::default()
    };
    if private {
        place.id = format!("privat-{}", &crate::auth::token()?[..20]);
        app.store.save_place(me.id, &place).await?;
        return Ok(place.id);
    }
    let base = slug(&place.name);
    place.id.clone_from(&base);
    let mut n = 2;
    while app.store.venue(&place.id).await?.is_some() {
        place.id = format!("{base}-{n}");
        n += 1;
    }
    app.store.save_venue(&place).await?;
    if v == Visibility::Public {
        let (app, id) = (app.clone(), place.id.clone());
        tokio::spawn(async move {
            if let Err(e) = whereabouts::find(&app, &id).await {
                tracing::error!("{id}: {e:#}");
            }
        });
    }
    Ok(place.id)
}

async fn mine(app: &App, me: &Profile, id: i64) -> Result<EventRow> {
    let event = app.store.event_for(id, me.id).await?;
    let event = event.ok_or(AppError::NotFound)?;
    if app.store.is_theirs(&event, me.id).await? {
        Ok(event)
    } else {
        Err(AppError::Forbidden)
    }
}

pub async fn edit(State(app): State<App>, Me(me): Me, Path(id): Path<i64>) -> Result<Html<String>> {
    let e = mine(&app, &me, id).await?;
    let venue = app.store.venue_for(&e.venue_id, me.id).await?;
    let venue = venue.unwrap_or_default();
    let draft = Draft {
        address: venue.address,
        ..Draft::from_candidate(
            EventCandidate {
                schema_type: e.kind(),
                end_date: e.end_date,
                all_day: e.all_day,
                venue_name: Some(venue.name),
                city: Some(venue.city),
                description: e.description.clone(),
                url: e.url.clone(),
                ticket_url: e.ticket_url.clone(),
                price: e.price.clone(),
                sales: e.sales.clone(),
                performers: e.artists.iter().map(|a| a.name.clone()).collect(),
                ..EventCandidate::new(e.title.clone(), e.start_date)
            },
            app.config.tz,
        )
    };
    let form = EntryPage::new(&app, me, vec![draft]).await?;
    html(&EntryPage {
        page: Page {
            title: "Event bearbeiten".into(),
            ..form.page.clone()
        }
        .back(format!("/event/{id}"), e.title.clone()),
        edit: Some(id),
        who: match e.visibility.as_str() {
            "private" => who(Visibility::Private, e.circle_id),
            "public" => who(Visibility::Public, None),
            _ => who(Visibility::Circle, None),
        },
        cancelled: e.cancelled(),
        ..form
    })
}

pub async fn change(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<Response> {
    let e = mine(&app, &me, id).await?;
    let sheet = Sheet::of(pairs);
    allowed(&app, &me, &sheet).await?;
    let Some(d) = sheet.drafts.first() else {
        return Err(AppError::Invalid("Das Event braucht einen Namen.".into()));
    };
    let mut c = match d.candidate(&sheet, app.config.tz) {
        Ok(c) => c,
        Err(why) => {
            let form = EntryPage::again(&app, me, sheet, why).await?;
            return Ok(html(&EntryPage {
                edit: Some(id),
                ..form
            })?
            .into_response());
        }
    };
    c.source_uid = Some(format!("hand:{}", crate::auth::token()?));
    let venue = venue(&app, &me, d, sheet.visibility).await?;
    discreet(&app, &mut c).await?;
    let _one_at_a_time = app.reading.lock().await;
    if sheet.visibility == Visibility::Private && sheet.circle != e.circle_id {
        // Those who saw it before learn nothing of what is new.
        app.store.set_circle(e.id, None).await?;
    }
    app.store.rewrite(e.id, &venue, &c).await?;
    app.store.set_circle(e.id, sheet.circle).await?;
    // Also if it is no longer public: the index forgets it.
    tell(&app, Visibility::Public);
    Ok(Redirect::to(&format!("/event/{id}")).into_response())
}

pub async fn delete(State(app): State<App>, Me(me): Me, Path(id): Path<i64>) -> Result<Redirect> {
    let e = mine(&app, &me, id).await?;
    app.store.delete_event(e.id).await?;
    tell(&app, Visibility::Public);
    Ok(Redirect::to("/"))
}
