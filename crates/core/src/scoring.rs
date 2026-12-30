//! Explainable scoring: how well does an event fit a person?
//!
//! Every point comes from a [`Reason`] the person can read and turn up or down. There is no
//! hidden number.

use crate::genre;
use crate::learning::{About, Opinion};
use crate::similar::Echo;
use std::collections::HashMap;

/// Why an event hangs where it hangs. The user interface turns this into a sentence.
#[derive(Debug, Clone, PartialEq)]
pub enum Cause {
    FollowsArtist(String),
    FollowsVenue(String),
    /// An evening that comes again and again.
    FollowsSeries(String),
    /// Saw them on stage before.
    SawArtist(String),
    /// A friend goes there and lets them know.
    FriendGoes(String),
    /// Among those they listen to most.
    Hears(String),
    /// What earlier answers say about something this event has.
    Answers(Opinion),
    /// What answers to events with a similar text say.
    Similar(Echo),
    /// An exhibition at this venue was good.
    LikedHere(String),
    /// Minutes on foot.
    Near(i64),
    /// Outside the radius, shown because of the artist.
    Far,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reason {
    /// Stable key for the person's own weighting, e.g. `venue:hof-12`.
    pub key: String,
    pub points: f64,
    pub cause: Cause,
}

/// Everything known about one event and one person. Pure data, so it is easy to test.
#[derive(Debug, Clone, Default)]
pub struct Signals {
    pub venue: Option<(String, String)>,
    pub follows_venue: bool,
    /// Exhibitions the person liked at this venue, minus those they did not.
    pub liked_here: i64,
    /// Organisers the person follows, by the id and name of their entry among the venues.
    pub organisers_followed: Vec<(String, String)>,
    pub artists_followed: Vec<(i64, String)>,
    /// The series it belongs to, if the person follows it.
    pub series_followed: Option<(i64, String)>,
    /// Seen on stage, but not followed.
    pub artists_seen: Vec<(i64, String)>,
    /// Whom they listen to, but do not follow, and how much: 1 is the most.
    pub artists_heard: Vec<(i64, String, f64)>,
    /// What earlier answers say, with the keys of [`crate::learning::Learned::about`].
    pub answers: Vec<(String, Opinion)>,
    /// What they answered to events with a similar text.
    pub similar: Option<Echo>,
    /// Friends who go there.
    pub friends: Vec<(i64, String)>,
    pub km: Option<f64>,
    pub radius_km: f64,
}

/// Key of the reason that rests on similar texts. There is one for all of them.
pub const SIMILAR: &str = "similar";

/// How much a person wants a reason to count: 0 not at all, 1 normal, 2 double.
pub type Weights = HashMap<String, f64>;

pub fn reasons(s: &Signals, weights: &Weights) -> Vec<Reason> {
    let mut out = Vec::new();
    let mut add = |key: String, points: f64, cause: Cause| {
        let w = weights.get(&key).copied().unwrap_or(1.0);
        out.push(Reason {
            points: points * w,
            key,
            cause,
        });
    };
    for (id, name) in &s.artists_followed {
        add(
            format!("artist:{id}"),
            42.0,
            Cause::FollowsArtist(name.clone()),
        );
    }
    // At a festival people see many. One of them says something, ten do not say ten times more.
    for (id, name) in s.artists_seen.iter().take(2) {
        add(format!("saw:{id}"), 12.0, Cause::SawArtist(name.clone()));
    }
    let mut heard: Vec<_> = s.artists_heard.iter().collect();
    heard.sort_by(|a, b| b.2.total_cmp(&a.2));
    for (id, name, much) in heard.into_iter().take(2) {
        // Never as much as a heart, which somebody gave on purpose.
        add(
            format!("hears:{id}"),
            12.0 + 18.0 * much,
            Cause::Hears(name.clone()),
        );
    }
    // The first friend is a reason to go, the tenth hardly another one.
    for ((id, name), points) in s.friends.iter().zip([18.0, 9.0, 6.0]) {
        add(
            format!("friend:{id}"),
            points,
            Cause::FriendGoes(name.clone()),
        );
    }
    if let (true, Some((id, name))) = (s.follows_venue, &s.venue) {
        add(
            format!("venue:{id}"),
            24.0,
            Cause::FollowsVenue(name.clone()),
        );
    }
    if let (1.., Some((id, name))) = (s.liked_here, &s.venue) {
        add(
            format!("liked:{id}"),
            6.0 * s.liked_here.min(3) as f64,
            Cause::LikedHere(name.clone()),
        );
    }
    for (id, name) in &s.organisers_followed {
        add(
            format!("venue:{id}"),
            24.0,
            Cause::FollowsVenue(name.clone()),
        );
    }
    if let Some((id, name)) = &s.series_followed {
        // Chosen among all evenings of a venue, so it says more than following the venue.
        add(
            format!("series:{id}"),
            34.0,
            Cause::FollowsSeries(name.clone()),
        );
    }
    let mut answers: Vec<_> = s.answers.iter().collect();
    answers.sort_by(|a, b| b.1.lean().abs().total_cmp(&a.1.lean().abs()));
    let (mut genres, mut artists): (Vec<&str>, _) = (Vec::new(), 0);
    for (key, opinion) in answers {
        // A page with five genres, or a bill with ten names, says the same thing many times.
        let most = match opinion.about {
            About::Kind(_) => 20.0,
            About::Venue(_) => 14.0,
            About::Genre(ref name) => {
                // Techno and electronic music are one reason, not two.
                let akin = |g: &&str| genre::within(g, name) || genre::within(name, g);
                if genres.len() == 2 || genres.iter().any(akin) {
                    continue;
                }
                genres.push(name);
                16.0
            }
            About::Artist(_) => {
                artists += 1;
                if artists > 2 {
                    continue;
                }
                18.0
            }
        };
        add(
            key.clone(),
            most * opinion.lean(),
            Cause::Answers(opinion.clone()),
        );
    }
    if let Some(echo) = &s.similar {
        // Partly the same as kind and genre say, so it never decides alone.
        let points = 20.0 * echo.lean;
        add(SIMILAR.into(), points, Cause::Similar(echo.clone()));
    }
    match s.km {
        Some(km) if km < 1.0 => {
            add(
                "near".into(),
                8.0,
                Cause::Near(crate::geo::walking_minutes(km)),
            );
        }
        Some(km) if km > s.radius_km => out.push(Reason {
            key: "far".into(),
            points: -6.0,
            cause: Cause::Far,
        }),
        _ => {}
    }
    out.sort_by(|a, b| b.points.total_cmp(&a.points));
    out
}

pub fn score(reasons: &[Reason]) -> f64 {
    reasons.iter().map(|r| r.points).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learning::{Given, Learned, Traits};
    use crate::{Answer, SchemaType};

    /// What so many answers to concerts say about the next one.
    fn answered(answer: Answer, times: i64, genres: &[&str]) -> Vec<(String, Opinion)> {
        let to = Traits {
            kind: SchemaType::MusicEvent,
            genres: genres.iter().map(|g| g.to_string()).collect(),
            ..Traits::default()
        };
        let given = (0..times).map(|event| Given {
            event,
            answer,
            liked: None,
            days_ago: 0.0,
            to: to.clone(),
        });
        Learned::from(given).about(-1, &to)
    }

    fn signals() -> Signals {
        Signals {
            venue: Some(("hof-12".into(), "Hof 12".into())),
            follows_venue: true,
            answers: answered(Answer::Yes, 3, &[]),
            km: Some(0.4),
            radius_km: 5.0,
            ..Signals::default()
        }
    }

    #[test]
    fn strongest_reason_comes_first() {
        let r = reasons(&signals(), &Weights::new());
        assert_eq!(r[0].cause, Cause::FollowsVenue("Hof 12".into()));
        assert_eq!(r.len(), 3);
    }

    #[test]
    fn a_person_can_switch_a_reason_off() {
        let w = Weights::from([("venue:hof-12".to_string(), 0.0)]);
        assert!(score(&reasons(&signals(), &w)) < score(&reasons(&signals(), &Weights::new())));
    }

    #[test]
    fn a_crowd_of_friends_does_not_drown_everything() {
        let friends = |n: i64| {
            let s = Signals {
                friends: (0..n).map(|id| (id, "Ada".into())).collect(),
                ..Signals::default()
            };
            score(&reasons(&s, &Weights::new()))
        };
        assert!(friends(1) > 0.0 && friends(1) < friends(2));
        assert_eq!(friends(3), friends(30));
    }

    #[test]
    fn many_no_answers_push_a_kind_down() {
        let points = |times| {
            let s = Signals {
                answers: answered(Answer::No, times, &[]),
                ..Signals::default()
            };
            score(&reasons(&s, &Weights::new()))
        };
        assert!(points(9) < points(3) && points(3) < -10.0);
        assert!(points(500) > -20.0);
    }

    #[test]
    fn a_page_with_many_genres_does_not_count_many_times() {
        let s = Signals {
            answers: answered(Answer::Yes, 5, &["Techno", "Jazz", "Dub", "Folk"]),
            ..Signals::default()
        };
        assert_eq!(reasons(&s, &Weights::new()).len(), 3);
        let s = Signals {
            answers: answered(Answer::Yes, 5, &["Techno", "Dub Techno"]),
            ..Signals::default()
        };
        assert_eq!(reasons(&s, &Weights::new()).len(), 2);
    }
}
