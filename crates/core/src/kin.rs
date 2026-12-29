//! Which artists are alike: by what they play or make, and by who shared a stage with whom.

use crate::genre;
use std::collections::{BTreeMap, HashMap};

/// Below this two have too little in common to say so.
pub const ALIKE: f64 = 0.25;
/// Longer bills are festivals. They say nothing about who suits whom.
const BILL: usize = 12;
/// So few on one evening were chosen for each other.
const FEW: usize = 4;

/// How many artists have a genre, or a part of it. What everybody plays says little.
#[derive(Debug, Default)]
pub struct Common {
    artists: f64,
    of: HashMap<String, f64>,
}

/// Genres with those they belong to, by key, and the name to show.
fn wide(genres: &[String]) -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    for g in genres {
        let own = genre::known(g).unwrap_or(g);
        for name in std::iter::once(own).chain(genre::above(g)) {
            let key = genre::key(name);
            if !key.is_empty() {
                all.insert(key, name.to_owned());
            }
        }
    }
    all
}

impl Common {
    pub fn of<'a>(artists: impl Iterator<Item = &'a [String]>) -> Common {
        let mut all = Common::default();
        for genres in artists {
            all.artists += 1.0;
            for key in wide(genres).into_keys() {
                *all.of.entry(key).or_default() += 1.0;
            }
        }
        all
    }

    fn weight(&self, key: &str) -> f64 {
        let n = self.of.get(key).copied().unwrap_or(1.0).max(1.0);
        (1.0 + self.artists / n).ln()
    }

    /// From 0 to 1, and what both have, the narrowest only: techno, not electronic music.
    pub fn alike(&self, a: &[String], b: &[String]) -> (f64, Vec<String>) {
        let (a, b) = (wide(a), wide(b));
        let sum = |keys: &mut dyn Iterator<Item = &String>| keys.map(|k| self.weight(k)).sum();
        let shared: f64 = sum(&mut a.keys().filter(|k| b.contains_key(*k)));
        let a_all: f64 = sum(&mut a.keys());
        let b_all: f64 = sum(&mut b.keys());
        if shared == 0.0 {
            return (0.0, Vec::new());
        }
        let both: Vec<&String> = b
            .iter()
            .filter(|(k, _)| a.contains_key(*k))
            .map(|(_, name)| name)
            .collect();
        let narrow = |name: &str| {
            let mut others = both.iter().filter(|o| **o != name);
            !others.any(|o| genre::within(o, name))
        };
        let names = both.iter().filter(|n| narrow(n)).map(|n| (*n).clone());
        (shared / (a_all + b_all - shared), names.collect())
    }
}

/// What it says that two were on the same bill, of so many.
pub fn stage(bill: usize) -> f64 {
    match bill {
        0 | 1 => 0.0,
        n if n <= FEW => 0.3,
        n if n <= BILL => 0.15,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(genres: &[&str]) -> Vec<String> {
        genres.iter().map(|g| g.to_string()).collect()
    }

    fn common() -> Common {
        let all = [
            list(&["Techno"]),
            list(&["Dub Techno"]),
            list(&["House"]),
            list(&["Ambient"]),
            list(&["Jazz"]),
            list(&["Punk"]),
        ];
        Common::of(all.iter().map(Vec::as_slice))
    }

    #[test]
    fn the_closer_the_genres_the_more_alike() {
        let of = |a: &[&str], b: &[&str]| common().alike(&list(a), &list(b)).0;
        assert!((of(&["Techno"], &["techno music"]) - 1.0).abs() < 1e-9);
        assert!(of(&["Techno"], &["Dub Techno"]) > ALIKE);
        assert!(of(&["Techno"], &["Dub Techno"]) > of(&["Techno"], &["House"]));
        // Both electronic, and that is all.
        assert!(of(&["Techno"], &["Ambient"]) < ALIKE);
        assert_eq!(of(&["Techno"], &["Jazz"]), 0.0);
        assert_eq!(of(&[], &["Jazz"]), 0.0);
    }

    #[test]
    fn it_names_the_narrowest_they_share() {
        let shared = common().alike(&list(&["Dub Techno", "Jazz"]), &list(&["Techno", "Jazz"]));
        assert_eq!(shared.1, ["Jazz", "Techno"]);
    }

    #[test]
    fn a_festival_makes_nobody_alike() {
        assert!(stage(2) >= ALIKE && stage(8) < ALIKE);
        assert_eq!((stage(40), stage(1)), (0.0, 0.0));
    }
}
