//! Reads the websites of followed artists and takes in what is near (ADR 0024).
//!
//! Organisers without a house are much the same: their events are at changing places, too
//! (ADR 0029).
//!
//! A tour finds events, it does not research them: it ends where they are observed.

use crate::agent::{self, Memory};
use crate::area::{Area, Spot};
use crate::present::ARTIST_RADIUS_KM;
use crate::progress::Kind;
use crate::reader::{parse_address, ReadError};
use crate::{geocode, pages as web, recognise, App};
use chrono::{DateTime, Duration, Utc};
use happenings_core::geo::{distance_km, Point};
use happenings_core::{choice, matching, EventCandidate};
use happenings_store::{Artist, Channel, EventRow, Locality, Outcome, Settings, Tour, Venue};

/// Venues of the same name so close to each other are one.
const SAME_PLACE_KM: f64 = 30.0;

/// Where a follower is, and how far they go for an artist.
struct Reach {
    home: Point,
    km: f64,
    /// Whoever looks around further than that gets to see what is there.
    wide: Option<(Area, Settings)>,
}

impl Reach {
    fn holds(&self, l: &Locality) -> bool {
        let wide = self.wide.as_ref();
        distance_km(self.home, l.at) <= self.km
            || wide.is_some_and(|(area, s)| area.holds(s, Spot::from(l)))
    }

    /// Changes whenever something else may be in reach.
    fn state(&self) -> String {
        let place = format!("{:.2},{:.2},{:.0}", self.home.lat, self.home.lon, self.km);
        match &self.wide {
            Some((a, s)) => format!("{place},{},{},{}", a.as_str(), s.state, s.country),
            None => place,
        }
    }
}

/// Do we look for dates there? Platforms, calendars for everybody and encyclopedias are only
/// linked to, and so is somebody's page in the Fediverse.
pub fn is_read(url: &str) -> bool {
    let Ok(url) = parse_address(url) else {
        return false;
    };
    !recognise::is_profile(&url)
        && recognise::by_address(&url).is_none()
        && !url.path().starts_with("/@")
}

/// The pages of an artist that are read: the website, and what else has dates.
pub fn pages(a: &Artist) -> Vec<String> {
    let mut all: Vec<String> = a.url.iter().cloned().collect();
    for l in a.links.lines().filter(|l| is_read(l)) {
        if !all.iter().any(|p| p == l) {
            all.push(l.to_owned());
        }
    }
    all
}

pub fn is_ahead(c: &EventCandidate, now: DateTime<Utc>) -> bool {
    c.end_date.unwrap_or(c.start_date + Duration::hours(24)) > now
}

/// Once a minute, after the venues. `true` if there is news.
pub async fn round(app: &App) -> anyhow::Result<bool> {
    let mut news = false;
    for artist in app.store.touring().await? {
        for url in pages(&artist) {
            news |= turn(app, &artist, &url).await?;
        }
    }
    Ok(news)
}

/// One page, if it is due.
async fn turn(app: &App, artist: &Artist, url: &str) -> anyhow::Result<bool> {
    let mut tour = app.store.tour(artist.id, url).await?;
    let error = tour.last_error.as_deref();
    let error = error.filter(|_| tour.last_run.is_some());
    let due = agent::due_again(app, error).await?;
    if due.unwrap_or_else(|| tour.is_due(Utc::now())) {
        let before = tour.found.clone();
        let page = format!("/kuenstler/{}", artist.id);
        let at_work = app.bench.begin(Kind::Tour, &artist.name, page);
        read(app, artist, &mut tour).await?;
        drop(at_work);
        app.count(Kind::Tour).await;
        if tour.found != before {
            tour.reach.clear();
        }
        // Somebody took the link away while it was read.
        let now = app.store.artist(artist.id).await?;
        if !now.is_some_and(|a| pages(&a).iter().any(|p| p == url)) {
            return Ok(false);
        }
        app.store.save_tour(&tour).await?;
    }
    place(app, artist, tour).await
}

/// Feed, event data, language model, like for a venue.
async fn read(app: &App, artist: &Artist, tour: &mut Tour) -> anyhow::Result<()> {
    let known = tour.feed_url.as_deref().unwrap_or(&tour.url);
    let mut reading = app.reader.read(known).await;
    if reading.is_err() && tour.feed_url.is_some() {
        reading = app.reader.read(&tour.url).await;
    }
    if let (Err(ReadError::Nothing), Some(model)) = (&reading, &app.model()) {
        let memory = Memory {
            pages: tour.pages.as_deref(),
            hash: tour.raw_hash.as_deref(),
            tour: true,
            cause: agent::Cause::tour(artist.id),
            ..Memory::default()
        };
        reading = agent::visit(app, model, &tour.url, &artist.name, memory).await;
    }
    tour.last_run = Some(Utc::now());
    match reading {
        Ok(r) => {
            if tour.raw_hash.as_deref() != Some(r.raw_hash.as_str()) {
                let dates: Vec<_> = r
                    .candidates
                    .into_iter()
                    .map(|c| of_artist(c, artist))
                    .collect();
                tracing::info!("{}: {} dates", tour.url, dates.len());
                tour.set_dates(&dates)?;
                tour.raw_hash = Some(r.raw_hash);
                tour.feed_url = r.feed_url;
                if !r.pages.is_empty() {
                    tour.pages = Some(r.pages.join("\n"));
                }
            }
            tour.extractor = Some(r.extractor.into());
            tour.last_success = tour.last_run;
            tour.last_error = None;
        }
        Err(e) => {
            tracing::warn!("{}: {e}", tour.url);
            tour.last_error = Some(e.to_string());
        }
    }
    Ok(())
}

