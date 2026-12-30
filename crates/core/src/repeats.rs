//! What comes again and again at a venue, by the words its titles share. From that we know
//! which words to hide if somebody has seen enough of it.

use crate::choice::plain;
use crate::genre;
use chrono::{Datelike, NaiveDate, Weekday};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Longer runs of words are a title, not a series.
const LONGEST: usize = 6;

/// Words that say nothing about what it is.
const FILLER: [&str; 54] = [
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
    // What stands between two names.
    "feat",
    "featuring",
    "feature",
    "present",
    "presents",
    "presented",
    "präsentiert",
    "präsentieren",
    "support",
    "supported",
    "guest",
    "guests",
    "gast",
    "gäste",
    "plus",
];

/// Words that say what kind of evening it is, when it is or how it stands. They may be part of a
/// name, "Kellerklang Festival", but alone or among themselves they name no series.
const GENERAL: [&str; 81] = [
    "konzert",
    "konzerte",
    "concert",
    "concerts",
    "gig",
    "tour",
    "tournee",
    "show",
    "shows",
    "party",
    "festival",
    "lesung",
    "film",
    "kino",
    "theater",
    "comedy",
    "ausstellung",
    "workshop",
    "event",
    "events",
    "veranstaltung",
    "programm",
    "abend",
    "nacht",
    "night",
    "album",
    "release",
    "releaseshow",
    "releaseparty",
    "releasekonzert",
    "record",
    "special",
    "set",
    "premiere",
    "vernissage",
    "finissage",
    "eröffnung",
    "world",
    "europe",
    "european",
    "germany",
    "deutschland",
    "einlass",
    "doors",
    "beginn",
    "eintritt",
    "frei",
    "open",
    "air",
    "offen",
    "offene",
    "offener",
    "offenes",
    "abgesagt",
    "ausverkauft",
    "verlegt",
    "verschoben",
    "cancelled",
    "sold",
    "out",
    "nachholtermin",
    "zusatztermin",
    "zusatzkonzert",
    "zusatzshow",
    "ersatztermin",
    "januar",
    "februar",
    "märz",
    "april",
    "mai",
    "juni",
    "juli",
    "august",
    "september",
    "oktober",
    "november",
    "dezember",
    "winter",
    "sommer",
    "herbst",
    "frühling",
];

/// Words as they are compared: without case and signs, and without the "und" that the next title
/// prints as "&" or leaves out.
pub fn key(words: &str) -> String {
    let words = plain(words);
    let said = words.split(' ').filter(|w| !matches!(*w, "und" | "and"));
    said.collect::<Vec<_>>().join(" ")
}

/// Could a series be called that? "Konzert", "Release Party" and "Tour 2027" could not.
pub fn could_name(words: &str) -> bool {
    let words = plain(words);
    let general = |w: &str| {
        !w.chars().any(char::is_alphabetic) || FILLER.contains(&w) || GENERAL.contains(&w)
    };
    genre::kind(&words).is_none() && !words.split(' ').all(general)
}

/// The titles of one venue.
#[derive(Debug, Default)]
pub struct Repeats {
    /// In how many titles these words stand next to each other.
    counts: HashMap<String, usize>,
}

/// Some words of a title that stand next to each other.
struct Run {
    /// As printed.
    shown: String,
    plain: String,
    /// How many of its words say something.
    telling: usize,
    /// Only a piece of what stands in quotes or brackets.
    piece: bool,
}

const QUOTES: &str = "\"„“”«»()[]";

