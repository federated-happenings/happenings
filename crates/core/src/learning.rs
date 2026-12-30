//! What somebody's answers say about them: which kinds of evening, which music or art, which
//! places and people they say yes to.
//!
//! Nothing here is a black box. Every [`Opinion`] counts answers people gave themselves, and
//! [`crate::scoring`] turns it into a reason they can read and switch off.

use crate::{genre, Answer, SchemaType};
use std::collections::HashMap;

/// Half as much after a year: tastes change.
const HALF_LIFE_DAYS: f64 = 365.0;
/// So many answers it takes until half of what they say counts. One evening is no habit.
const DOUBT: f64 = 2.0;
/// Below this yes and no cancel each other out.
const UNDECIDED: f64 = 0.12;

/// What an opinion is about, with the name people know it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum About {
    Kind(SchemaType),
    Genre(String),
    Venue(String),
    Artist(String),
}

impl About {
    /// On how many answers it has to rest before we say something. A name is a clear thing, but
    /// a single no to a concert says nothing about concerts.
    fn least(&self) -> usize {
        match self {
            About::Artist(_) => 1,
            _ => 2,
        }
    }
}

/// An event as far as people can like it: keys as in [`crate::scoring::Reason`], and names.
#[derive(Debug, Clone, Default)]
pub struct Traits {
    pub kind: SchemaType,
    pub genres: Vec<String>,
    pub venue: Option<(String, String)>,
    pub artists: Vec<(i64, String)>,
}

impl Traits {
    /// Every trait with its key and how much of the answer it was about: among ten names on a
    /// bill, hardly anybody meant each one.
    pub fn all(&self) -> Vec<(String, About, f64)> {
        let mut all: Vec<(String, About, f64)> = Vec::new();
        let mut add = |(key, about): (String, About), part: f64| {
            // "Hip-Hop" and "Hip Hop" on one page are one.
            if !all.iter().any(|(k, ..)| *k == key) {
                all.push((key, about, part));
            }
        };
        // "Event" is what we call it when we do not know.
        if self.kind != SchemaType::Event {
            add(of_kind(self.kind), 1.0);
        }
        for g in &self.genres {
            add(of_genre(g), 1.0);
        }
        // A yes to techno is half a yes to electronic music.
        for up in self.genres.iter().flat_map(|g| genre::above(g)) {
            add(of_genre(up), 0.5);
        }
        if let Some((id, name)) = &self.venue {
            all.push((format!("at:{id}"), About::Venue(name.clone()), 1.0));
        }
        let part = 1.0 / self.artists.len().max(1) as f64;
        for (id, name) in &self.artists {
            all.push((format!("act:{id}"), About::Artist(name.clone()), part));
        }
        all
    }
}

fn of_kind(kind: SchemaType) -> (String, About) {
    (format!("kind:{}", kind.as_str()), About::Kind(kind))
}

fn of_genre(name: &str) -> (String, About) {
    if let Some(kind) = genre::kind(name) {
        return of_kind(kind);
    }
    let known = genre::known(name).unwrap_or(name);
    let key = format!("genre:{}", genre::key(name));
    (key, About::Genre(known.to_owned()))
}

/// One answer somebody gave.
#[derive(Debug, Clone)]
pub struct Given {
    pub event: i64,
    pub answer: Answer,
    /// How it was, if they went and said so.
    pub liked: Option<bool>,
    pub days_ago: f64,
    pub to: Traits,
}

/// From -1 to 1, and how much that counts. Yes and no are strong, maybe is weak, silence says
/// nothing (ADR 0009). An evening they liked is worth two they only looked forward to, and one
/// they did not like is no yes any more (ADR 0064).
pub(crate) fn value(answer: Answer, liked: Option<bool>) -> Option<(f64, f64)> {
    match (answer, liked) {
        (Answer::Open, _) => None,
        (_, Some(true)) => Some((1.0, 2.0)),
        (_, Some(false)) | (Answer::No, None) => Some((-1.0, 1.0)),
        (Answer::Yes, None) => Some((1.0, 1.0)),
        (Answer::Maybe, None) => Some((0.3, 1.0)),
    }
}

/// How much an answer of that age still counts, 1 for one of today.
pub(crate) fn fades(days_ago: f64) -> f64 {
    0.5_f64.powf(days_ago.max(0.0) / HALF_LIFE_DAYS)
}

/// All answers about one thing.
#[derive(Debug, Clone, PartialEq)]
pub struct Opinion {
    pub about: About,
    pub yes: usize,
    pub no: usize,
    /// They were there and liked it. These are not in `yes`.
    pub good: usize,
    /// They were there and did not.
    pub bad: usize,
    /// Together with every maybe.
    pub of: usize,
    sum: f64,
    weight: f64,
}

impl Opinion {
    /// From -1, always no, to 1, always yes. Few answers stay close to 0.
    pub fn lean(&self) -> f64 {
        self.sum / (self.weight + DOUBT)
    }

