//! Explainable scoring: how well does an event fit a person?
//!
//! Every point comes from a [`Reason`] the person can read and turn up or down. There is no
//! hidden number. Later signals (music taste, friends, embeddings) are further reasons.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Why an event hangs where it hangs. The user interface turns this into a sentence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Cause {
    FollowsArtist(String),
    FollowsVenue(String),
    /// Saw them on stage before.
    SawArtist(String),
    /// Net number of yes answers to this kind of event.
    LikesKind(i64),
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
    /// Seen on stage, but not followed.
    pub artists_seen: Vec<(i64, String)>,
    pub kind: String,
    pub kind_balance: i64,
    pub km: Option<f64>,
    pub radius_km: f64,
}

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
    if s.kind_balance != 0 {
        let points = 5.0 * (s.kind_balance as f64).clamp(-4.0, 4.0);
        add(
            format!("kind:{}", s.kind),
            points,
            Cause::LikesKind(s.kind_balance),
        );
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

    fn signals() -> Signals {
        Signals {
            venue: Some(("hof-12".into(), "Hof 12".into())),
            follows_venue: true,
            kind: "MusicEvent".into(),
            kind_balance: 3,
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
    fn many_no_answers_push_a_kind_down() {
        let s = Signals {
            kind_balance: -9,
            ..signals()
        };
        assert!(reasons(&s, &Weights::new())
            .iter()
            .any(|r| r.points == -20.0));
    }
}
