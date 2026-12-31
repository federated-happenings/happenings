//! What to show somebody beyond what they follow: only events like those they went to, and never
//! more than one sheet in ten (ADR 0068).

use crate::present::{Person, World};
use crate::taste::{houses, Genres};
use crate::App;
use chrono::Utc;
use happenings_core::genre;
use happenings_store::{EventRow, Result};
use std::collections::HashMap;

/// One sheet of so many is a suggestion.
const EVERY: usize = 10;

/// Events somebody went to and did not regret, the last ones first.
pub struct Been {
    evenings: Vec<Evening>,
    genres: Genres,
}

struct Evening {
    event: EventRow,
    genres: Vec<String>,
    venue: String,
}

impl Been {
    pub async fn load(app: &App, world: &World, person: &Person) -> Result<Been> {
        let mut all = app.store.been(person.profile.id, Utc::now()).await?;
        let known: Vec<i64> = all.iter().map(|e| e.id).collect();
        // Exhibitions they have seen, also those that are still open.
        let seen = app.store.seen_events(person.profile.id).await?;
        all.extend(seen.into_iter().filter(|e| !known.contains(&e.id)));
        all.retain(|e| person.seen.get(&e.id) != Some(&Some(false)));
        let genres = Genres::load(app).await?;
        let evenings = all.into_iter().map(|event| Evening {
            genres: genres.of_event(&event),
            venue: world
                .venue(&event.venue_id)
                .map(|v| v.name.clone())
                .unwrap_or_default(),
            event,
        });
        Ok(Been {
            evenings: evenings.collect(),
            genres,
        })
    }

    /// Why this event is like one they went to, and how much it is. The person on stage says
    /// more than the place, and the place more than the genre.
    fn like(&self, person: &Person, e: &EventRow) -> Option<(f64, String)> {
        let ours = self.genres.of_event(e);
        let near = |g: &String, o: &String| genre::within(g, o) || genre::within(o, g);
        let one = |b: &Evening| {
            let shared =
                |a: &&happenings_store::Artist| b.event.artists.iter().any(|x| x.id == a.id);
            if let Some(a) = e.artists.iter().find(shared) {
                let at = match b.venue.as_str() {
                    "" => String::new(),
                    v => format!(" ({v})"),
                };
                return Some((4.0, format!("Weil du bei {} warst{at}.", a.name)));
            }
            let title = &b.event.title;
            if houses(e).any(|h| houses(&b.event).any(|o| o == h)) {
                return Some((3.0, format!("Weil du bei „{title}“ warst, am selben Ort.")));
            }
            if let Some(g) = ours.iter().find(|g| b.genres.iter().any(|o| near(g, o))) {
                return Some((2.0, format!("Weil du bei „{title}“ warst, auch {g}.")));
            }
            let much = person.taste.alike(e.id, b.event.id)?;
            Some((
                much,
                format!("Weil du bei „{title}“ warst, das klingt ähnlich."),
            ))
        };
        // Of equals the first one counts: that is the latest.
        let best = |a: Option<(f64, String)>, b: (f64, String)| match a {
            Some(a) if a.0 >= b.0 => Some(a),
            _ => Some(b),
        };
        self.evenings.iter().filter_map(one).fold(None, best)
    }

    /// Events within reach they did not choose, the likest first, and why each is here.
    pub fn suggest<'w>(&self, world: &'w World, person: &Person) -> Vec<(&'w EventRow, String)> {
        let mut all: Vec<_> = world
            .events
            .iter()
            .filter(|e| person.may_see(e, world.place(e)) && !person.chose(e))
            .filter_map(|e| Some((e, self.like(person, e)?)))
            .collect();
        // Stable, so the soonest comes first among equals.
        all.sort_by(|(_, a), (_, b)| b.0.total_cmp(&a.0));
        all.into_iter().map(|(e, (_, why))| (e, why)).collect()
    }
}

/// Puts suggestions between the sheets of a pile. Whoever answers takes the first sheet away, so
/// the places count from the answers given: otherwise a suggestion would never get to the top.
pub fn deal<'w>(
    followed: Vec<&'w EventRow>,
    suggested: Vec<(&'w EventRow, String)>,
    answered: usize,
) -> (Vec<&'w EventRow>, HashMap<i64, String>) {
    let most = followed.len() / (EVERY - 1);
    let mut suggested = suggested.into_iter().take(most).peekable();
    let mut whys = HashMap::new();
    let mut pile = Vec::new();
    for e in followed {
        if (answered + pile.len() + 1) % EVERY == 0 {
            if let Some((s, why)) = suggested.next() {
                whys.insert(s.id, why);
                pile.push(s);
            }
        }
        pile.push(e);
    }
    (pile, whys)
}
