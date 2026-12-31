//! The desk where agents from outside work: which venues wait, and events they bring
//! (ADR 0019). The HTTP interface and the MCP server are two doors to the same desk.

use crate::pages::slug;
use crate::style;
use crate::{labels, publish, recognise, schedule, App};
use chrono::{DateTime, NaiveDate, Utc};
use happenings_core::{classify, web_url, EventCandidate, EventStatus, Sale, SchemaType};
use happenings_extract_llm::when;
use happenings_network::{accept_event, line};
use happenings_store::{Outcome, RunResult, Venue};
use serde::{Deserialize, Serialize};

/// Something the agent can put right.
#[derive(Debug)]
pub enum DeskError {
    Invalid(String),
    Internal(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for DeskError {
    fn from(e: E) -> Self {
        DeskError::Internal(e.into())
    }
}

type Result<T> = std::result::Result<T, DeskError>;

fn invalid(text: impl Into<String>) -> DeskError {
    DeskError::Invalid(text.into())
}

#[derive(Debug, Clone, Serialize)]
pub struct VenueCard {
    pub id: String,
    pub name: String,
    pub city: String,
    /// Address to read.
    pub url: Option<String>,
    /// `true`: nobody can read it but an agent, and it is due.
    pub needs_reading: bool,
    /// Why, if something is wrong.
    pub problem: Option<String>,
    pub last_read: Option<DateTime<Utc>>,
    pub upcoming_events: usize,
}

/// Venues we read ourselves. What only peers read is their business.
pub async fn venues(app: &App) -> Result<Vec<VenueCard>> {
    let channels = app.store.channels().await?;
    let events = app.store.upcoming(Utc::now()).await?;
    let mut out = Vec::new();
    for v in app.store.venues().await? {
        let own: Vec<_> = channels
            .iter()
            .filter(|c| c.venue_id == v.id && matches!(c.kind.as_str(), "web" | "agent"))
            .collect();
        if own.is_empty() {
            continue;
        }
        // One working source is enough.
        let stuck = own.iter().all(|c| c.last_error.is_some());
        let doubt = own.iter().find_map(|c| c.doubt.clone());
        out.push(VenueCard {
            url: own.first().map(|c| c.url.clone()).or(v.url),
            needs_reading: stuck,
            problem: own
                .iter()
                .find_map(|c| c.last_error.clone())
                .filter(|_| stuck)
                .or(doubt.map(|d| format!("{d} A person has to say what this is."))),
            last_read: own.iter().filter_map(|c| c.last_success).max(),
            upcoming_events: events.iter().filter(|e| e.venue_id == v.id).count(),
            id: v.id,
            name: v.name,
            city: v.city,
        });
    }
    // Those that wait come first, longest first.
    out.sort_by_key(|v| (!v.needs_reading, v.last_read));
    Ok(out)
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Brought {
    pub title: String,
    pub start: String,
    pub end: Option<String>,
    pub kind: Option<String>,
    pub price: Option<String>,
    pub description: Option<String>,
    pub artists: Vec<String>,
    pub url: Option<String>,
    pub ticket_url: Option<String>,
    pub cancelled: bool,
    /// Stable id at the source, if there is one.
    pub uid: Option<String>,
    /// When tickets go on sale, if there is a date or several rounds.
    pub sales: Vec<Round>,
}

/// One round of a sale. Times like those of events.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Round {
    pub label: String,
    pub start: String,
    pub end: Option<String>,
    /// How it works: a lottery, a registration, tickets with names.
    pub note: Option<String>,
}

impl Round {
    fn sale(self, tz: chrono_tz::Tz) -> Option<Sale> {
        let (start, all_day) = when(&self.start, tz)?;
        Some(Sale {
            label: self.label,
            start,
            all_day,
            end: self.end.and_then(|e| when(&e, tz)).map(|e| e.0),
            note: self.note,
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Parcel {
    pub venue: String,
    /// Page the events are from.
    pub source: Option<String>,
    /// Model that read them.
    pub model: Option<String>,
    pub events: Vec<Brought>,
}

#[derive(Debug, Default, Serialize)]
pub struct Thanks {
    pub taken: usize,
    pub new: usize,
    pub changed: usize,
    /// Events that were not taken, and why.
    pub refused: Vec<String>,
}

pub async fn submit(app: &App, p: Parcel) -> Result<Thanks> {
    let venue = app
        .store
        .venue(&p.venue)
        .await?
        .ok_or_else(|| invalid(format!("no venue with id {:?}; ask for the list", p.venue)))?;
    if p.events.len() > 300 {
        return Err(invalid("at most 300 events at once"));
    }
    let channels = app.store.channels().await?;
    let own: Vec<_> = channels
        .iter()
        .filter(|c| c.venue_id == venue.id && c.is_own() && c.kind != "demo")
        .collect();
    let source = p
        .source
        .as_deref()
        .and_then(web_url)
        .or_else(|| own.first().map(|c| c.url.clone()))
        .or(venue.url)
        .ok_or_else(|| invalid("source: the address of the page is missing"))?;
    let channel = match own.iter().find(|c| c.url == source).or(own.first()) {
        Some(c) => (*c).clone(),
        None => {
            let id = app.store.add_channel(&venue.id, &source, "web", 72).await?;
            app.store
                .channel(id)
                .await?
                .ok_or_else(|| invalid("channel disappeared"))?
        }
    };

    if channel.doubt.is_some() {
        return Err(invalid(
            "this link may belong to many venues; a person has to say what it is first",
        ));
    }

    let now = Utc::now();
    let mut thanks = Thanks::default();
    let mut good = Vec::new();
    for b in p.events {
        let title = b.title.clone();
        match candidate(b, &source, p.model.as_deref(), app, now) {
            Ok(c) => good.push(c),
            Err(why) => thanks.refused.push(format!("{title:?}: {why}")),
        }
    }
    // What people do not want from this source was no mistake of the agent.
    thanks.taken = good.len();
    let good = schedule::wanted(app, &channel, good).await?;
    let _one_at_a_time = app.reading.lock().await;
    for c in &good {
        match app.store.observe(channel.id, &venue.id, c).await? {
            Outcome::New => thanks.new += 1,
            Outcome::Changed => thanks.changed += 1,
            Outcome::Merged | Outcome::Seen => {}
        }
    }
    // An empty list is an answer, too: there is nothing on. A list of mistakes is not.
    if thanks.taken > 0 || thanks.refused.is_empty() {
        let read = RunResult::Read {
            extractor: "agent".into(),
            raw_hash: String::new(),
            feed_url: channel.feed_url.clone(),
            pages: channel.pages.clone(),
        };
        app.store.finish_run(channel.id, &read).await?;
    }
    drop(_one_at_a_time);
    tracing::info!(
        "{}: an agent brought {} events, {} new",
        venue.id,
        thanks.taken,
        thanks.new
    );
    if thanks.new + thanks.changed > 0 {
        let app = app.clone();
        // The agent need not wait for the index.
        tokio::spawn(async move {
            if let Err(e) = publish::publish(&app).await {
                tracing::error!("index: {e:#}");
            }
        });
    }
    Ok(thanks)
}

pub fn candidate(
    b: Brought,
    source: &str,
    model: Option<&str>,
    app: &App,
    now: DateTime<Utc>,
) -> std::result::Result<EventCandidate, &'static str> {
    let title = line(&b.title, 200).ok_or("title is missing")?;
    let (start, all_day) = when(&b.start, app.config.tz)
        .ok_or("start: use YYYY-MM-DDTHH:MM (local time) or YYYY-MM-DD")?;
    let url = b.url.as_deref().and_then(web_url);
    let kind: SchemaType = b.kind.and_then(|k| k.parse().ok()).unwrap_or_default();
    let sales: Option<Vec<Sale>> = b.sales.into_iter().map(|r| r.sale(app.config.tz)).collect();
    let mut c = EventCandidate {
        sales: sales.ok_or("sales: start needs a date like the one of an event")?,
        source_uid: b
            .uid
            .and_then(|u| line(&u, 300))
            .or_else(|| url.clone().filter(|u| u != source)),
        schema_type: match kind {
            SchemaType::Event => {
                classify::guess(&title, b.description.as_deref().unwrap_or_default())
            }
            k => k,
        },
        end_date: b
            .end
            .and_then(|e| when(&e, app.config.tz))
            .map(|e| e.0)
            .filter(|e| *e > start),
        all_day,
        price: b.price,
        description: b.description,
        performers: b.artists,
        url,
        ticket_url: b.ticket_url,
        status: if b.cancelled {
            EventStatus::Cancelled
        } else {
            EventStatus::Scheduled
        },
        ..EventCandidate::new(title, start)
    };
    c.provenance.source = source.to_owned();
    c.provenance.extractor = "agent".into();
    c.provenance.model = model.map(str::to_owned);
    accept_event(c, now).ok_or("it is over, or more than a year away")
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NewVenue {
    pub name: String,
    pub url: String,
    pub city: String,
    pub address: String,
}

/// Adds a venue, or returns the one of that name.
pub async fn add_venue(app: &App, n: NewVenue) -> Result<VenueCard> {
    let name = line(&n.name, 80).ok_or_else(|| invalid("name is missing"))?;
    let url = crate::reader::parse_address(&n.url)
        .map_err(|_| invalid("url: the address of the programme page is missing"))?;
    if recognise::is_profile(&url) || recognise::by_address(&url).is_some() {
        return Err(invalid(
            "url: this is a profile, a ticket shop or a page about the venue; give the venue's own website",
        ));
    }
    let base = slug(&name);
    let mut id = base.clone();
    let mut i = 2;
    while app.store.venue(&id).await?.is_some_and(|v| v.name != name) {
        id = format!("{base}-{i}");
        i += 1;
    }
    if app.store.venue(&id).await?.is_none() {
        let mut v = Venue {
            id: id.clone(),
            name,
            city: line(&n.city, 80).unwrap_or_default(),
            address: line(&n.address, 120).unwrap_or_default(),
            url: Some(url.to_string()),
            ..Venue::default()
        };
        if !v.address.is_empty() {
            let place = format!("{}, {}", v.address, v.city);
            if let Some(p) = crate::geocode::find(app, &place).await {
                (v.lat, v.lon) = (Some(p.lat), Some(p.lon));
            }
        }
        app.store.save_venue(&v).await?;
        if let Ok(style) = style::read(&app.reader, url.as_str()).await {
            // The logo waits for the person's yes.
            let look = style.unmarked();
            if let Err(e) = crate::pages::venues::dress(app, &id, &look).await {
                tracing::warn!("{id}: {e:?}");
            }
        }
        let channel = app.store.add_channel(&id, url.as_str(), "web", 72).await?;
        if let Some(c) = app.store.channel(channel).await? {
            // Maybe there is a feed and no agent is needed.
            let _ = schedule::run(app, &c).await?;
        }
    }
    venues(app)
        .await?
        .into_iter()
        .find(|v| v.id == id)
        .ok_or_else(|| invalid("a venue of this name is already known from the network"))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Search {
    /// Words in title, venue, artists, kind or description.
    pub q: String,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub venue: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct Hit {
    pub id: i64,
    pub title: String,
    pub kind: &'static str,
    /// Local time.
    pub start: String,
    pub venue: String,
    pub city: String,
    pub price: Option<String>,
    pub artists: Vec<String>,
    pub cancelled: bool,
    pub url: Option<String>,
    pub page: String,
}

pub async fn search(app: &App, s: Search) -> Result<Vec<Hit>> {
    let venues = app.store.venues().await?;
    let words: Vec<String> =
        s.q.to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
    let mut out = Vec::new();
    for e in app.store.upcoming(Utc::now()).await? {
        let local = e.start_date.with_timezone(&app.config.tz);
        let day = local.date_naive();
        let last = e.ends().with_timezone(&app.config.tz).date_naive();
        if s.from.is_some_and(|f| last < f)
            || s.to.is_some_and(|t| day > t)
            || s.venue.as_ref().is_some_and(|v| *v != e.venue_id)
        {
            continue;
        }
        let v = venues.iter().find(|v| v.id == e.venue_id);
        let (venue, city) = v.map_or(("", ""), |v| (&v.name, &v.city));
        let artists: Vec<String> = e.artists.iter().map(|a| a.name.clone()).collect();
        let text = format!(
            "{} {venue} {city} {} {} {} {}",
            e.title,
            labels::kind(e.kind()),
            e.kind().as_str(),
            artists.join(" "),
            e.description.as_deref().unwrap_or_default()
        )
        .to_lowercase();
        if !words.iter().all(|w| text.contains(w)) {
            continue;
        }
        out.push(Hit {
            id: e.id,
            kind: e.kind().as_str(),
            start: if e.all_day {
                day.to_string()
            } else {
                local.format("%Y-%m-%dT%H:%M").to_string()
            },
            venue: venue.to_owned(),
            city: city.to_owned(),
            cancelled: e.cancelled(),
            page: format!("{}/event/{}", app.config.public_url, e.id),
            title: e.title,
            price: e.price,
            url: e.url,
            artists,
        });
        if out.len() >= s.limit.unwrap_or(50).clamp(1, 200) {
            break;
        }
    }
    Ok(out)
}

/// The key agents show at the door. `None`: the door is closed.
pub async fn key(app: &App) -> anyhow::Result<Option<String>> {
    Ok(match app.store.instance("agent_key").await? {
        Some(k) => Some(k).filter(|k| !k.is_empty()),
        None => app.config.agent_key.clone(),
    })
}
