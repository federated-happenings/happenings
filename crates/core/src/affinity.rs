//! Which venue could a person like, going by those they follow?
//!
//! Compares programmes, not opinions: who plays, what kind of music or art, what kind of
//! evening. As in [`crate::scoring`], every point comes from a [`Tie`] people can read.

use crate::SchemaType;
use std::collections::{HashMap, HashSet};

/// Below this there is nothing worth saying about a venue.
pub const WORTH_A_LOOK: f64 = 12.0;

/// One event, reduced to what venues can have in common.
#[derive(Debug, Clone, Default)]
pub struct Evening {
    pub artists: Vec<String>,
    pub genres: Vec<String>,
    pub kind: SchemaType,
}

/// What a venue and a person have in common. The user interface turns this into a sentence.
#[derive(Debug, Clone, PartialEq)]
pub enum Tie {
    /// Artists the person follows are on here.
    Follows(Vec<String>),
    /// These are on here and at a venue the person follows, whose name comes second.
    Shares(Vec<String>, String),
    Genres(Vec<String>),
    /// By what a model makes of the texts, the programme is like the one of this followed venue.
    Alike(String),
    Kind(SchemaType),
}

/// What a person likes, as far as it shows in the programmes of the venues they follow.
#[derive(Debug, Clone, Default)]
pub struct Taste {
    artists: HashSet<String>,
    /// Who is on at a followed venue, and at which.
    seen_at: HashMap<String, String>,
    genres: HashMap<String, f64>,
    kinds: HashMap<SchemaType, f64>,
}

fn plain(name: &str) -> String {
    let letters = name.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

/// How often each thing comes up, as parts of one.
fn shares<T: std::hash::Hash + Eq>(all: impl Iterator<Item = T>) -> (HashMap<T, f64>, f64) {
    let mut counted: HashMap<T, f64> = HashMap::new();
    let mut n = 0.0;
    for one in all {
        *counted.entry(one).or_default() += 1.0;
        n += 1.0;
    }
    counted.values_mut().for_each(|v| *v /= f64::max(n, 1.0));
    (counted, n)
}

fn genres<'a>(all: impl Iterator<Item = &'a Evening>) -> (HashMap<String, f64>, f64) {
    shares(all.flat_map(|e| e.genres.iter().map(|g| g.to_lowercase())))
}

fn kinds<'a>(all: impl Iterator<Item = &'a Evening>) -> (HashMap<SchemaType, f64>, f64) {
    shares(all.map(|e| e.kind).filter(|k| *k != SchemaType::Event))
}

