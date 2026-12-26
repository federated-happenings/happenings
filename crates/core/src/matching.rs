//! Matching stage 1: is this candidate an event we already know? (PLAN.md, phase 1)
//!
//! Decides in code, without a model. Stage 2 (phase 2) will take over pairs that end up as
//! [`Decision::Unclear`]; until then they count as two events, which is the harmless mistake.

use crate::EventCandidate;
use chrono::{DateTime, Duration, Utc};

/// What matching needs to know about a stored event.
#[derive(Debug, Clone)]
pub struct Known {
    pub id: i64,
    pub title: String,
    pub start_date: DateTime<Utc>,
    pub end_date: Option<DateTime<Utc>>,
    pub all_day: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    New,
    Same { id: i64, reason: String },
    Unclear { id: i64, reason: String },
}

const SAME: f64 = 0.8;
const UNCLEAR: f64 = 0.55;

/// `known` holds events of the same venue around the same day.
pub fn decide(candidate: &EventCandidate, known: &[Known]) -> Decision {
    if let Some(id) = same_run(candidate, known) {
        return Decision::Same {
            id,
            reason: "same venue and title, days overlap".into(),
        };
    }
    let best = known
        .iter()
        .filter(|k| {
            same_day(
                (k.start_date, k.all_day),
                (candidate.start_date, candidate.all_day),
            )
        })
        .map(|k| (similarity(&k.title, &candidate.title), k))
        .max_by(|a, b| a.0.total_cmp(&b.0));
    match best {
        Some((s, k)) if s >= SAME => Decision::Same {
            id: k.id,
            reason: format!("same venue and day, title similarity {s:.2}"),
        },
        Some((s, k)) if s >= UNCLEAR => Decision::Unclear {
            id: k.id,
            reason: format!("same venue and day, but title similarity only {s:.2}"),
        },
        _ => Decision::New,
    }
}

/// Lasts for days, like an exhibition.
pub fn is_run(start: DateTime<Utc>, end: Option<DateTime<Utc>>) -> bool {
    end.is_some_and(|e| e - start > Duration::hours(36))
}

/// An exhibition we know. Pages often print its last day only, so the first says little; and
/// if it is prolonged, only the title stays.
fn same_run(c: &EventCandidate, known: &[Known]) -> Option<i64> {
    let end = c.end_date.filter(|_| is_run(c.start_date, c.end_date))?;
    let alike = |k: &&Known| {
        let Some(until) = k.end_date.filter(|_| is_run(k.start_date, k.end_date)) else {
            return false;
        };
        let overlap = k.start_date <= end && c.start_date <= until;
        let same_end = (until - end).abs() < Duration::hours(26);
        overlap && similarity(&k.title, &c.title) >= if same_end { SAME } else { 0.95 }
    };
    known.iter().find(alike).map(|k| k.id)
}

/// Two starts, each with "no time known". Such a start is midnight, so an evening on that day is
/// far from it by the clock.
pub fn same_day(a: (DateTime<Utc>, bool), b: (DateTime<Utc>, bool)) -> bool {
    let hours = (b.0 - a.0).num_minutes() as f64 / 60.0;
    match (a.1, b.1) {
        (true, false) => (0.0..24.0).contains(&hours),
        (false, true) => (0.0..24.0).contains(&-hours),
        _ => hours.abs() < 14.0,
    }
}

/// Dice coefficient over letter pairs, with one shortcut: a title that contains all words
/// of the other ("Lotte Fluss" / "LOTTE FLUSS (Folk)") is the same.
pub fn similarity(a: &str, b: &str) -> f64 {
    let (a, b) = (normalize(a), normalize(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let (wa, wb): (Vec<_>, Vec<_>) = (a.split(' ').collect(), b.split(' ').collect());
    let (short, long) = if wa.len() <= wb.len() {
        (&wa, &wb)
    } else {
        (&wb, &wa)
    };
    if short.len() >= 2 && short.iter().all(|w| long.contains(w)) {
        return 0.9;
    }
    let (pa, mut pb) = (pairs(&a), pairs(&b));
    let total = pa.len() + pb.len();
    let hits = pa
        .iter()
        .filter(|p| {
            pb.iter()
                .position(|q| q == *p)
                .map(|i| pb.swap_remove(i))
                .is_some()
        })
        .count();
    2.0 * hits as f64 / total.max(1) as f64
}

fn normalize(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .filter(|c| *c != '\u{ad}')
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn pairs(s: &str) -> Vec<(char, char)> {
    s.split(' ')
        .flat_map(|w| {
            let c: Vec<char> = w.chars().collect();
            c.windows(2).map(|p| (p[0], p[1])).collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2027, 1, 2, h, 0, 0).unwrap()
    }

    fn known(title: &str, h: u32) -> Vec<Known> {
        vec![Known {
            id: 7,
            title: title.into(),
            start_date: at(h),
            end_date: None,
            all_day: false,
        }]
    }

    #[test]
    fn a_day_without_a_time_is_the_whole_day() {
        // Midnight in Berlin, and evenings around it.
        let day = (Utc.with_ymd_and_hms(2027, 1, 1, 23, 0, 0).unwrap(), true);
        assert!(same_day(day, (at(19), false)) && same_day((at(19), false), day));
        let before = Utc.with_ymd_and_hms(2027, 1, 1, 19, 0, 0).unwrap();
        assert!(!same_day(day, (before, false)));
        assert!(!same_day((before, false), (at(19), false)));
    }

    #[test]
    fn an_exhibition_is_known_by_title_and_last_day() {
        let known = [Known {
            end_date: Some(at(0) + Duration::days(60)),
            ..known("Monet. Licht und Wasser", 9).remove(0)
        }];
        let read = |title: &str, from: i64, until: i64| {
            let mut c = EventCandidate::new(title, at(0) + Duration::days(from));
            c.end_date = Some(at(0) + Duration::days(until));
            decide(&c, &known)
        };
        let same = |d| matches!(d, Decision::Same { id: 7, .. });
        assert!(same(read("Monet: Licht und Wasser", 20, 60)));
        assert!(same(read("Monet. Licht und Wasser", 20, 90)), "prolonged");
        assert!(!same(read("Monets Freunde", 20, 60)));
        assert!(!same(read("Monet. Licht und Wasser", 70, 90)), "again");
    }

    #[test]
    fn merges_spelling_variants() {
        let c = EventCandidate::new("LOTTE FLUSS – solo", at(19));
        assert!(matches!(
            decide(&c, &known("Lotte Fluss", 20)),
            Decision::Same { id: 7, .. }
        ));
    }

    #[test]
    fn keeps_different_events_of_one_evening_apart() {
        let c = EventCandidate::new("Kneipenquiz", at(18));
        assert_eq!(decide(&c, &known("Plattenabend", 20)), Decision::New);
    }

    #[test]
    fn short_overlap_is_unclear_not_same() {
        let c = EventCandidate::new("Jam für Anfänger", at(18));
        assert!(!matches!(
            decide(&c, &known("Jam", 20)),
            Decision::Same { .. }
        ));
    }
}
