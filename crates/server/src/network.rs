//! Exchange with other instances (ADR 0016): what we give, and reading those we follow.
//!
//! Everybody speaks for themselves: we hand out only what we read ourselves, signed, and take
//! only what the peer itself has signed. What arrives goes through the same matching as a
//! website, in a channel of its own.

use crate::reader::{self, ReadError};
use crate::schedule::Tally;
use crate::{publish, App};
use anyhow::Context;
use chrono::{DateTime, Duration, Utc};
use happenings_core::web_url;
use happenings_network::{self as net, Body, Card, Identity, Signed, Snapshot, FORMAT};
use happenings_store::{Channel, Outcome, Peer, Venue};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// Where every instance introduces itself.
pub const CARD: &str = "/.well-known/happenings";
pub const RECORDS: &str = "/net/v1/records";
/// Pages of one peer in one go; the rest follows next time.
const MAX_PAGES: usize = 40;
/// More than a region, less than an attack.
const MAX_RECORDS: usize = 5000;

type Result<T, E = SyncError> = std::result::Result<T, E>;

/// Why a peer could not be read, in words for its owner's page.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("{0}")]
    Read(#[from] ReadError),
    #[error("Dort antwortet keine happenings-Instanz, die teilt")]
    NoCard,
    #[error("Die Instanz spricht eine neuere Version. Aktualisiere happenings.")]
    Format,
    #[error("Das ist diese Instanz selbst")]
    Myself,
    #[error("Unter dieser Adresse ist jetzt eine andere Instanz. Wenn das stimmt, entferne sie und folge ihr neu.")]
    KeyChanged,
    #[error("Dieser Instanz folgst du schon unter einer anderen Adresse")]
    Twice,
    #[error("Dort antwortet kein happenings-Index")]
    NoIndex,
    #[error("Interner Fehler, siehe Protokoll")]
    Internal(#[from] anyhow::Error),
}

impl From<happenings_store::StoreError> for SyncError {
    fn from(e: happenings_store::StoreError) -> Self {
        SyncError::Internal(e.into())
    }
}

// What we give

pub async fn sharing(app: &App) -> anyhow::Result<bool> {
    Ok(match app.store.instance("share").await? {
        Some(v) => v == "1",
        None => app.config.share,
    })
}

/// May an index show our venues in the Fediverse? Only what is shared at all.
pub async fn fediverse(app: &App) -> anyhow::Result<bool> {
    let on = match app.store.instance("fediverse").await? {
        Some(v) => v == "1",
        None => app.config.fediverse,
    };
    Ok(on && sharing(app).await?)
}

/// What we say about ourselves with every delivery.
pub async fn hello(app: &App, me: &Identity) -> anyhow::Result<Signed> {
    let networks = match fediverse(app).await? {
        true => vec![happenings_output_activitypub::NETWORK.into()],
        false => Vec::new(),
    };
    let body = Body::Instance {
        name: name(app).await?,
        networks,
    };
    Ok(me.sign("instance", Utc::now(), body))
}

pub async fn name(app: &App) -> anyhow::Result<String> {
    Ok(match app.store.instance("name").await? {
        Some(n) => n,
        None => app.config.name.clone().unwrap_or_else(|| {
            url::Url::parse(&app.config.public_url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_else(|| "happenings".into())
        }),
    })
}

pub async fn identity(app: &App) -> anyhow::Result<Identity> {
    Identity::from_seed(&app.store.seed().await?).context("key of this instance")
}

pub async fn card(app: &App) -> anyhow::Result<Card> {
    Ok(Card {
        format: FORMAT,
        name: name(app).await?,
        key: identity(app).await?.key(),
        records: RECORDS.into(),
        paged: false,
    })
}

pub fn etag(body: &str) -> String {
    let digest = Sha256::digest(body);
    let short: String = digest.iter().take(12).map(|b| format!("{b:02x}")).collect();
    format!("\"{short}\"")
}

// What we take

/// Reads a peer now. `fresh` asks even if nothing seems to have changed.
pub async fn sync(app: &App, peer: &Peer, fresh: bool) -> Result<Tally> {
    let result = take(app, peer, fresh).await;
    match &result {
        Ok((tally, etag)) => {
            app.store.finish_sync(peer.id, Ok(etag.as_deref())).await?;
            if tally.found > 0 {
                tracing::info!(
                    "peer {}: {} found, {} new, {} changed",
                    peer.url,
                    tally.found,
                    tally.new,
                    tally.changed
                );
            }
        }
        Err(e) => {
            match e {
                SyncError::Internal(e) => tracing::error!("peer {}: {e:#}", peer.url),
                e => tracing::warn!("peer {}: {e}", peer.url),
            }
            app.store.finish_sync(peer.id, Err(&e.to_string())).await?;
        }
    }
    result.map(|(tally, _)| tally)
}

/// Asks who is there and makes sure it is still the same instance as last time.
async fn meet(app: &App, peer: &Peer) -> Result<Card> {
    let card = app.reader.text(&format!("{}{CARD}", peer.url), None).await;
    let text = match card {
        Ok(Some((text, _))) => text,
        Ok(None) | Err(ReadError::Status(404)) => return Err(SyncError::NoCard),
        Err(e) => return Err(e.into()),
    };
    let card: Card = serde_json::from_str(&text).map_err(|_| SyncError::NoCard)?;
    if card.format > FORMAT {
        return Err(SyncError::Format);
    }
    if !net::is_key(&card.key) {
        return Err(SyncError::NoCard);
    }
    if card.key == identity(app).await?.key() {
        return Err(SyncError::Myself);
    }
    // Behind an index the address names the key, so the index cannot swap it either.
    let named = peer.url.split_once("/i/").map(|(_, k)| k);
    if peer.key.as_deref().or(named).is_some_and(|k| k != card.key) {
        return Err(SyncError::KeyChanged);
    }
    let twice = |p: &Peer| p.id != peer.id && p.key.as_ref() == Some(&card.key);
    if app.store.peers().await?.iter().any(twice) {
        return Err(SyncError::Twice);
    }
    let name = net::line(&card.name, 60).unwrap_or_else(|| peer.url.clone());
    app.store.meet_peer(peer.id, &name, &card.key).await?;
    Ok(card)
}

async fn take(app: &App, peer: &Peer, fresh: bool) -> Result<(Tally, Option<String>)> {
    let card = meet(app, peer).await?;
    // Only a path on the same host: a peer cannot send us somewhere else.
    if !card.records.starts_with('/') || card.records.starts_with("//") {
        return Err(SyncError::NoCard);
    }
    let host = publish::origin(&peer.url).ok_or(SyncError::NoCard)?;
    let address = format!("{host}{}", card.records);
    if card.paged {
        return Ok((
            page_through(app, peer, &card.key, &address, fresh).await?,
            None,
        ));
    }
    let known = peer.etag.as_deref().filter(|_| !fresh);
    let Some((text, etag)) = app.reader.text(&address, known).await? else {
        return Ok((Tally::default(), peer.etag.clone()));
    };
    let records = snapshot(&text)?.records;
    Ok((absorb(app, peer, &card.key, records, true).await?, etag))
}

fn snapshot(text: &str) -> Result<Snapshot> {
    let s: Snapshot = serde_json::from_str(text).map_err(|_| SyncError::NoCard)?;
    if s.format > FORMAT {
        return Err(SyncError::Format);
    }
    Ok(s)
}

/// Behind an index: only what changed since last time, and only from our area.
async fn page_through(
    app: &App,
    peer: &Peer,
    key: &str,
    address: &str,
    fresh: bool,
) -> Result<Tally> {
    let area = publish::area(app)
        .await?
        .map(|a| a.to_string())
        .unwrap_or_default();
    // Somebody moved: what was left out before may be near now.
    let mut cursor = if fresh || peer.area != area {
        0
    } else {
        peer.cursor
    };
    let near = if area.is_empty() {
        String::new()
    } else {
        format!("&near={area}")
    };
    let mut total = Tally::default();
    for _ in 0..MAX_PAGES {
        let ask = format!("{address}?since={cursor}{near}");
        let Some((text, _)) = app.reader.text(&ask, None).await? else {
            break;
        };
        let page = snapshot(&text)?;
        let t = absorb(app, peer, key, page.records, false).await?;
        total.found += t.found;
        total.new += t.new;
        total.changed += t.changed;
        let Some(next) = page.cursor.filter(|n| *n > cursor) else {
            break;
        };
        cursor = next;
        // After every page, so that a broken connection costs only one.
        app.store.set_cursor(peer.id, cursor, &area).await?;
        if !page.more {
            break;
        }
    }
    Ok(total)
}

/// Hands signed records to matching. `whole`: this is everything the peer shares.
async fn absorb(
    app: &App,
    peer: &Peer,
    key: &str,
    records: Vec<Signed>,
    whole: bool,
) -> Result<Tally> {
    let now = Utc::now();
    let (mut venues, mut events, mut sources) = (HashMap::new(), Vec::new(), Vec::new());
    let (mut artists, mut gone) = (Vec::new(), Vec::new());
    let mut bad = 0;
    for signed in records.iter().take(MAX_RECORDS) {
        let record = match signed.open(key) {
            Ok(r) => r,
            // Something a newer version knows.
            Err(net::RecordError::Format) => continue,
            Err(_) => {
                bad += 1;
                continue;
            }
        };
        match record.body {
            Body::Venue(v) => {
                if let Some(v) = v.accept() {
                    venues.insert(record.id, v);
                }
            }
            Body::Event { venue, event } => {
                // Invented events stay among instances that try things out.
                if event.provenance.extractor == "demo" && !app.config.demo {
                    continue;
                }
                if let Some(e) = net::accept_event(*event, now) {
                    events.push((record.id, venue, e));
                }
            }
            Body::Source {
                venue,
                url,
                read_at,
            } if read_at <= now + Duration::minutes(5) => sources.push((venue, url, read_at)),
            Body::Artist(a) => artists.extend(a.accept()),
            Body::Gone => gone.push(record.id),
            Body::Source { .. }
            | Body::Instance { .. }
            | Body::Wish { .. }
            | Body::Answer(_)
            | Body::Offer { .. } => {}
        }
    }
    if bad > 0 {
        tracing::warn!("peer {}: {bad} records with a wrong signature", peer.url);
    }

    let _one_at_a_time = app.reading.lock().await;
    let mut tally = Tally {
        found: events.len(),
        ..Tally::default()
    };
    // Venue record → our channel for it. `None` if the venue is unwanted here.
    let mut places: HashMap<String, Option<(String, i64)>> = HashMap::new();
    for (id, venue, mut event) in events {
        if !places.contains_key(&venue) {
            let placed = app.store.placed(peer.id, &venue).await?;
            let ours = match (placed, venues.get(&venue)) {
                (Some(known), _) => known,
                (None, None) => None,
                (None, Some(v)) => {
                    let urls: Vec<&str> = sources
                        .iter()
                        .filter(|s| s.0 == venue)
                        .map(|s| s.1.as_str())
                        .collect();
                    app.store.place(peer.id, &venue, &as_ours(v), &urls).await?
                }
            };
            let place = match ours {
                Some(ours) => {
                    let channel = app.store.peer_channel(&ours, peer).await?;
                    Some((ours, channel))
                }
                None => None,
            };
            places.insert(venue.clone(), place);
        }
        let Some((ours, channel)) = places[&venue].as_ref() else {
            continue;
        };
        event.source_uid = Some(id.clone());
        let look = event.look.take();
        let outcome = app.store.observe(*channel, ours, &event).await?;
        app.store
            .suggest_event_look(*channel, &id, look.as_ref())
            .await?;
        match outcome {
            Outcome::New => tally.new += 1,
            Outcome::Changed => tally.changed += 1,
            Outcome::Merged | Outcome::Seen => {}
        }
    }
    for a in artists {
        if let Some(mbid) = &a.musicbrainz {
            app.store.suggest_match(&a.name, mbid, &peer.name).await?;
        }
        if !a.dressed() {
            continue;
        }
        let face = a.face.as_deref().unwrap_or("narrow");
        app.store
            .suggest_look(&a.name, a.url.as_deref(), (&a.paper, &a.ink, face))
            .await?;
    }
    for id in gone {
        app.store.withdraw(peer, &id).await?;
    }
    let read: Vec<(String, DateTime<Utc>)> = sources
        .into_iter()
        .filter(|(_, url, _)| web_url(url).is_some())
        .map(|(_, url, at)| (url, at.min(now)))
        .collect();
    app.store.set_peer_sources(peer.id, &read, whole).await?;
    Ok(tally)
}

fn as_ours(v: &net::Venue) -> Venue {
    Venue {
        id: crate::pages::slug(&v.name),
        name: v.name.clone(),
        address: v.address.clone(),
        city: v.city.clone(),
        lat: v.lat,
        lon: v.lon,
        url: v.url.clone(),
        paper: v.paper.clone(),
        ink: v.ink.clone(),
        face: v.face.clone(),
        osm_id: v.osm.clone(),
        wikidata_id: v.wikidata.clone(),
        ..Venue::default()
    }
}

/// Follows an address people typed: "tal.example.org", or "index.example.org/i/<key>" for an
/// instance behind an index.
pub async fn follow(app: &App, address: &str) -> Result<Peer> {
    let url = reader::parse_address(address)?;
    let mut own = url.origin().ascii_serialization();
    if let Some(key) = url.path().strip_prefix("/i/") {
        let key = key.trim_end_matches('/');
        if net::is_key(key) {
            own = format!("{own}/i/{key}");
        }
    }
    Ok(app.store.add_peer(&own).await?)
}

/// Someone we follow has read this address within the channel's interval: leave the site alone.
pub async fn already_read(app: &App, c: &Channel) -> anyhow::Result<Option<String>> {
    if c.kind != "web" {
        return Ok(None);
    }
    let since = Utc::now() - Duration::hours(c.interval_hours);
    Ok(app.store.read_by_peer(&c.url, since).await?)
}

/// Peers from the configuration. Only at the start, so that removing one lasts.
pub async fn follow_configured(app: &App) {
    for address in &app.config.follow {
        if let Err(e) = follow(app, address).await {
            tracing::warn!("HAPPENINGS_FOLLOW {address}: {e}");
        }
    }
}

/// Asks every peer, then tells the index what is new. Returns whether some of them have never answered.
pub async fn round(app: &App) -> anyhow::Result<bool> {
    for peer in app.store.peers().await? {
        // The result is stored with the peer and in the log.
        let _ = sync(app, &peer, false).await;
    }
    publish::publish(app).await?;
    Ok(app.store.peers().await?.iter().any(|p| p.key.is_none()))
}
