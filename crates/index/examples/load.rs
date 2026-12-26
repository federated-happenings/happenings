//! How far does one SQLite file carry an index? Fills one and measures (ADR 0017).
//!
//!     cargo run --release -p happenings-index --example load -- 200 2500

use chrono::{Duration, Utc};
use happenings_core::EventCandidate;
use happenings_index::Store;
use happenings_network::{Area, Body, Identity, Venue};
use std::time::Instant;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<usize> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let (authors, events) = (
        args.first().copied().unwrap_or(200),
        args.get(1).copied().unwrap_or(2500),
    );
    let path = std::env::temp_dir().join("happenings-load.db");
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{end}", path.display()));
    }
    let store = Store::open(&path).await?;
    let now = Utc::now();
    let mut writing = std::time::Duration::ZERO;
    let mut keys = Vec::new();
    for a in 0..authors {
        let who = Identity::from_seed(&format!("{a:064x}"))?;
        store.admit(&who.key(), "open", 0).await?;
        let mut all = Vec::new();
        for v in 0..100 {
            let body = Body::Venue(Venue {
                name: format!("Ort {a}-{v}"),
                // Spread over Germany, each author in one region.
                lat: Some(47.5 + (a % 70) as f64 / 10.0 + v as f64 / 1000.0),
                lon: Some(6.5 + (a % 80) as f64 / 10.0),
                ..Venue::default()
            });
            all.push(who.sign(format!("venue/{v}"), now, body));
        }
        for e in 0..events {
            let n = a * events + e;
            let event = EventCandidate {
                description: Some("Ein Abend mit Musik, Theater und Gespräch. ".repeat(5)),
                performers: (0..3)
                    .map(|p| format!("Künstlerin {}", n * 3 + p))
                    .collect(),
                ..EventCandidate::new(
                    format!("Abend {n}"),
                    now + Duration::hours(10 + (e % 2000) as i64),
                )
            };
            let body = Body::Event {
                venue: format!("venue/{}", e % 100),
                event: Box::new(event),
            };
            all.push(who.sign(format!("event/{e}"), now, body));
        }
        let start = Instant::now();
        for part in all.chunks(500) {
            let open: Vec<_> = part
                .iter()
                .map(|s| (s.open(&who.key()).unwrap(), s))
                .collect();
            store.put(&open).await?;
        }
        writing += start.elapsed();
        keys.push(who.key());
    }
    let total = authors * events;
    println!(
        "{total} events, {} artists, {} venues",
        total * 3,
        authors * 100
    );
    println!("file: {} MB", std::fs::metadata(&path)?.len() / 1_000_000);
    println!(
        "checking and writing: {:.0} records/s",
        (total + authors * 100) as f64 / writing.as_secs_f64()
    );
    let time = |what: &str, start: Instant, n: u32| {
        println!(
            "{what}: {:.1} ms",
            start.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
        );
    };
    let key = &keys[authors / 2];
    let near: Area = "51.3,7.2,100".parse().unwrap();
    let start = Instant::now();
    let last = store.page(key, 0, None).await?.cursor.unwrap_or(0);
    time("first page of an instance", start, 1);
    let start = Instant::now();
    for k in keys.iter().take(100) {
        store.page(k, i64::MAX / 2, Some(near)).await?;
    }
    time("asking when nothing changed", start, 100);
    let start = Instant::now();
    for k in keys.iter().take(100) {
        store.page(k, last, Some(near)).await?;
    }
    time("next page near a place", start, 100);
    let start = Instant::now();
    store.neighbours(Some(near)).await?;
    time("who is near", start, 1);
    let start = Instant::now();
    store.totals().await?;
    store.authors("open").await?;
    time("the index's own page", start, 1);
    let start = Instant::now();
    store.tidy().await?;
    time("tidying", start, 1);
    Ok(())
}
