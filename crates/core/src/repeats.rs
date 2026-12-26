//! What comes again and again at a venue, by the words its titles share. From that we know
//! which words to hide if somebody has seen enough of it.

use crate::choice::plain;
use std::collections::{HashMap, HashSet};

/// Longer runs of words are a title, not a series.
const LONGEST: usize = 6;

/// Words that say nothing about what it is.
const FILLER: [&str; 39] = [
    "und",
    "mit",
    "der",
    "die",
    "das",
    "den",
    "dem",
    "des",
    "ein",
    "eine",
    "einer",
    "einem",
    "für",
    "von",
    "vom",
    "zum",
    "zur",
    "bei",
    "beim",
    "auf",
    "aus",
    "über",
    "unter",
    "nach",
    "the",
    "and",
    "with",
    "for",
    "montag",
    "dienstag",
    "mittwoch",
    "donnerstag",
    "freitag",
    "samstag",
    "sonntag",
    "live",
    "uhr",
    "neu",
    "tickets",
];

/// The titles of one venue.
#[derive(Debug, Default)]
pub struct Repeats {
    /// In how many titles these words stand next to each other.
    counts: HashMap<String, usize>,
}

/// Runs of words, as printed and plain, and how many of them say something.
fn runs(title: &str) -> Vec<(String, String, usize)> {
    let words: Vec<(&str, String)> = title
        .split_whitespace()
        .map(|w| (w, plain(w)))
        .filter(|(_, p)| !p.is_empty())
        .collect();
    let telling =
        |p: &str| p.chars().filter(|c| c.is_alphabetic()).count() >= 3 && !FILLER.contains(&p);
    let mut out = Vec::new();
    for from in 0..words.len() {
        for to in from + 1..=words.len().min(from + LONGEST) {
            let run = &words[from..to];
            // "Kinderschminken mit" is no better than "Kinderschminken".
            if !telling(&run[0].1) || !telling(&run[run.len() - 1].1) {
                continue;
            }
            let shown = run.iter().map(|w| w.0).collect::<Vec<_>>().join(" ");
            let shown = shown
                .trim_matches(|c: char| !c.is_alphanumeric())
                .to_owned();
            let plain = run.iter().map(|w| &*w.1).collect::<Vec<_>>().join(" ");
            let telling = run.iter().filter(|w| telling(&w.1)).count();
            out.push((shown, plain, telling));
        }
    }
    out
}

impl Repeats {
    pub fn new<'a>(titles: impl IntoIterator<Item = &'a str>) -> Repeats {
        let mut counts = HashMap::new();
        for t in titles {
            let own: HashSet<String> = runs(t).into_iter().map(|r| r.1).collect();
            for run in own {
                *counts.entry(run).or_default() += 1;
            }
        }
        Repeats { counts }
    }

    /// The words that name the series a title belongs to, and in how many titles they stand.
    /// Without a series: the whole title.
    pub fn series(&self, title: &str) -> (String, usize) {
        let runs = runs(title);
        let first = runs.first().map(|r| r.1.clone()).unwrap_or_default();
        let best = |start: bool| {
            runs.iter()
                .filter(|r| !start || r.1.starts_with(&first))
                .filter_map(|r| Some((r, *self.counts.get(&r.1).filter(|n| **n > 1)?)))
                // Two words both titles share say more than one that a few more have.
                .max_by_key(|(r, n)| (n * r.2, std::cmp::Reverse(r.1.len())))
                .map(|(r, n)| (r.0.clone(), n))
        };
        // Titles begin with what it is; "im Foyer" at the end is where.
        best(true)
            .or_else(|| best(false))
            .unwrap_or_else(|| (title.trim().to_owned(), 1))
    }
}

/// Do these words stand next to each other in the title?
pub fn names(title: &str, words: &str) -> bool {
    let words = plain(words);
    !words.is_empty() && format!(" {} ", plain(title)).contains(&format!(" {words} "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUSE: [&str; 8] = [
        "Kinderschminken mit Lena",
        "Kinderschminken im Foyer",
        "Familiensonntag: Kinderschminken",
        "Öffentliche Führung: Monet",
        "Öffentliche Führung durch die Sammlung",
        "Öffentliche Probe",
        "Konzert im Foyer",
        "Lesung im Foyer",
    ];

    #[test]
    fn a_series_is_what_titles_share() {
        let r = Repeats::new(HOUSE);
        assert_eq!(r.series(HOUSE[0]), ("Kinderschminken".into(), 3));
        assert_eq!(r.series(HOUSE[1]).0, "Kinderschminken", "not the foyer");
        assert_eq!(r.series(HOUSE[2]).0, "Kinderschminken");
        assert_eq!(r.series(HOUSE[3]), ("Öffentliche Führung".into(), 2));
        let r = Repeats::new(["Nachts im Museum"]);
        assert_eq!(r.series("Nachts im Museum"), ("Nachts im Museum".into(), 1));
        assert_eq!(r.series(""), (String::new(), 1));
    }

    #[test]
    fn words_match_whole() {
        assert!(names("Offenes KINDER-Schminken!", "kinder schminken"));
        assert!(!names("Kinderschminken", "Kinder"));
        assert!(!names("Alles", " - "));
    }
}
