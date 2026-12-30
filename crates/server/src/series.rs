//! What series are known for (ADR 0053): the jazz evening that comes every month, the comedy
//! show that travels. Dates that name no genre get it from the others.
//!
//! A series is what titles of one venue or one organiser share (`core/src/repeats.rs`). Only
//! genres that dates name themselves count. Worked out now and then, not for every page.

use crate::taste::{self, GENRES};
use crate::App;
use happenings_core::repeats::{key, names, Repeats};
use happenings_core::{genre, SchemaType};
use happenings_store::EveningRow;
use std::collections::{HashMap, HashSet};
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
    /// The words that name a series with enough dates of its own, see [`own`].
    own: HashSet<String>,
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

/// The words of a series of this title and how many dates it has.
fn words(repeats: &Repeats, title: &str) -> Option<(String, usize)> {
    repeats.named(title).filter(|(_, dates)| *dates >= DATES)
}

/// The words that stand for enough dates beside those of a longer name: "Clubnight" does if there
/// are three without "Extended". A single evening that shares words with a series is none.
fn own(repeats: &Repeats, titles: &[&str]) -> HashSet<String> {
    let named: Vec<Option<String>> = titles
        .iter()
        .map(|t| words(repeats, t).map(|(w, _)| key(&w)))
        .collect();
    let all: HashSet<&String> = named.iter().flatten().collect();
    let enough = |w: &&String| {
        let other = |n: &Option<String>| n.as_ref().is_some_and(|n| n != *w);
        let here = titles.iter().zip(&named);
        let here = here.filter(|(t, n)| !other(n) && names(t, w));
        here.take(DATES).count() == DATES
    };
    all.into_iter().filter(enough).cloned().collect()
}

impl Series {
    /// The series this title belongs to: whose it is, its words and how many dates we know.
    pub fn named<'a>(
        &self,
        houses: impl IntoIterator<Item = &'a str>,
        title: &str,
    ) -> Option<(&'a str, String, usize)> {
        houses.into_iter().find_map(|id| {
            let house = self.0.get(id)?;
            let (words, dates) = words(&house.repeats, title)?;
            let own = house.own.contains(&key(&words));
            own.then_some((id, words, dates))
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
            let titles: Vec<&str> = all.iter().map(|e| e.title.as_str()).collect();
            let repeats = Repeats::new(titles.iter().copied());
            let own = own(&repeats, &titles);
            let mut said: HashMap<String, Vec<Vec<String>>> = HashMap::new();
            for e in all {
                let genres = taste::own_genres(e);
                if let (false, Some((words, _))) = (genres.is_empty(), words(&repeats, &e.title)) {
                    said.entry(key(&words)).or_default().push(genres);
                }
            }
            House { repeats, said, own }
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
            let (words, _) = words(&house.repeats, title)?;
            let said = house.said.get(&key(&words))?;
            if said.len() < WITNESSES && key(&words) != key(title) {
                return None;
            }
            let mut genres = genre::together(said, true, GENRES);
            genres.retain(|g| genre::suits(g, kind));
            (!genres.is_empty()).then_some((genres, words))
        })
    }
}
