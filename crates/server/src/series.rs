//! What series are known for (ADR 0053): the jazz evening that comes every month, the comedy
//! show that travels. Dates that name no genre get it from the others.
//!
//! A series is what titles of one venue or one organiser share (`core/src/repeats.rs`). Only
//! genres that dates name themselves count. Worked out now and then, not for every page.

use crate::taste::{self, GENRES};
use crate::App;
use happenings_core::choice::plain;
use happenings_core::repeats::Repeats;
use happenings_core::{genre, SchemaType};
use happenings_store::EveningRow;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// So many dates make a series.
pub const DATES: usize = 3;
/// So many of them have to name a genre, unless the title is always the same.
const WITNESSES: usize = 2;

/// Of one venue or organiser.
struct House {
    repeats: Repeats,
    /// By the words of the series: the genres of each date that names some.
    said: HashMap<String, Vec<Vec<String>>>,
}

#[derive(Default)]
pub struct Series(HashMap<String, House>);

/// The series as they were counted last.
#[derive(Clone, Default)]
pub struct Shelf(Arc<RwLock<Arc<Series>>>);

impl Shelf {
    pub fn now(&self) -> Arc<Series> {
        self.0.read().map(|s| s.clone()).unwrap_or_default()
    }
}

pub async fn round(app: &App) -> anyhow::Result<()> {
    let series = Series::of(&app.store.evenings(None).await?);
    if let Ok(mut shelf) = app.series.0.write() {
        *shelf = Arc::new(series);
    }
    Ok(())
}

/// The words of a series of this title. "Konzert" is what it is, not a series.
fn words(repeats: &Repeats, title: &str) -> Option<String> {
    let (words, dates) = repeats.series(title);
    (dates >= DATES && genre::kind(&words).is_none()).then_some(words)
}

impl Series {
    /// The series this title belongs to: whose it is, its words and how many dates we know.
    pub fn named<'a>(
        &self,
        houses: impl IntoIterator<Item = &'a str>,
        title: &str,
    ) -> Option<(&'a str, String, usize)> {
        houses.into_iter().find_map(|id| {
            let repeats = &self.0.get(id)?.repeats;
            let words = words(repeats, title)?;
            let dates = repeats.series(title).1;
            Some((id, words, dates))
        })
    }

    fn of(evenings: &[EveningRow]) -> Series {
        let mut whose: HashMap<&str, Vec<&EveningRow>> = HashMap::new();
        for e in evenings {
            for id in e.houses() {
                whose.entry(id).or_default().push(e);
            }
        }
        let house = |all: Vec<&EveningRow>| {
            let repeats = Repeats::new(all.iter().map(|e| e.title.as_str()));
            let mut said: HashMap<String, Vec<Vec<String>>> = HashMap::new();
            for e in all {
                let own = taste::own_genres(e);
                if let (false, Some(words)) = (own.is_empty(), words(&repeats, &e.title)) {
                    said.entry(plain(&words)).or_default().push(own);
                }
            }
            House { repeats, said }
        };
        let all = whose.into_iter();
        Series(all.map(|(id, all)| (id.to_owned(), house(all))).collect())
    }

    /// The genres of the series this title belongs to, and its name. `houses`: the venue and
    /// whoever organises it.
    pub fn genres<'a>(
        &self,
        houses: impl IntoIterator<Item = &'a str>,
        title: &str,
        kind: SchemaType,
    ) -> Option<(Vec<String>, String)> {
        houses.into_iter().find_map(|id| {
            let house = self.0.get(id)?;
            let words = words(&house.repeats, title)?;
            let said = house.said.get(&plain(&words))?;
            if said.len() < WITNESSES && plain(&words) != plain(title) {
                return None;
            }
            let mut genres = genre::together(said, true, GENRES);
            genres.retain(|g| genre::suits(g, kind));
            (!genres.is_empty()).then_some((genres, words))
        })
    }
}
