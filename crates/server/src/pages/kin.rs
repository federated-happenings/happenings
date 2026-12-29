//! Who is like an artist and plays soon within reach (ADR 0057).

use crate::error::Result;
use crate::labels;
use crate::present::Presenter;
use crate::taste::Trade;
use crate::App;
use chrono::{DateTime, Duration, Utc};
use happenings_core::kin::{self, Common};
use happenings_core::Answer;
use happenings_store::EventRow;
use std::collections::HashMap;

/// Further ahead is not soon.
const SOON: i64 = 90;
const SHOWN: usize = 6;
/// Of one evening, so that a long bill does not fill the list.
const OF_ONE: usize = 2;

/// Somebody like the artist whose page it is.
pub struct Kin {
    pub id: i64,
    pub name: String,
    pub follows: bool,
    /// "Techno, Ambient. Gemeinsam auf der Bühne"
    pub why: String,
    pub event: i64,
    /// "Sa 2.1., Kellerclub"
    pub when: String,
}

/// `trades`: what everybody known here plays or makes.
pub async fn near(
    app: &App,
    show: &Presenter<'_>,
    artist: i64,
    trades: &HashMap<i64, Trade>,
    now: DateTime<Utc>,
) -> Result<Vec<Kin>> {
    let person = show.person;
    let mut next: HashMap<i64, (&str, &EventRow)> = HashMap::new();
    // They come in order of time.
    for e in &show.world.events {
        let suits = !e.cancelled()
            && e.start_date < now + Duration::days(SOON)
            // Whoever is on the same bill is on this page already.
            && !e.artists.iter().any(|a| a.id == artist)
            && person.answer(e.id) != Answer::No
            && !person.hides(e)
            && person.in_reach(e, show.world.place(e));
        if suits {
            for a in &e.artists {
                next.entry(a.id).or_insert((&a.name, e));
            }
        }
    }
    if next.is_empty() {
        return Ok(Vec::new());
    }
    let mut together: HashMap<i64, f64> = HashMap::new();
    for e in app.store.evenings(None).await? {
        let bill: Vec<i64> = e.artists().collect();
        if !bill.contains(&artist) {
            continue;
        }
        let much = kin::stage(bill.len());
        for a in bill {
            let most = together.entry(a).or_default();
            *most = most.max(much);
        }
    }
    let common = Common::of(trades.values().map(|t| t.genres.as_slice()));
    let genres = |id: i64| trades.get(&id).map_or(&[][..], |t| &t.genres);
    let own = genres(artist);
    let mut all: Vec<_> = next
        .into_iter()
        .filter_map(|(id, (name, e))| {
            let (much, shared) = common.alike(own, genres(id));
            let stage = together.get(&id).copied().unwrap_or_default();
            (much + stage >= kin::ALIKE).then(|| {
                let met = (stage > 0.0).then(|| "Gemeinsam auf der Bühne".to_owned());
                let shared = Some(shared.join(", ")).filter(|s| !s.is_empty());
                let why: Vec<String> = shared.into_iter().chain(met).collect();
                (much + stage, id, name, e, why.join(". "))
            })
        })
        .collect();
    all.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then(a.3.start_date.cmp(&b.3.start_date))
            .then(a.2.cmp(b.2))
    });
    let mut of_one: HashMap<i64, usize> = HashMap::new();
    all.retain(|(_, _, _, e, _)| {
        let n = of_one.entry(e.id).or_default();
        *n += 1;
        *n <= OF_ONE
    });
    let shown = all.into_iter().take(SHOWN);
    Ok(shown
        .map(|(_, id, name, e, why)| {
            let day = match e.under_way(now) {
                true => format!("Bis {}", labels::date(e.ends(), show.tz)),
                false => labels::date(e.start_date, show.tz),
            };
            let venue = show.world.place(e).map(|v| v.name.as_str());
            let parts: Vec<&str> = std::iter::once(day.as_str()).chain(venue).collect();
            Kin {
                id,
                name: name.to_owned(),
                follows: person.follows.artists.contains(&id),
                why,
                event: e.id,
                when: parts.join(", "),
            }
        })
        .collect())
}