impl Taste {
    /// `followed`: names of artists. `venues`: name and programme of every followed venue; each
    /// counts the same, however much is on there.
    pub fn new<'a>(
        followed: impl IntoIterator<Item = &'a str>,
        venues: &[(String, Vec<Evening>)],
    ) -> Taste {
        let mut t = Taste {
            artists: followed.into_iter().map(plain).collect(),
            ..Taste::default()
        };
        for (name, programme) in venues {
            for a in programme.iter().flat_map(|e| &e.artists) {
                t.seen_at.entry(plain(a)).or_insert_with(|| name.clone());
            }
            for (g, part) in genres(programme.iter()).0 {
                *t.genres.entry(g).or_default() += part;
            }
            for (k, part) in kinds(programme.iter()).0 {
                *t.kinds.entry(k).or_default() += part;
            }
        }
        let whole = |sum: f64| if sum > 0.0 { sum } else { 1.0 };
        let (g, k) = (
            whole(t.genres.values().sum()),
            whole(t.kinds.values().sum()),
        );
        t.genres.values_mut().for_each(|v| *v /= g);
        t.kinds.values_mut().for_each(|v| *v /= k);
        t
    }

    /// Nothing is known about this person, so nothing can be said.
    pub fn is_empty(&self) -> bool {
        self.artists.is_empty() && self.seen_at.is_empty() && self.kinds.is_empty()
    }

    /// How much of what they like is of this kind, from 0 to 1.
    pub fn of_kind(&self, kind: SchemaType) -> f64 {
        self.kinds.get(&kind).copied().unwrap_or_default()
    }

    /// What this programme has for them, with points, the strongest first.
    pub fn ties(&self, programme: &[Evening]) -> Vec<(f64, Tie)> {
        let mut out = Vec::new();
        let mut names = HashSet::new();
        let (mut follows, mut others) = (Vec::new(), Vec::new());
        for a in programme.iter().flat_map(|e| &e.artists) {
            let key = plain(a);
            if key.is_empty() || !names.insert(key.clone()) {
                continue;
            }
            if self.artists.contains(&key) {
                follows.push(a.clone());
            } else if let Some(at) = self.seen_at.get(&key) {
                others.push((a.clone(), at));
            }
        }
        if !follows.is_empty() {
            let points = 30.0 + 10.0 * (follows.len() - 1).min(2) as f64;
            out.push((points, Tie::Follows(follows)));
        }
        if let Some(at) = others.first().map(|o| o.1.clone()) {
            let points = 14.0 * others.len().min(3) as f64;
            // One venue in the sentence, and only the names that are really on there.
            let there = others.into_iter().filter(|o| *o.1 == at).map(|o| o.0);
            out.push((points, Tie::Shares(there.collect(), at)));
        }
        // Little programme says little about a venue.
        let sure = |n: f64| n / (n + 2.0);
        let (here, n) = genres(programme.iter());
        let mut common: Vec<(f64, &String)> = here
            .iter()
            .filter_map(|(g, part)| Some((part.min(*self.genres.get(g)?), g)))
            .collect();
        common.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)));
        if !common.is_empty() {
            let points = 40.0 * sure(n) * common.iter().map(|c| c.0).sum::<f64>();
            // As the programme writes them.
            let written = |g: &str| {
                let mut all = programme.iter().flat_map(|e| &e.genres);
                all.find(|w| w.to_lowercase() == g).cloned()
            };
            let words = common.iter().take(2).filter_map(|c| written(c.1)).collect();
            out.push((points, Tie::Genres(words)));
        }
        let (here, n) = kinds(programme.iter());
        let mut common: Vec<(f64, SchemaType)> = here
            .iter()
            .map(|(k, part)| (part.min(self.of_kind(*k)), *k))
            .filter(|c| c.0 > 0.0)
            .collect();
        common.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.as_str().cmp(b.1.as_str())));
        if let Some((_, kind)) = common.first() {
            let points = 15.0 * sure(n) * common.iter().map(|c| c.0).sum::<f64>();
            out.push((points, Tie::Kind(*kind)));
        }
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evening(artists: &[&str], genres: &[&str], kind: SchemaType) -> Evening {
        let own = |all: &[&str]| all.iter().map(|s| s.to_string()).collect();
        Evening {
            artists: own(artists),
            genres: own(genres),
            kind,
        }
    }

    fn taste() -> Taste {
        let club = vec![
            evening(
                &["Rasterfeld", "Ada Umspann"],
                &["Techno"],
                SchemaType::DanceEvent,
            ),
            evening(
                &["Trafo Süd"],
                &["Techno", "Ambient"],
                SchemaType::DanceEvent,
            ),
        ];
        Taste::new(["Lotte Fluss"], &[("Kellerclub".into(), club)])
    }

    fn points(programme: &[Evening]) -> f64 {
        taste().ties(programme).iter().map(|t| t.0).sum()
    }

    #[test]
    fn whom_they_follow_says_most() {
        let ties = taste().ties(&[
            evening(&["RASTERFELD"], &[], SchemaType::DanceEvent),
            evening(&["Lotte Fluss", "Lotte Fluss"], &[], SchemaType::MusicEvent),
        ]);
        assert_eq!(ties[0].1, Tie::Follows(vec!["Lotte Fluss".into()]));
        let shares = Tie::Shares(vec!["RASTERFELD".into()], "Kellerclub".into());
        assert_eq!(ties[1].1, shares);
    }

    #[test]
    fn genres_need_more_than_one_evening() {
        let night = evening(&["Wer"], &["techno"], SchemaType::DanceEvent);
        let many = vec![night.clone(); 6];
        assert!(points(&many) > points(&[night]) + 10.0);
        let ties = taste().ties(&many);
        assert_eq!(ties[0].1, Tie::Genres(vec!["techno".into()]));
    }

    #[test]
    fn something_else_is_not_worth_a_look() {
        let reading = vec![evening(&["Eine Autorin"], &["Lyrik"], SchemaType::LiteraryEvent); 9];
        assert_eq!(points(&reading), 0.0);
        let one = [evening(&[], &[], SchemaType::DanceEvent)];
        assert!(points(&one) < WORTH_A_LOOK);
        assert!(Taste::new([], &[]).is_empty());
    }
}
