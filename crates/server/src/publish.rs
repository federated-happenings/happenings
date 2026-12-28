//! What this instance says, and telling an index about it (ADR 0017).
//!
//! We call the index, it never calls us: no open port, no address anybody could reach.

use crate::network::{self, SyncError};
use crate::{reader, App};
use anyhow::Context;
use chrono::{DateTime, Utc};
use happenings_core::geo::Point;
use happenings_network::{
    self as net, Area, Body, Delivery, Neighbour, Receipt, Signed, Snapshot, FORMAT,
};
use happenings_store::{Channel, Research};
use std::collections::{HashMap, HashSet};

/// Something this instance says: id, since when, what.
type Statement = (String, DateTime<Utc>, Body);

/// Public events we read ourselves, their venues and artists, and which addresses need not be
/// read again. Nothing in here comes from a person: no answers, no follows, no names.
async fn statements(app: &App) -> anyhow::Result<Vec<Statement>> {
    let events = app.store.shared_events(Utc::now()).await?;
    let channels: Vec<Channel> = app
        .store
        .channels()
        .await?
        .into_iter()
        .filter(|c| c.is_own() && c.share)
        .collect();
    let mut out = Vec::new();
    for v in app.store.venues().await? {
        let own: Vec<&Channel> = channels.iter().filter(|c| c.venue_id == v.id).collect();
        // Without a source of ours we have nothing to say about a venue.
        let told = events.iter().filter(|e| e.venue_id == v.id);
        let read = own.iter().filter_map(|c| c.last_success);
        let Some(at) = read.chain(told.map(|e| e.observed_at)).max() else {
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
                out.push((format!("source/{}", c.id), read_at, body));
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
            face: v.face,
            osm: v.osm_id,
            wikidata: v.wikidata_id,
        });
        out.push((id, at, body));
    }
    let playing: HashSet<String> = events
        .iter()
        .flat_map(|e| e.candidate.performers.iter().map(|p| net::artist_id(p)))
        .collect();
    // What we were told ourselves is for whoever found out to pass on.
    let mut known: HashMap<String, String> = app
        .store
        .matches()
        .await?
        .into_iter()
        .filter(|(_, m)| m.state == "done" && m.how != "peer")
        .filter_map(|(name, m)| Some((name, m.mbid?)))
        .collect();
    let mut artists = Vec::new();
    for a in app.store.dressed_artists().await? {
        let id = net::artist_id(&a.name);
        if let (Some(paper), Some(ink), true) = (a.paper, a.ink, playing.contains(&id)) {
            let artist = net::Artist {
                name: a.name.clone(),
                url: a.url,
                paper,
                ink,
                face: a.face,
                musicbrainz: known.remove(&a.name),
            };
            artists.push((id, artist));
        }
    }
    for (name, mbid) in known {
        let id = net::artist_id(&name);
        if playing.contains(&id) && !artists.iter().any(|(other, _)| *other == id) {
            let artist = net::Artist {
                name,
                musicbrainz: Some(mbid),
                ..net::Artist::default()
            };
            artists.push((id, artist));
        }
    }
    // They have no date of their own; any fixed one will do.
    out.extend(
        artists
            .into_iter()
            .map(|(id, a)| (id, DateTime::UNIX_EPOCH, Body::Artist(a))),
    );
    let mut details: HashMap<i64, Research> = app
        .store
        .own_research()
        .await?
        .into_iter()
        .map(|r| (r.event_id, r))
        .collect();
    let mut looks = app.store.own_event_looks().await?;
    for mut e in events {
        e.candidate.look = looks.remove(&e.event_id);
        e.candidate.details = details
            .remove(&e.event_id)
            .filter(|r| Some(&r.url) == e.candidate.url.as_ref())
            .map(|r| r.details());
        // Changes with every byte of the page, and would send everything again each time.
        e.candidate.provenance.raw_hash = String::new();
        let body = Body::Event {
            venue: format!("venue/{}", e.venue_id),
            event: Box::new(e.candidate),
        };
        out.push((format!("event/{}", e.event_id), e.observed_at, body));
    }
    Ok(out)
}

/// For instances that reach us directly: everything at once.
pub async fn snapshot(app: &App) -> anyhow::Result<Snapshot> {
    let me = network::identity(app).await?;
    let records = statements(app)
        .await?
        .into_iter()
        .map(|(id, at, body)| me.sign(id, at, body))
        .collect();
    Ok(Snapshot {
        format: FORMAT,
        records,
        cursor: None,
        more: false,
    })
}

pub async fn index(app: &App) -> anyhow::Result<Option<String>> {
    Ok(match app.store.instance("index").await? {
        Some(i) => Some(i).filter(|i| !i.is_empty()),
        None => app.config.index.as_deref().and_then(origin),
    })
}

/// "index.example.org/irgendwas" → "https://index.example.org"
pub fn origin(address: &str) -> Option<String> {
    let url = reader::parse_address(address).ok()?;
    Some(url.origin().ascii_serialization())
}