/// Whose website it is plays there, whether or not every date says so.
fn of_artist(mut c: EventCandidate, artist: &Artist) -> EventCandidate {
    let name = artist.name.to_lowercase();
    if !c.performers.iter().any(|p| p.to_lowercase() == name) {
        c.performers.insert(0, artist.name.clone());
    }
    if c.source_uid.is_none() {
        // Without it every look would count as another merger.
        let place = web::slug(&locality(&c).unwrap_or_default());
        c.source_uid = Some(format!("{}#{place}", c.start_date.format("%Y%m%d")));
    }
    c
}

/// What to ask the map for: the city, or whatever a calendar says about the place.
fn locality(c: &EventCandidate) -> Option<String> {
    c.city.clone().or_else(|| c.venue_name.clone())
}

/// Hands dates near a follower to matching, unless that was done for the same people.
async fn place(app: &App, artist: &Artist, mut tour: Tour) -> anyhow::Result<bool> {
    let reach = reach(app, Some(artist.id)).await?;
    let mut state: Vec<String> = reach.iter().map(Reach::state).collect();
    state.sort();
    state.dedup();
    // Never empty: that means "not placed yet".
    let state = format!("for {}", state.join(";"));
    let doubtful = format!("{state} ? {}", Utc::now().date_naive());
    if tour.reach == state || tour.reach == doubtful {
        return Ok(false);
    }
    let now = Utc::now();
    let (mut new, mut unknown) = (0, false);
    for c in tour.dates() {
        let end = c.end_date.unwrap_or(c.start_date + Duration::hours(24));
        let (Some(place), Some(name)) = (locality(&c), c.venue_name.clone()) else {
            continue;
        };
        if end < now || reach.is_empty() {
            continue;
        }
        let Some(point) = locate(app, &place).await? else {
            unknown = true;
            continue;
        };
        if !reach.iter().any(|r| r.holds(&point)) {
            continue;
        }
        let venue = venue(app, &name, c.city.as_deref().unwrap_or_default(), point.at).await?;
        let channel = app.store.tour_channel(&venue, &tour.url).await?;
        let _one_at_a_time = app.reading.lock().await;
        let outcome = app.store.observe(channel, &venue, &c).await?;
        new += usize::from(matches!(outcome, Outcome::New | Outcome::Changed));
    }
    tour.reach = if unknown { doubtful } else { state };
    app.store.save_tour(&tour).await?;
    if new > 0 {
        tracing::info!("{}: {new} dates near", artist.name);
    }
    Ok(new > 0)
}

/// For an organiser without a chosen city: for whom their events were placed. It belongs to
/// what has to stay the same, so somebody new here gets to see what is near them.
pub async fn reach_state(app: &App, c: &Channel) -> anyhow::Result<String> {
    if !c.rules.roams || !c.rules.cities.is_empty() {
        return Ok(String::new());
    }
    let mut state: Vec<String> = reach(app, None).await?.iter().map(Reach::state).collect();
    state.sort();
    state.dedup();
    // Where people live stays out of it.
    let digest = agent::fingerprint(state.iter().map(String::as_str));
    Ok(format!(" for {digest}"))
}

/// Where an organiser's event belongs: its channel and venue. `None`: too far away for
/// everybody here. Without a place it stays with the organiser.
pub async fn settle(
    app: &App,
    channel: &Channel,
    mut c: EventCandidate,
) -> anyhow::Result<Option<(i64, String, EventCandidate)>> {
    let cities = &channel.rules.cities;
    if c.city.is_none() {
        c.city = choice::city(&c, cities).map(str::to_owned);
    }
    let point = match locality(&c) {
        Some(place) => locate(app, &place).await?,
        None => None,
    };
    if let (Some(at), true) = (&point, cities.is_empty()) {
        let reach = reach(app, None).await?;
        if !reach.iter().any(|r| r.holds(at)) {
            return Ok(None);
        }
    }
    let (Some(at), Some(name)) = (point, c.venue_name.clone()) else {
        return Ok(Some((channel.id, channel.venue_id.clone(), c)));
    };
    let venue = venue(app, &name, c.city.as_deref().unwrap_or_default(), at.at).await?;
    let id = app.store.tour_channel(&venue, &channel.url).await?;
    Ok(Some((id, venue, c)))
}

