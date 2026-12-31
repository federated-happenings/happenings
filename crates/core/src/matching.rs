//! Matching stage 1: is this candidate an event we already know? (PLAN.md, phase 1)
//!
//! Decides in code, without a model. What is not clear counts as two events, which is the
//! harmless mistake. [`suspicion`] finds such pairs among the stored events for stage 2, where
//! a model or a person decides (ADR 0032).

use crate::EventCandidate;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use std::collections::HashSet;

/// What matching needs to know about a stored event.
#[derive(Debug, Clone)]
pub struct Known {
    pub id: i64,
    pub title: String,
    pub start_date: DateTime<Utc>,
    pub end_date: Option<DateTime<Utc>>,
    pub all_day: bool,
    /// The candidate's own source has told of it.
    pub own: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    New,
    Same { id: i64, reason: String },
}

const SAME: f64 = 0.8;
const UNCLEAR: f64 = 0.55;
/// Hours between two starts. More, and it is the afternoon show and the evening show.
const SHOW: i64 = 3;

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
        .filter(|k| {
            let timed = !k.all_day && !candidate.all_day;
            !timed || (k.start_date - candidate.start_date).abs() <= Duration::hours(SHOW)
        })
        .map(|k| (similarity(&k.title, &candidate.title), k))
        .max_by(|(s, a), (t, b)| {
            // Alike to the letter, as with two shows a day: the source's own, then the nearer.
            let far = |k: &Known| (k.start_date - candidate.start_date).abs();
            let by_title = s.total_cmp(t).then(a.own.cmp(&b.own));
            by_title.then_with(|| far(b).cmp(&far(a)))
        });
    match best {
        Some((s, k)) if s >= SAME && !numbered_apart(&k.title, &candidate.title) => {
            Decision::Same {
                id: k.id,
                reason: format!("same venue and day, title similarity {s:.2}"),
            }
        }
        _ => Decision::New,
    }
}

/// One of two stored events that may be the same.
#[derive(Debug, Clone, Copy)]
pub struct Side<'a> {
    pub title: &'a str,
    pub start_date: DateTime<Utc>,
    pub end_date: Option<DateTime<Utc>>,
    pub all_day: bool,
    pub performers: &'a [String],
}

/// Is it worth asking whether these two are one? Says why. `same_venue`: if not, they are at
/// places next to each other, and more has to fit.
pub fn suspicion(a: Side<'_>, b: Side<'_>, same_venue: bool) -> Option<String> {
    let alike = similarity(a.title, b.title);
    let runs = (
        is_run(a.start_date, a.end_date),
        is_run(b.start_date, b.end_date),
    );
    match runs {
        (true, true) => {
            let ends = |s: Side<'_>| s.end_date.unwrap_or(s.start_date);
            let overlap = a.start_date <= ends(b) && b.start_date <= ends(a);
            let enough = if same_venue { UNCLEAR } else { SAME };
            if overlap && alike >= enough {
                return Some(format!("days overlap, title similarity {alike:.2}"));
            }
            let same_end = (ends(a) - ends(b)).abs() < Duration::hours(26);
            return (overlap && same_venue && (same_end || named(a, b)))
                .then(|| "same venue, same people or last day".into());
        }
        // An opening is not the exhibition, a concert not the festival.
        (true, false) | (false, true) => return None,
        (false, false) => {}
    }
    if !same_day((a.start_date, a.all_day), (b.start_date, b.all_day)) {
        return None;
    }
    let timed = !a.all_day && !b.all_day;
    let apart = (a.start_date - b.start_date).abs();
    if !same_venue {
        return (alike >= SAME && (!timed || apart <= Duration::hours(2)))
            .then(|| format!("next door on the same day, title similarity {alike:.2}"));
    }
    if alike >= UNCLEAR {
        return Some(format!("same venue and day, title similarity {alike:.2}"));
    }
    if named(a, b) {
        return Some("same venue and day, same people".into());
    }
    (timed && apart <= Duration::minutes(30)).then(|| "same venue and time".into())
}

/// Does one of them name somebody who plays at the other?
fn named(a: Side<'_>, b: Side<'_>) -> bool {
    of_whom(&people(a), b) + of_whom(&people(b), a) > 0
}