    /// Where an answer is counted. `None`: a maybe.
    fn counter(&mut self, g: &Given) -> Option<&mut usize> {
        match (g.liked, g.answer) {
            (Some(true), _) => Some(&mut self.good),
            (Some(false), _) => Some(&mut self.bad),
            (None, Answer::Yes) => Some(&mut self.yes),
            (None, Answer::No) => Some(&mut self.no),
            _ => None,
        }
    }

    /// Is there anything to say?
    fn clear(&self) -> bool {
        self.of >= self.about.least() && self.lean().abs() >= UNDECIDED
    }
}

#[derive(Debug, Clone, Default)]
pub struct Learned {
    opinions: HashMap<String, Opinion>,
    given: HashMap<i64, Given>,
}

impl Learned {
    pub fn from(answers: impl IntoIterator<Item = Given>) -> Learned {
        let mut l = Learned::default();
        for g in answers {
            for (key, about, part) in g.to.all() {
                let o = l.opinions.entry(key).or_insert(Opinion {
                    about,
                    yes: 0,
                    no: 0,
                    good: 0,
                    bad: 0,
                    of: 0,
                    sum: 0.0,
                    weight: 0.0,
                });
                count(o, &g, part);
            }
            l.given.insert(g.event, g);
        }
        l
    }

    /// Nothing about genres means nobody has to find out those of an event.
    pub fn knows_genres(&self) -> bool {
        self.opinions.keys().any(|k| k.starts_with("genre:"))
    }

    /// What the answers to *other* events say about this one. Without that, an event would hang
    /// higher because somebody said yes to it.
    pub fn about(&self, event: i64, to: &Traits) -> Vec<(String, Opinion)> {
        let own = self.given.get(&event).map(|g| (g, g.to.all()));
        let found = to.all().into_iter().filter_map(|(key, about, _)| {
            let mut o = self.opinions.get(&key)?.clone();
            if let Some((g, traits)) = &own {
                if let Some((.., part)) = traits.iter().find(|t| t.0 == key) {
                    discount(&mut o, g, *part);
                }
            }
            // As this event calls it.
            o.about = about;
            o.clear().then_some((key, o))
        });
        found.collect()
    }

    /// Everything the answers say, the clearest first.
    pub fn all(&self) -> Vec<(&str, &Opinion)> {
        let clear = self.opinions.iter().filter(|(_, o)| o.clear());
        let mut all: Vec<_> = clear.map(|(k, o)| (k.as_str(), o)).collect();
        all.sort_by(|a, b| {
            let by = b.1.lean().abs().total_cmp(&a.1.lean().abs());
            by.then(a.0.cmp(b.0))
        });
        all
    }
}

/// `part`: how much of the answer was about this. Its age makes it count less.
fn weight(g: &Given, part: f64) -> f64 {
    part * fades(g.days_ago)
}

fn count(o: &mut Opinion, g: &Given, part: f64) {
    let Some((value, much)) = value(g.answer, g.liked) else {
        return;
    };
    let weight = weight(g, part) * much;
    o.sum += value * weight;
    o.weight += weight;
    o.of += 1;
    if let Some(n) = o.counter(g) {
        *n += 1;
    }
}

