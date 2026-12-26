//! Exchange with other instances (ADR 0016): what we give, and reading those we follow.
//!
//! Everybody speaks for themselves: we hand out only what we read ourselves, signed, and take
//! only what the peer itself has signed. What arrives goes through the same matching as a
//! website, in a channel of its own.

use crate::reader::{self, ReadError};
use crate::schedule::Tally;
use crate::App;
use anyhow::Context;
use chrono::{DateTime, Duration, Utc};
use happenings_core::web_url;
use happenings_network::{self as net, Body, Card, Identity, Snapshot, FORMAT};
use happenings_store::{Channel, Outcome, Peer, Venue, PEER};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// Where every instance introduces itself.
pub const CARD: &str = "/.well-known/happenings";
pub const RECORDS: &str = "/net/v1/records";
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
    })
}

/// Public events we read ourselves, their venues, and which addresses need not be read again.
/// Nothing in here comes from a person: no answers, no follows, no names.
pub async fn snapshot(app: &App) -> anyhow::Result<Snapshot> {
    let me = identity(app).await?;
    let events = app.store.shared_events(Utc::now()).await?;
    let channels: Vec<Channel> = app
        .store
        .channels()
        .await?
        .into_iter()
        .filter(|c| c.kind != PEER && c.share)
        .collect();
    let mut records = Vec::new();
    for v in app.store.venues().await? {
        let own: Vec<&Channel> = channels.iter().filter(|c| c.venue_id == v.id).collect();
        // Without a source of ours we have nothing to say about a venue.
        let Some(at) = own.iter().filter_map(|c| c.last_success).max() else {
            continue;
        };
        let id = format!("venue/{}", v.id);
        for c in own {
            if let Some(read_at) = c.last_success {
                let body = Body::Source {
                    venue: id.clone(),
                    url: c.url.clone(),
                    read_at,
                };
                records.push(me.sign(format!("source/{}", c.id), read_at, body));
            }
        }
        let body = Body::Venue(net::Venue {
            name: v.name,
            address: v.address,
            city: v.city,
            lat: v.lat,
            lon: v.lon,
            url: v.url,
            paper: v.paper,
            ink: v.ink,
        });
        records.push(me.sign(id, at, body));
    }
    for e in events {
        let body = Body::Event {
            venue: format!("venue/{}", e.venue_id),
            event: Box::new(e.candidate),
        };
        records.push(me.sign(format!("event/{}", e.event_id), e.observed_at, body));
    }
    Ok(Snapshot {
        format: FORMAT,
        records,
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
    if peer.key.as_ref().is_some_and(|k| *k != card.key) {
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
    let known = peer.etag.as_deref().filter(|_| !fresh);
    let address = format!("{}{}", peer.url, card.records);
    let Some((text, etag)) = app.reader.text(&address, known).await? else {
        return Ok((Tally::default(), peer.etag.clone()));
    };
    let snapshot: Snapshot = serde_json::from_str(&text).map_err(|_| SyncError::NoCard)?;
    if snapshot.format > FORMAT {
        return Err(SyncError::Format);
    }

    let now = Utc::now();
    let (mut venues, mut events, mut sources) = (HashMap::new(), Vec::new(), Vec::new());
    let mut bad = 0;
    for signed in snapshot.records.iter().take(MAX_RECORDS) {
        let record = match signed.open(&card.key) {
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
            Body::Source { .. } => {}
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
            let place = match venues.get(&venue) {
                None => None,
                Some(v) => {
                    let urls: Vec<&str> = sources
                        .iter()
                        .filter(|s| s.0 == venue)
                        .map(|s| s.1.as_str())
                        .collect();
                    match app.store.place(peer.id, &venue, &as_ours(v), &urls).await? {
                        Some(ours) => {
                            let channel = app.store.peer_channel(&ours, peer).await?;
                            Some((ours, channel))
                        }
                        None => None,
                    }
                }
            };
            places.insert(venue.clone(), place);
        }
        let Some((ours, channel)) = places[&venue].as_ref() else {
            continue;
        };
        event.source_uid = Some(id);
        match app.store.observe(*channel, ours, &event).await? {
            Outcome::New => tally.new += 1,
            Outcome::Changed => tally.changed += 1,
            Outcome::Merged | Outcome::Seen => {}
        }
    }
    let read: Vec<(String, DateTime<Utc>)> = sources
        .into_iter()
        .filter(|(_, url, _)| web_url(url).is_some())
        .map(|(_, url, at)| (url, at.min(now)))
        .collect();
    app.store.set_peer_sources(peer.id, &read).await?;
    Ok((tally, etag))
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
    }
}

/// Follows an address people typed: "tal.example.org" or "https://tal.example.org/".
pub async fn follow(app: &App, address: &str) -> Result<Peer> {
    let url = reader::parse_address(address)?;
    Ok(app
        .store
        .add_peer(url.origin().ascii_serialization().as_str())
        .await?)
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

/// Asks every peer. Returns whether some of them have never answered.
pub async fn round(app: &App) -> anyhow::Result<bool> {
    for peer in app.store.peers().await? {
        // The result is stored with the peer and in the log.
        let _ = sync(app, &peer, false).await;
    }
    Ok(app.store.peers().await?.iter().any(|p| p.key.is_none()))
}
