//! Why nothing is on at a venue, as far as its own website says so (ADR 0075).

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Why {
    /// It takes a break. The date, if there is one, is the day it goes on.
    Pause,
    /// It says that nothing is planned.
    Nothing,
    /// All it lists is over. The date is the day of the latest.
    Past,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quiet {
    pub why: Why,
    /// Word for word from the page.
    pub quote: String,
    pub date: Option<NaiveDate>,
}

/// Older than that, a page says more about its care than about its programme.
const FRESH_DAYS: i64 = 550;

const PAUSE: [&str; 12] = [
    "pause",
    "winterschlaf",
    "sommerschlaf",
    "ferien",
    "umbau",
    "renovier",
    "sanier",
    "saisonende",
    "hibernat",
    "on a break",
    "season break",
    "refurbish",
];
const NO: [&str; 6] = ["kein", "keine", "keinen", "no", "nichts", "nothing"];
const THINGS: [&str; 14] = [
    "termin",
    "veranstaltung",
    "event",
    "ausstellung",
    "exhibition",
    "konzert",
    "concert",
    "show",
    "vorstellung",
    "party",
    "geplant",
    "planned",
    "scheduled",
    "angekündigt",
];

/// What a sentence says about the programme. Opening hours and closing days say nothing.
pub fn why(quote: &str) -> Option<Why> {
    let s = quote.to_lowercase();
    if PAUSE.iter().any(|w| s.contains(w)) {
        return Some(Why::Pause);
    }
    let words: Vec<&str> = s.split(|c: char| !c.is_alphanumeric()).collect();
    let no = words.iter().position(|w| NO.contains(w))?;
    let near = words.iter().skip(no + 1).filter(|w| !w.is_empty()).take(5);
    let thing = |w: &&str| THINGS.iter().any(|t| w.starts_with(t));
    near.into_iter().any(thing).then_some(Why::Nothing)
}

impl Quiet {
    /// Only what is over, if it is not too long ago.
    pub fn past(quote: String, last: NaiveDate, today: NaiveDate) -> Option<Quiet> {
        let ago = (today - last).num_days();
        (1..=FRESH_DAYS).contains(&ago).then_some(Quiet {
            why: Why::Past,
            quote,
            date: Some(last),
        })
    }

    /// It said when it goes on, and that is now.
    pub fn is_over(&self, today: NaiveDate) -> bool {
        self.why == Why::Pause && self.date.is_some_and(|d| d <= today)
    }

    /// The one that says most: a break before an empty list before a list of old events.
    pub fn best(all: Vec<Quiet>) -> Option<Quiet> {
        let rank = |q: &Quiet| match q.why {
            Why::Pause => (2, q.date),
            Why::Nothing => (1, None),
            Why::Past => (0, q.date),
        };
        all.into_iter().max_by_key(rank)
    }
}

/// Does this address lead to a programme? If it does and we saw nothing there, old dates
/// elsewhere on the site prove nothing.
pub fn is_programme(path: &str) -> bool {
    let path = path.to_lowercase();
    [
        "program",
        "spielplan",
        "kalender",
        "calendar",
        "termine",
        "veranstaltung",
        "ausstellung",
        "exhibition",
        "event",
        "agenda",
    ]
    .iter()
    .any(|w| path.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_says_why() {
        for (s, w) in [
            ("Heideglühen ist jetzt im Winterschlaf,", Some(Why::Pause)),
            ("Wir machen Sommerpause bis 3. September", Some(Why::Pause)),
            ("Zurzeit sind keine Termine geplant.", Some(Why::Nothing)),
            ("There are no upcoming events.", Some(Why::Nothing)),
            ("DO 24.12. und FR 25.12. geschlossen", None),
            ("Montags kein Einlass nach 17 Uhr", None),
            ("fr // 09.10.26 // Pre-Opening ab 17 h", None),
        ] {
            assert_eq!(why(s), w, "{s}");
        }
    }

    #[test]
    fn a_break_says_more_than_old_dates_and_ends() {
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        let today = day("2026-12-31");
        let past = Quiet::past("WOGA".into(), day("2026-10-10"), today).unwrap();
        assert!(Quiet::past("WOGA".into(), day("2019-10-10"), today).is_none());
        assert!(Quiet::past("WOGA".into(), today, today).is_none());
        let pause = Quiet {
            why: Why::Pause,
            quote: "Winterschlaf".into(),
            date: Some(day("2027-02-06")),
        };
        assert_eq!(Quiet::best(vec![past, pause.clone()]), Some(pause.clone()));
        assert!(!pause.is_over(today) && pause.is_over(day("2027-02-06")));
    }
}