/// Address under which others can follow us.
pub async fn own_address(app: &App) -> anyhow::Result<String> {
    Ok(match index(app).await? {
        Some(i) => format!("{i}/i/{}", network::identity(app).await?.key()),
        None => app.config.public_url.clone(),
    })
}

/// Brings the index up to date: sends what changed, withdraws what is no longer shared, and
/// remembers for the network page how it went and who else is there.
pub async fn publish(app: &App) -> anyhow::Result<()> {
    let Some(index) = index(app).await? else {
        return Ok(());
    };
    // The button and the schedule may come at the same time.
    let _one_at_a_time = app.publishing.lock().await;
    let wanted = if network::sharing(app).await? {
        statements(app).await?
    } else {
        Vec::new()
    };
    let state = match deliver(app, &index, wanted).await {
        Ok(state) => state,
        Err(e) => {
            tracing::warn!("index {index}: {e}");
            e.to_string()
        }
    };
    app.store.set_instance("index_state", &state).await?;
    look_around(app).await
}

/// Asks the index who else is near. Only a rough area is told.
pub async fn look_around(app: &App) -> anyhow::Result<()> {
    let Some(index) = index(app).await? else {
        return Ok(());
    };
    let near = area(app).await?.map(|a| format!("?near={a}"));
    let address = format!("{index}/net/v1/instances{}", near.unwrap_or_default());
    if let Ok(Some((list, _))) = app.reader.text(&address, None).await {
        if serde_json::from_str::<Vec<Neighbour>>(&list).is_ok() {
            app.store.set_instance("index_near", &list).await?;
        }
    }
    Ok(())
}

/// Takes everything back, before the index changes.
pub async fn leave(app: &App) -> anyhow::Result<()> {
    if let Some(index) = index(app).await? {
        let _one_at_a_time = app.publishing.lock().await;
        if let Err(e) = deliver(app, &index, Vec::new()).await {
            tracing::warn!("index {index}: {e}");
        }
    }
    for key in ["index_state", "index_near", crate::scout::FROM_INDEX] {
        app.store.set_instance(key, "").await?;
    }
    Ok(())
}

/// Returns the state the index answered with; empty if there was nothing to say.
async fn deliver(app: &App, index: &str, wanted: Vec<Statement>) -> Result<String, SyncError> {
    let me = network::identity(app).await?;
    let before = app.store.published(index).await?;
    if wanted.is_empty() && before.is_empty() {
        return Ok(String::new());
    }
    let now = Utc::now();
    let mut said = HashSet::new();
    let mut parcel: Vec<(String, Option<String>, Signed)> = Vec::new();
    for (id, _, body) in wanted {
        let digest = network::etag(&serde_json::to_string(&body).context("record")?);
        said.insert(id.clone());
        if before.get(&id) != Some(&digest) {
            let signed = me.sign(id.clone(), now, body);
            parcel.push((id, Some(digest), signed));
        }
    }
    for id in before.keys().filter(|id| !said.contains(*id)) {
        parcel.push((id.clone(), None, me.sign(id.clone(), now, Body::Gone)));
    }
    // Always along: tells who is calling, and brings back an answer when nothing has changed.
    let name = network::name(app).await?;
    let hello = me.sign("instance", now, Body::Instance { name });
    let mut parts: Vec<&[_]> = parcel.chunks(happenings_index::MAX_DELIVERY - 1).collect();
    if parts.is_empty() {
        parts.push(&[]);
    }
    let mut state = String::new();
    for part in parts {
        let mut records = vec![hello.clone()];
        records.extend(part.iter().map(|p| p.2.clone()));
        let receipt = send(app, index, me.key(), records).await?;
        state = receipt.state;
        if state != "open" {
            break;
        }
        if receipt.refused > 0 {
            state = "quota".into();
            break;
        }
        // After every part, so that a broken connection costs only one.
        let done: Vec<_> = part.iter().map(|p| (p.0.clone(), p.1.clone())).collect();
        app.store.set_published(index, &done).await?;
    }
    Ok(state)
}

pub async fn send(
    app: &App,
    index: &str,
    author: String,
    records: Vec<Signed>,
) -> Result<Receipt, SyncError> {
    let delivery = Delivery {
        format: FORMAT,
        author,
        records,
    };
    let body = serde_json::to_string(&delivery).context("delivery")?;
    let address = format!("{index}/net/v1/deliver");
    let answer = app.reader.post(&address, body).await?;
    serde_json::from_str(&answer).map_err(|_| SyncError::NoIndex)
}

/// Where the owner lives, roughly. `None` if they did not say.
pub async fn area(app: &App) -> anyhow::Result<Option<Area>> {
    let settings = app.store.owner().await?.map(|o| o.settings);
    Ok(settings.and_then(|s| {
        let p = Point {
            lat: s.lat?,
            lon: s.lon?,
        };
        Some(Area::around(p, (s.radius_km * 2.0).max(100.0)))
    }))
}