/// An organiser named only the city, and the page of the event says for machines which hall it
/// is. `declared`: the events of that page.
pub async fn move_in(
    app: &App,
    event: &EventRow,
    declared: Vec<EventCandidate>,
) -> anyhow::Result<()> {
    let Some(spot) = event.spot() else {
        return Ok(());
    };
    let day = |t: DateTime<Utc>| t.with_timezone(&app.config.tz).date_naive();
    let mut there = declared
        .into_iter()
        .filter(|c| day(c.start_date) == day(event.start_date));
    let Some((mut c, name)) = there.find_map(|c| Some((c.clone(), c.venue_name?))) else {
        return Ok(());
    };
    let channels = app.store.channels().await?;
    let own = |c: &&Channel| c.venue_id == event.venue_id && c.rules.roams;
    let Some(own) = channels.iter().find(own) else {
        return Ok(());
    };
    let city = c.city.get_or_insert(spot.city).clone();
    let venue = venue(app, &name, &city, spot.at).await?;
    if venue == event.venue_id {
        return Ok(());
    }
    let channel = app.store.tour_channel(&venue, &own.url).await?;
    let _one_at_a_time = app.reading.lock().await;
    app.store.move_in(event.id, channel, &venue, &c).await?;
    Ok(())
}

/// Nobody here has a place on the map, so nothing at changing places counts as near.
pub async fn homeless(app: &App) -> anyhow::Result<bool> {
    Ok(reach(app, None).await?.is_empty())
}

/// `None`: everybody here, whoever they follow.
async fn reach(app: &App, artist: Option<i64>) -> anyhow::Result<Vec<Reach>> {
    let mut out = Vec::new();
    let today = Utc::now().with_timezone(&app.config.tz).date_naive();
    for p in app.store.profiles().await? {
        let (Some(lat), Some(lon)) = (p.settings.lat, p.settings.lon) else {
            continue;
        };
        let follows = app.store.follows(p.id).await?.artists;
        if artist.is_none_or(|a| follows.contains(&a)) {
            out.push(Reach {
                home: Point { lat, lon },
                km: p.settings.radius_km.max(ARTIST_RADIUS_KM),
                wide: Some((Area::of(&p.settings), p.settings.clone()))
                    .filter(|w| w.0 > Area::Near),
            });
            let cities = p.settings.elsewhere.iter().filter(|c| !c.over(today));
            out.extend(cities.map(|c| Reach {
                home: Point {
                    lat: c.lat,
                    lon: c.lon,
                },
                km: c.radius_km,
                wide: None,
            }));
        }
    }
    Ok(out)
}

async fn locate(app: &App, place: &str) -> anyhow::Result<Option<Locality>> {
    if let Some(known) = app.store.locality(place).await? {
        return Ok(known);
    }
    let found = geocode::look(app, place).await.map(|p| Locality {
        at: p.at,
        city: p.city,
        state: p.state,
        country: p.country,
        osm_id: p.osm_id,
    });
    app.store.set_locality(place, found.as_ref()).await?;
    Ok(found)
}

/// The venue we know under this name around there, or a new one.
pub(crate) async fn venue(
    app: &App,
    name: &str,
    city: &str,
    around: Point,
) -> anyhow::Result<String> {
    // Calendars write "Columbiahalle, Columbiadamm 13, Berlin".
    let (name, address) = match name.split_once(',') {
        Some((n, rest)) if city.is_empty() => (n.trim(), rest.trim()),
        _ => (name, ""),
    };
    let known = app.store.venues().await?;
    let near = |v: &Venue| match v.point() {
        Some(p) => distance_km(p, around) <= SAME_PLACE_KM,
        None => !city.is_empty() && v.city.to_lowercase() == city.to_lowercase(),
    };
    let best = known
        .iter()
        .filter(|v| near(v))
        .map(|v| (matching::similarity(&v.name, name), v))
        .filter(|(s, _)| *s >= 0.85)
        .max_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, v)) = best {
        // On a floor only if the event's page says so: it belongs to the venue.
        let whole = v.part_of.as_ref().filter(|_| v.floor);
        return Ok(whole.unwrap_or(&v.id).clone());
    }
    let whole = [name, address, city]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    // The hall itself if the map knows it, and if it is not one of the same name elsewhere.
    let exact = locate(app, &whole)
        .await?
        .filter(|l| distance_km(l.at, around) <= SAME_PLACE_KM);
    // Under another spelling, perhaps.
    let here = exact.as_ref().and_then(|l| l.osm_id.as_ref());
    if let Some(v) = known
        .iter()
        .find(|v| here.is_some() && v.osm_id.as_ref() == here)
    {
        return Ok(v.id.clone());
    }
    let at = exact.map_or(around, |l| l.at);
    let slug = web::slug(name);
    let mut id = slug.clone();
    let mut n = 2;
    while known.iter().any(|v| v.id == id) {
        id = format!("{slug}-{n}");
        n += 1;
    }
    app.store
        .save_venue(&Venue {
            id: id.clone(),
            name: name.to_owned(),
            address: address.to_owned(),
            city: city.to_owned(),
            lat: Some(at.lat),
            lon: Some(at.lon),
            ..Venue::default()
        })
        .await?;
    Ok(id)
}