/// Takes back what [`count`] did.
fn discount(o: &mut Opinion, g: &Given, part: f64) {
    let Some((value, much)) = value(g.answer, g.liked) else {
        return;
    };
    let weight = weight(g, part) * much;
    o.sum -= value * weight;
    o.weight -= weight;
    o.of -= 1;
    if let Some(n) = o.counter(g) {
        *n -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn night(genres: &[&str], artists: &[i64]) -> Traits {
        Traits {
            kind: SchemaType::MusicEvent,
            genres: genres.iter().map(|g| g.to_string()).collect(),
            venue: Some(("hof-12".into(), "Hof 12".into())),
            artists: artists.iter().map(|a| (*a, format!("Nr. {a}"))).collect(),
        }
    }

    fn given(event: i64, answer: Answer, days_ago: f64, to: Traits) -> Given {
        Given {
            event,
            answer,
            liked: None,
            days_ago,
            to,
        }
    }

    fn lean(l: &Learned, to: &Traits, key: &str) -> f64 {
        let all = l.about(99, to);
        all.iter().find(|a| a.0 == key).map_or(0.0, |a| a.1.lean())
    }

    #[test]
    fn genres_are_told_apart_within_one_kind() {
        let l = Learned::from([
            given(1, Answer::Yes, 1.0, night(&["Techno"], &[])),
            given(2, Answer::Yes, 1.0, night(&["techno"], &[])),
            given(3, Answer::No, 1.0, night(&["Schlager"], &[])),
            given(4, Answer::No, 1.0, night(&["Schlager"], &[])),
        ]);
        let techno = night(&["Techno"], &[]);
        assert!(lean(&l, &techno, "genre:techno") > 0.4);
        assert!(lean(&l, &night(&["Schlager"], &[]), "genre:schlager") < -0.4);
        // Yes and no to concerts cancel each other out.
        assert_eq!(lean(&l, &techno, "kind:MusicEvent"), 0.0);
    }

    #[test]
    fn techno_speaks_for_electronic_music_but_less() {
        let l = Learned::from([
            given(1, Answer::Yes, 0.0, night(&["Techno"], &[])),
            given(2, Answer::Yes, 0.0, night(&["Dub Techno"], &[])),
            given(3, Answer::Yes, 0.0, night(&["techno"], &[])),
        ]);
        let ambient = lean(&l, &night(&["Ambient"], &[]), "genre:elektronisch");
        let techno = lean(&l, &night(&["Techno"], &[]), "genre:techno");
        assert!(ambient > 0.0 && ambient < techno);
        assert_eq!(lean(&l, &night(&["Jazz"], &[]), "genre:elektronisch"), 0.0);
    }

    #[test]
    fn a_genre_that_is_a_kind_of_evening_is_no_second_thing() {
        let on = |kind, genres: &[&str]| Traits {
            kind,
            ..night(genres, &[])
        };
        let l = Learned::from([
            given(
                1,
                Answer::Yes,
                0.0,
                on(SchemaType::ComedyEvent, &["Comedy"]),
            ),
            given(2, Answer::Yes, 0.0, on(SchemaType::ComedyEvent, &[])),
            given(
                3,
                Answer::Yes,
                0.0,
                on(SchemaType::TheaterEvent, &["Stand-up"]),
            ),
        ]);
        let of = |about: &About| *about == About::Kind(SchemaType::ComedyEvent);
        let all = l.all();
        let comedy: Vec<_> = all.iter().filter(|(_, o)| of(&o.about)).collect();
        assert_eq!((comedy.len(), comedy[0].1.of), (1, 3));
        assert!(!all.iter().any(|(k, _)| k.starts_with("genre:")));
    }

    #[test]
    fn one_answer_is_no_habit_but_a_name_is_a_name() {
        let l = Learned::from([given(1, Answer::Yes, 0.0, night(&["Jazz"], &[7]))]);
        let about = l.about(99, &night(&["Jazz"], &[7]));
        assert_eq!(about.len(), 1);
        assert_eq!(about[0].1.about, About::Artist("Nr. 7".into()));
    }

    #[test]
    fn an_event_does_not_speak_for_itself() {
        let jazz = night(&["Jazz"], &[7]);
        let l = Learned::from([
            given(1, Answer::Yes, 0.0, jazz.clone()),
            given(2, Answer::Yes, 0.0, night(&["Jazz"], &[8])),
        ]);
        assert!(l.about(1, &jazz).is_empty());
        assert!(!l.about(99, &jazz).is_empty());
    }

    #[test]
    fn maybe_is_weak_and_old_answers_fade() {
        let twice = |answer, days| {
            let all = [1, 2].map(|i| given(i, answer, days, night(&["Jazz"], &[])));
            lean(&Learned::from(all), &night(&["Jazz"], &[]), "genre:jazz")
        };
        assert!(twice(Answer::Maybe, 0.0) > 0.0);
        assert!(twice(Answer::Maybe, 0.0) < twice(Answer::Yes, 0.0) / 2.0);
        assert!(twice(Answer::Yes, 700.0) < twice(Answer::Yes, 0.0) / 1.5);
        assert!(twice(Answer::No, 0.0) == -twice(Answer::Yes, 0.0));
    }

    #[test]
    fn how_it_was_says_more_than_going_there() {
        let twice = |liked| {
            let all = [1, 2].map(|i| Given {
                liked,
                ..given(i, Answer::Yes, 0.0, night(&["Jazz"], &[]))
            });
            Learned::from(all)
        };
        let jazz = night(&["Jazz"], &[]);
        let of = |l: &Learned| lean(l, &jazz, "genre:jazz");
        assert!(of(&twice(Some(true))) > of(&twice(None)));
        assert_eq!(of(&twice(Some(false))), -of(&twice(None)));
        let l = twice(Some(true));
        let o = l.all()[0].1;
        assert_eq!((o.yes, o.good, o.bad, o.of), (0, 2, 0, 2));
        // What is left without one of them is one evening, which is no habit.
        assert!(l.about(1, &jazz).is_empty());
    }

    #[test]
    fn a_no_to_a_long_bill_hardly_means_each_of_them() {
        let many: Vec<i64> = (1..=10).collect();
        let l = Learned::from([given(1, Answer::No, 0.0, night(&[], &many))]);
        assert!(l.about(99, &night(&[], &[3])).is_empty());
        let l = Learned::from([given(1, Answer::No, 0.0, night(&[], &[3]))]);
        assert_eq!(l.about(99, &night(&[], &[3])).len(), 1);
    }
}