/// Which words stand in quotes or brackets, first and last. One that is only closed began with
/// the title, one that is only opened ends with it.
fn quoted(words: &[(&str, String)]) -> Vec<(usize, usize)> {
    let quote = |c: char| QUOTES.contains(c);
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut open = None;
    for (i, (w, _)) in words.iter().enumerate() {
        let from = w.find(char::is_alphanumeric).unwrap_or(0);
        let last = w.char_indices().rfind(|(_, c)| c.is_alphanumeric());
        let (to, end) = last.map_or((w.len(), ' '), |(i, c)| (i + c.len_utf8(), c));
        if open.is_none() && w[..from].contains(quote) {
            open = Some(i);
        }
        // Not the inches of a record: 12"
        let closes = w[to..].contains(quote) && !(open.is_none() && end.is_numeric());
        if closes {
            let begin = open.take().or(out.is_empty().then_some(0));
            out.extend(begin.map(|b| (b, i)));
        }
    }
    out.extend(open.map(|b| (b, words.len() - 1)));
    out
}

/// Without punctuation around it, but with both quotes if one of them is needed.
fn trimmed(run: &str) -> &str {
    let short = run.trim_matches(|c: char| !c.is_alphanumeric());
    let count = |all: &str| short.chars().filter(|c| all.contains(*c)).count();
    let whole = count("\"„“”«»") % 2 == 0 && count("([") == count(")]");
    match whole {
        true => short,
        false => run.trim_matches(|c: char| !c.is_alphanumeric() && !QUOTES.contains(c)),
    }
}

/// Never cuts through quotes or brackets.
fn runs(title: &str) -> Vec<Run> {
    let printed: Vec<&str> = title.split_whitespace().collect();
    // "&" is no word, but what stands between two of them is printed along.
    let (at, words): (Vec<usize>, Vec<(&str, String)>) = printed
        .iter()
        .enumerate()
        .map(|(i, w)| (i, (*w, key(w))))
        .filter(|(_, (_, p))| !p.is_empty())
        .unzip();
    let quoted = quoted(&words);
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
            let last = to - 1;
            let cuts = |&(a, b): &(usize, usize)| {
                let apart = last < a || b < from;
                let around = from <= a && b <= last;
                let within = a <= from && last <= b;
                !apart && !around && !within
            };
            if quoted.iter().any(cuts) {
                continue;
            }
            let shown = printed[at[from]..=at[last]].join(" ");
            out.push(Run {
                shown: trimmed(&shown).to_owned(),
                plain: run.iter().map(|w| &*w.1).collect::<Vec<_>>().join(" "),
                telling: run.iter().filter(|w| telling(&w.1)).count(),
                piece: quoted
                    .iter()
                    .any(|&(a, b)| a <= from && last <= b && (a, b) != (from, last)),
            });
        }
    }
    out
}

impl Repeats {
    pub fn new<'a>(titles: impl IntoIterator<Item = &'a str>) -> Repeats {
        let mut counts = HashMap::new();
        for t in titles {
            let own: HashSet<String> = runs(t).into_iter().map(|r| r.plain).collect();
            for run in own {
                *counts.entry(run).or_default() += 1;
            }
        }
        Repeats { counts }
    }

    /// The words that name the series a title belongs to, and in how many titles they stand.
    /// Without a series: the whole title.
    pub fn series(&self, title: &str) -> (String, usize) {
        self.best(&runs(title))
            .unwrap_or_else(|| (title.trim().to_owned(), 1))
    }

    /// The same for somebody who wants to follow it: "Konzert" can be hidden, but is no series.
    pub fn named(&self, title: &str) -> Option<(String, usize)> {
        let mut runs = runs(title);
        runs.retain(|r| could_name(&r.plain));
        self.best(&runs)
    }

    fn best(&self, runs: &[Run]) -> Option<(String, usize)> {
        let first = &runs.first()?.plain;
        let best = |start: bool, pieces: bool| {
            runs.iter()
                .filter(|r| pieces || !r.piece)
                .filter(|r| !start || r.plain.starts_with(first))
                .filter_map(|r| Some((r, *self.counts.get(&r.plain).filter(|n| **n > 1)?)))
                // Two words both titles share say more than one that a few more have.
                .max_by_key(|(r, n)| (n * r.telling, std::cmp::Reverse(r.plain.len())))
                .map(|(r, n)| (r.shown.clone(), n))
        };
        // Titles begin with what it is; "im Foyer" at the end is where. A word out of the middle
        // of a quoted title is the last resort.
        best(true, false)
            .or_else(|| best(false, false))
            .or_else(|| best(true, true))
            .or_else(|| best(false, true))
    }
}