/// How many of these people does the other one name?
fn of_whom(who: &HashSet<String>, other: Side<'_>) -> usize {
    let there = [other.title]
        .into_iter()
        .chain(other.performers.iter().map(String::as_str))
        .map(|t| format!(" {} ", plain(t)))
        .collect::<String>();
    let there = |p: &&String| there.contains(&format!(" {p} "));
    who.iter().filter(there).count()
}

/// Who plays, one by one and without how: "Kessler (live) b2b Mira" are Kessler and Mira.
fn people(side: Side<'_>) -> HashSet<String> {
    let mut all = HashSet::new();
    for name in side.performers {
        let mut depth = 0;
        let bare: String = name
            .chars()
            .map(|c| {
                depth += i32::from(matches!(c, '(' | '['));
                let kept = if depth > 0 { ' ' } else { c };
                depth -= i32::from(matches!(c, ')' | ']') && depth > 0);
                kept
            })
            .collect();
        let bare = plain(&bare);
        let words: Vec<&str> = bare.split(' ').collect();
        for one in words.split(|w| matches!(*w, "b2b" | "b3b" | "f2f")) {
            let one = one.join(" ");
            let one = [" live", " dj set", " live set"]
                .iter()
                .find_map(|how| one.strip_suffix(how))
                .unwrap_or(&one);
            if !one.is_empty() {
                all.insert(one.to_owned());
            }
        }
    }
    all
}

/// The same for two entries of one source. It tells its events apart, so much has to fit: the
/// same start, and at least two people and half of the shorter line-up at both.
pub fn listed_twice(a: Side<'_>, b: Side<'_>) -> Option<String> {
    let run = |s: Side<'_>| is_run(s.start_date, s.end_date);
    if run(a) || run(b) || a.all_day || b.all_day {
        return None;
    }
    if (a.start_date - b.start_date).abs() > Duration::minutes(30) {
        return None;
    }
    let (of_a, of_b) = (people(a), people(b));
    let both = of_whom(&of_a, b).max(of_whom(&of_b, a));
    (both >= 2 && both * 2 >= of_a.len().min(of_b.len()))
        .then(|| format!("one source, same start, {both} people at both"))
}

/// Does the address name a day, as in `/schedule/2027-01-16`, that is not the day of the event?
pub fn links_to_another_day(url: &str, start: DateTime<Utc>) -> bool {
    // A day and not less, for time zones and for nights that begin after midnight.
    off_by(url, start).is_some_and(|off| off > Duration::hours(24))
}

/// The days an address names, each with where in it the day begins.
pub fn days_in(url: &str) -> Vec<(usize, NaiveDate)> {
    let mut numbers = Vec::new();
    let mut at = 0;
    for n in url.split(|c: char| !c.is_ascii_digit()) {
        numbers.push((at, n));
        // What parts them may take more than one byte.
        let end = at + n.len();
        at = end + url[end..].chars().next().map_or(0, char::len_utf8);
    }
    let day = |n: &[(usize, &str)]| {
        let long = n[0].1.len() == 4 && n[1].1.len() == 2 && n[2].1.len() == 2;
        let text = long.then(|| format!("{}-{}-{}", n[0].1, n[1].1, n[2].1))?;
        Some((n[0].0, text.parse().ok()?))
    };
    numbers.windows(3).filter_map(day).collect()
}

/// How far a start is from noon of the day an address names, the nearest if it names several.
pub fn off_by(url: &str, start: DateTime<Utc>) -> Option<Duration> {
    let noon = |d: NaiveDate| Some(d.and_hms_opt(12, 0, 0)?.and_utc());
    let days = days_in(url).into_iter().filter_map(|(_, d)| noon(d));
    days.map(|d| (d - start).abs()).min()
}