/// Do these words stand next to each other in the title?
pub fn names(title: &str, words: &str) -> bool {
    let words = key(words);
    !words.is_empty() && format!(" {} ", key(title)).contains(&format!(" {words} "))
}

/// These words as this title prints them.
pub fn printed(title: &str, words: &str) -> Option<String> {
    let words = key(words);
    let run = runs(title).into_iter().find(|r| r.plain == words);
    run.map(|r| r.shown)
}

/// How often something comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Every {
    Week,
    SecondWeek,
    Month,
}

/// The usual weekday of these days and how often they come, each only if nearly all of them agree.
pub fn rhythm(days: &[NaiveDate]) -> (Option<Weekday>, Option<Every>) {
    let days: BTreeSet<NaiveDate> = days.iter().copied().collect();
    if days.len() < 3 {
        return (None, None);
    }
    let nearly_all = |n: usize, of: usize| n * 4 >= of * 3;
    let on = |w: Weekday| days.iter().filter(|d| d.weekday() == w).count();
    let week = days.iter().map(|d| d.weekday()).max_by_key(|w| on(*w));
    let week = week.filter(|w| nearly_all(on(*w), days.len()));
    let gaps = days.iter().zip(days.iter().skip(1));
    let gaps: Vec<i64> = gaps.map(|(a, b)| (*b - *a).num_days()).collect();
    let every = [
        (Every::Week, 6..=8),
        (Every::SecondWeek, 13..=15),
        (Every::Month, 26..=36),
    ];
    let every = every.into_iter().find(|(_, about)| {
        let fits = gaps.iter().filter(|g| about.contains(*g)).count();
        nearly_all(fits, gaps.len())
    });
    (week, every.map(|e| e.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_series_has_a_rhythm_if_its_dates_agree() {
        let days =
            |all: &[&str]| -> Vec<NaiveDate> { all.iter().map(|d| d.parse().unwrap()).collect() };
        let weekly = days(&[
            "2027-01-07",
            "2027-01-14",
            "2027-01-21",
            "2027-01-28",
            "2027-02-05",
        ]);
        assert_eq!(rhythm(&weekly), (Some(Weekday::Thu), Some(Every::Week)));
        let monthly = days(&["2027-01-07", "2027-02-04", "2027-03-04"]);
        assert_eq!(rhythm(&monthly), (Some(Weekday::Thu), Some(Every::Month)));
        let any = days(&["2027-01-07", "2027-01-09", "2027-03-01"]);
        assert_eq!(rhythm(&any), (None, None));
        assert_eq!(rhythm(&weekly[..2]), (None, None));
    }

    #[test]
    fn words_are_shown_as_the_title_prints_them() {
        let title = "Heute: KellerKlang #12 mit Ada";
        assert_eq!(
            printed(title, "kellerklang").as_deref(),
            Some("KellerKlang")
        );
        assert_eq!(printed(title, "Ada mit"), None);
    }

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
    fn words_between_names_are_no_series() {
        let loch = [
            "Ada feat. Bo",
            "Cem feat. Dora",
            "Loch presents Eli",
            "Fee (feat. Gil)",
            "Hana presents Ida",
            "Support: Jo",
        ];
        let r = Repeats::new(loch);
        for title in loch {
            assert_eq!(r.named(title), None, "{title}");
            assert_eq!(r.series(title), (title.into(), 1), "nothing to hide either");
        }
    }

    #[test]
    fn what_kind_of_evening_it_is_names_no_series() {
        for general in [
            "Konzert",
            "live",
            "Tour",
            "World Tour 2027",
            "Release Party",
            "2027",
            "Open",
            "Open Air",
        ] {
            assert!(!could_name(general), "{general}");
        }
        for name in [
            "Jam Session",
            "Kellerklang Festival",
            "Open Stage",
            "Poetry Slam",
        ] {
            assert!(could_name(name), "{name}");
        }
        let r = Repeats::new([
            "Konzert: Kellerklang Ada",
            "Konzert: Kellerklang Bo",
            "Konzert: Kellerklang Cem",
            "Konzert: Dora",
            "Konzert Eli",
            "Konzert Fee",
            "Konzert Gil",
        ]);
        assert_eq!(r.series("Konzert: Dora"), ("Konzert".into(), 7));
        assert_eq!(r.named("Konzert: Dora"), None);
        let (words, dates) = r.named("Konzert: Kellerklang Ada").unwrap();
        assert!(words.ends_with("Kellerklang") && dates == 3, "{words}");
    }

    #[test]
    fn a_name_is_not_cut_out_of_quotes() {
        let choir = [
            "\"Lieder gegen Hass\" Demokratiechor",
            "\"Stimmen gegen Hass\" Demokratiechor",
            "Gemeinsam gegen Hass\" Demokratiechor",
        ];
        let r = Repeats::new(choir);
        for title in choir {
            assert_eq!(r.series(title), ("Demokratiechor".into(), 3), "{title}");
        }
        let same = ["\"Hass\" Demokratiechor (Probe)"; 3];
        let r = Repeats::new(same);
        assert_eq!(r.series(same[0]).0, same[0], "with all its quotes");

        // Inside of quotes there may be a series, too.
        let club = [
            "„Kellerklang Ada“",
            "„Kellerklang Bo“",
            "Cem: „Kellerklang“",
        ];
        let r = Repeats::new(club);
        assert_eq!(r.series(club[0]), ("Kellerklang".into(), 3));
        assert_eq!(r.series(club[2]), ("Kellerklang".into(), 3));
        // Inches are no quotes.
        let vinyl = ["Vinyl 12\" Nacht Ada", "Vinyl 12\" Nacht Bo"];
        assert_eq!(Repeats::new(vinyl).series(vinyl[0]).1, 2);
    }

    #[test]
    fn what_stands_between_words_is_printed_along() {
        let choir = ["\"Singen & Lachen\" Kellerchor"; 3];
        let (words, dates) = Repeats::new(choir).named(choir[0]).unwrap();
        assert_eq!((&*words, dates), (choir[0], 3));
        let title = "Ada & Cem - Kellerklang";
        assert_eq!(printed(title, "ada cem").as_deref(), Some("Ada & Cem"));
        assert_eq!(
            printed(title, "Kellerklang").as_deref(),
            Some("Kellerklang")
        );
    }

    #[test]
    fn und_is_the_same_as_its_sign() {
        let choir = [
            "\"Singen statt Zanken & Schweigen\" - Kellerchor für alle",
            "\"Singen statt Zanken & Schweigen\" - Kellerchor für alle",
            "Singen statt Zanken und Schweigen - Kellerchor für alle",
        ];
        let r = Repeats::new(choir);
        for title in choir {
            let (words, dates) = r.named(title).unwrap();
            assert_eq!(
                (key(&words), dates),
                ("singen statt zanken schweigen kellerchor".into(), 3)
            );
            assert!(names(title, choir[2]) && names(title, choir[0]));
        }
        let (words, _) = r.named(choir[2]).unwrap();
        assert_eq!(words, "Singen statt Zanken und Schweigen - Kellerchor");
        assert!(!names("Sandra", "and") && !names("Ada und Bo", "und"));
    }

    #[test]
    fn words_match_whole() {
        assert!(names("Offenes KINDER-Schminken!", "kinder schminken"));
        assert!(!names("Kinderschminken", "Kinder"));
        assert!(!names("Alles", " - "));
    }
}