/// Is it an address of that day, as far as one can say without the time zone?
pub fn links_to_its_day(url: &str, start: DateTime<Utc>) -> bool {
    off_by(url, start).is_some_and(|off| off <= Duration::hours(14))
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
    let (a, b) = (plain(a), plain(b));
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

/// "ab 4" and "ab 8", "Teil 1" and "Teil 2": one letter apart and yet two events.
fn numbered_apart(a: &str, b: &str) -> bool {
    let numbers = |s: &str| -> Vec<String> {
        let words = plain(s);
        let words = words.split(' ').filter(|w| w.contains(char::is_numeric));
        words.map(str::to_owned).collect()
    };
    let (a, b) = (numbers(a), numbers(b));
    !a.is_empty() && !b.is_empty() && a != b
}

/// A name without the city in it: "Stadthalle" for "Stadthalle Wuppertal" in Wuppertal.
/// Empty if nothing else is left.
pub fn without_city(name: &str, city: &str) -> String {
    let city = plain(city);
    let city: Vec<&str> = city.split(' ').collect();
    let words = name.split_whitespace();
    let kept = words.filter(|w| !plain(w).split(' ').all(|w| city.contains(&w)));
    kept.collect::<Vec<_>>().join(" ")
}

/// Whether the name on the map has a number that ours lacks. It tells houses apart:
/// "K20 - Kunstsammlung NRW" is only one part of "Kunstsammlung NRW".
pub fn is_only_part(on_map: &str, ours: &str) -> bool {
    let (map, own) = (plain(on_map), plain(ours));
    let own: Vec<&str> = own.split(' ').collect();
    let mut numbers = map.split(' ').filter(|w| w.contains(char::is_numeric));
    numbers.any(|n| !own.contains(&n))
}

/// Whether a house on the map has the name of ours.
pub fn is_named(on_map: &str, ours: &str) -> bool {
    !is_only_part(on_map, ours) && similarity(on_map, ours) >= 0.85
}

/// Whether the longer name has all words of the shorter one, whatever the city: "K20" and
/// "K20 - Kunstsammlung NRW". Much weaker than [`similarity`], so something else must agree.
pub fn is_short_for(short: &str, long: &str, city: &str) -> bool {
    let (short, long) = (plain(&without_city(short, city)), plain(long));
    let long: Vec<&str> = long.split(' ').collect();
    !short.is_empty() && short.split(' ').all(|w| long.contains(&w))
}

/// Instruments as programmes print them behind a name. Migration 0053 has the same list.
pub const INSTRUMENTS: [&str; 73] = [
    "akkordeon",
    "altsaxofon",
    "altsaxophon",
    "banjo",
    "bariton",
    "baritonsaxofon",
    "baritonsaxophon",
    "bass",
    "bassgitarre",
    "bassklarinette",
    "bassoon",
    "bratsche",
    "cello",
    "cembalo",
    "clarinet",
    "cornet",
    "double-bass",
    "drums",
    "e-bass",
    "e-gitarre",
    "electronics",
    "elektronik",
    "fagott",
    "flöte",
    "flügel",
    "flügelhorn",
    "flute",
    "geige",
    "gesang",
    "gitarre",
    "guitar",
    "harfe",
    "harp",
    "horn",
    "keyboard",
    "keyboards",
    "keys",
    "klarinette",
    "klavier",
    "kontrabass",
    "live-elektronik",
    "marimba",
    "oboe",
    "orgel",
    "percussion",
    "perkussion",
    "piano",
    "posaune",
    "querflöte",
    "sax",
    "saxofon",
    "saxophon",
    "saxophone",
    "schlagzeug",
    "sopran",
    "sopransaxofon",
    "sopransaxophon",
    "stimme",
    "synthesizer",
    "tenorsaxofon",
    "tenorsaxophon",
    "trombone",
    "trompete",
    "trumpet",
    "tuba",
    "vibrafon",
    "vibraphon",
    "viola",
    "violin",
    "violine",
    "violoncello",
    "vocals",
    "voice",
];

/// "Lotte Fluss – Posaune / Tuba" is Lotte Fluss. Any other name with a dash stays as it is.
pub fn without_instrument(name: &str) -> &str {
    let played = |tail: &str| {
        let tail = tail
            .to_lowercase()
            .replace(" und ", ",")
            .replace(" and ", ",");
        tail.split(['/', ',', '&', '+'])
            .all(|w| INSTRUMENTS.contains(&w.trim()))
    };
    let dash = [" – ", " — ", " - "];
    let cut = dash.iter().filter_map(|d| name.split_once(d));
    let cut = cut.filter(|(who, tail)| !who.trim().is_empty() && played(tail));
    cut.map(|(who, _)| who.trim()).next().unwrap_or(name)
}

/// Words in lower case with single spaces between, without punctuation.
pub fn plain(s: &str) -> String {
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

    #[test]
    fn instruments_are_no_part_of_a_name() {
        for (printed, who) in [
            ("Lotte Fluss – Posaune", "Lotte Fluss"),
            ("Ada Umspann - Saxophon / Fagott", "Ada Umspann"),
            ("Trafo Süd — Klavier, Stimme und Flöte", "Trafo Süd"),
            ("Schlagzeug – Drums – Bass", "Schlagzeug – Drums – Bass"),
            ("Anna-Lena Posaune", "Anna-Lena Posaune"),
            (
                "Kabelbrand – Live in Wuppertal",
                "Kabelbrand – Live in Wuppertal",
            ),
            (
                "Resi Dent – Posaune für alle",
                "Resi Dent – Posaune für alle",
            ),
            (" – Posaune", " – Posaune"),
        ] {
            assert_eq!(without_instrument(printed), who, "{printed}");
        }
    }

    #[test]
    fn short_names_of_houses() {
        let short = |a: &str, b: &str, city: &str| is_short_for(a, b, city);
        assert!(short("K20", "K20 - Kunstsammlung NRW", "Düsseldorf"));
        assert!(!short("K21", "K20 - Kunstsammlung NRW", "Düsseldorf"));
        let park = "Skulpturenpark Waldfrieden";
        assert!(short("Skulpturenpark Wuppertal", park, "Wuppertal"));
        assert!(!short("Wuppertal", "Oper Wuppertal", "Wuppertal"));
        assert!(!short("Café im Skulpturenpark", park, "Wuppertal"));
        assert_eq!(
            without_city("Stadthalle Wuppertal", "Wuppertal"),
            "Stadthalle"
        );
        assert_eq!(without_city("Köln", "Köln"), "");
        assert!(is_named("Halle 32", "HALLE 32"));
        assert!(!is_named("K20 - Kunstsammlung NRW", "Kunstsammlung NRW"));
        assert!(is_only_part("K20 - Kunstsammlung NRW", "Kunstsammlung"));
        assert!(!is_only_part("K20 - Kunstsammlung NRW", "K20"));
    }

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
            own: false,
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
    fn other_numbers_are_other_events() {
        let c = EventCandidate::new("Vorlesen für Kinder ab 8", at(16));
        assert_eq!(
            decide(&c, &known("Vorlesen für Kinder ab 4", 16)),
            Decision::New
        );
        assert!(matches!(
            decide(&c, &known("Vorlesen für Kinder", 16)),
            Decision::Same { .. }
        ));
    }

    #[test]
    fn short_overlap_is_not_the_same() {
        let c = EventCandidate::new("Jam für Anfänger", at(18));
        assert_eq!(decide(&c, &known("Jam", 20)), Decision::New);
    }

    #[test]
    fn of_two_shows_a_day_the_nearer_one_is_meant() {
        let mut shows = known("Kindertheater", 14);
        shows.extend(known("Kindertheater", 17));
        shows[1].id = 8;
        for (hour, id) in [(14, 7), (17, 8)] {
            let c = EventCandidate::new("Kindertheater", at(hour));
            assert!(matches!(decide(&c, &shows), Decision::Same { id: i, .. } if i == id));
        }
        let c = EventCandidate::new("Kindertheater", at(10));
        assert_eq!(decide(&c, &shows), Decision::New, "a third one");
        // What the source called it itself counts more than the hour.
        shows[0].own = true;
        let c = EventCandidate::new("Kindertheater", at(17));
        assert!(matches!(decide(&c, &shows), Decision::Same { id: 7, .. }));
    }

    #[test]
    fn a_source_may_list_a_night_twice() {
        let night = ["Moiré", "DJ Kork", "Rasterfeld"].map(str::to_owned);
        let longer = ["moiré", "Pia", "DJ Kork", "Jo", "Mira"].map(str::to_owned);
        let side = |hour, performers| Side {
            title: "Clubnight",
            start_date: at(hour),
            end_date: None,
            all_day: false,
            performers,
        };
        let twice = |a, b| listed_twice(a, b).is_some();
        assert!(twice(side(20, &night), side(20, &longer)));
        assert!(!twice(side(18, &night), side(20, &longer)));
        assert!(!twice(side(20, &night[..1]), side(20, &longer)));
        assert!(!twice(side(20, &[]), side(20, &[])));

        // Seen at a club: one list has every name, the other how they play. Three of the first
        // are from another night.
        let one_by_one = [
            "Kasimyn",
            "Lee Gamble",
            "Matildnz",
            "Tim Reaper",
            "Space Afrika",
            "Kessler",
            "gyrofield",
            "Opium Hum",
            "n:in",
            "aphasit",
            "ole b/p",
            "mmara",
            "Køps",
            "sofiverse",
            "Greta Perola",
        ]
        .map(str::to_owned);
        let as_played = [
            "Kasimyn",
            "Lee Gamble",
            "Matildnz",
            "Tim Reaper",
            "Space Afrika (live)",
            "Kessler (live)",
            "gyrofield b2b Opium Hum",
            "n:in b2b aphasit",
            "ole b/p b2b mmara",
        ]
        .map(str::to_owned);
        let why = listed_twice(side(20, &one_by_one), side(20, &as_played));
        assert!(why.unwrap().contains("12 people"));
        assert!(!twice(side(20, &one_by_one[12..]), side(20, &as_played)));
    }

    #[test]
    fn a_link_may_name_another_day() {
        let wrong = |url| links_to_another_day(url, at(20)); // January 2nd, 2027
        assert!(wrong("https://club.example/schedule/2026-12-31"));
        assert!(wrong("https://club.example/2027/01/14/open-lobby"));
        assert!(!wrong("https://club.example/schedule/2027-01-02"));
        assert!(!wrong("https://club.example/schedule/2027-01-02?id=77"));
        // A night that begins after midnight belongs to the day before.
        let eve = "https://club.example/schedule/2027-01-01";
        assert!(wrong(eve) && !links_to_another_day(eve, at(0)));
        assert!(!wrong("https://club.example/e/4711"));
        assert!(!wrong("https://club.example/2027/clubnight"));
        let url = "https://clüb.example/1/2027-01-02-über-2027/01/03";
        let days = days_in(url);
        assert_eq!(days.len(), 2);
        assert!(url[days[1].0..].starts_with("2027/01/03"));
        assert!(links_to_its_day(url, at(20)) && !links_to_its_day(eve, at(20)));
    }

    #[test]
    fn asks_about_what_may_be_one() {
        let who = ["Lotte Fluss".to_owned()];
        let side = |title, hour, performers| Side {
            title,
            start_date: at(hour),
            end_date: None,
            all_day: false,
            performers,
        };
        let asked = |a, b, same_venue| suspicion(a, b, same_venue).is_some();
        let concert = side("Lieder am Kamin", 20, &who);
        assert!(asked(
            concert,
            side("Konzert mit Lotte Fluss", 19, &[]),
            true
        ));
        assert!(asked(
            side("Quiz", 20, &[]),
            side("Rateabend", 20, &[]),
            true
        ));
        assert!(!asked(side("Quiz", 18, &[]), side("Party", 23, &[]), true));
        // Next door the title has to fit, and the time.
        assert!(!asked(side("Quiz", 20, &[]), side("Party", 20, &[]), false));
        assert!(asked(concert, side("Lieder am Kamin", 20, &[]), false));
        assert!(!asked(concert, side("Lieder am Kamin", 12, &[]), false));
        let mut festival = concert;
        festival.end_date = Some(at(20) + Duration::days(3));
        assert!(!asked(concert, festival, true));
        // Exhibitions: a title in another language, but the same last day.
        let run = |title, days| Side {
            end_date: Some(at(20) + Duration::days(days)),
            ..side(title, 10, &[])
        };
        assert!(asked(
            run("Recent Works", 60),
            run("Neue Arbeiten", 60),
            true
        ));
        assert!(!asked(
            run("Recent Works", 60),
            run("Neue Arbeiten", 90),
            true
        ));
    }
}
