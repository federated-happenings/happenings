//! Which events are alike, by the vectors a language model made of their texts (ADR 0046).
//!
//! Every model has its own idea of near: with some, any two events are 0.8 alike. So nothing here
//! rests on a fixed number. What all have in common is taken away first, and two are alike if
//! they are much closer than pairs usually are.

use crate::learning::{fades, value};
use crate::Answer;

/// Fewer say nothing about what is usual.
pub const LEAST: usize = 30;
/// How far above the usual, in standard deviations, two texts have to be. About one pair in a
/// hundred is.
const NEAR: f64 = 2.5;
/// From here on they count in full.
const CLOSE: f64 = 4.0;
/// How many of the closest count, so that one theme of a town does not drown the rest.
const MOST: usize = 24;
/// Venues with fewer different texts have no programme to speak of.
const PROGRAMME: usize = 3;
/// Fewer venues say nothing about what is usual among them.
pub const LEAST_VENUES: usize = 8;
/// As [`NEAR`] and [`CLOSE`], for whole programmes. There are far fewer of them, so the few that
/// stand out do so less.
const VENUE_NEAR: f64 = 1.5;
const VENUE_CLOSE: f64 = 3.0;
/// So many answers it takes until half of what they say counts.
const DOUBT: f64 = 1.0;
/// Below this yes and no cancel each other out.
const UNDECIDED: f64 = 0.12;

/// For each vector the numbers of those alike, the closest first, and how much they count:
/// above 0, and 1 is the most. `vectors` are [`centered`].
pub fn alike(vectors: &[Vec<f32>]) -> Vec<Vec<(usize, f64)>> {
    match vectors.len() < LEAST {
        true => vec![Vec::new(); vectors.len()],
        false => stand_out(vectors, NEAR, CLOSE),
    }
}

/// The same for venues. `programmes` are the numbers of the texts of each. What counts is what a
/// programme is like on the whole, so one evening in common is not enough.
pub fn programmes_alike(vectors: &[Vec<f32>], programmes: &[Vec<usize>]) -> Vec<Vec<(usize, f64)>> {
    let mut found = vec![Vec::new(); programmes.len()];
    let known: Vec<usize> = (0..programmes.len())
        .filter(|p| programmes[*p].len() >= PROGRAMME)
        .collect();
    if vectors.len() < LEAST || known.len() < LEAST_VENUES {
        return found;
    }
    let middle = |p: &usize| {
        let mut sum = vec![0.0; vectors[0].len()];
        for text in &programmes[*p] {
            sum.iter_mut()
                .zip(&vectors[*text])
                .for_each(|(s, x)| *s += x);
        }
        unit(&mut sum);
        sum
    };
    let middles: Vec<Vec<f32>> = known.iter().map(middle).collect();
    for (at, near) in stand_out(&middles, VENUE_NEAR, VENUE_CLOSE)
        .into_iter()
        .enumerate()
    {
        found[known[at]] = near.into_iter().map(|(b, much)| (known[b], much)).collect();
    }
    found
}

/// Who is closer to whom than pairs usually are, by so many standard deviations.
fn stand_out(vectors: &[Vec<f32>], near: f64, close_by: f64) -> Vec<Vec<(usize, f64)>> {
    let n = vectors.len();
    let mut found = vec![Vec::new(); n];
    let pairs = || (0..n).flat_map(|a| (a + 1..n).map(move |b| (a, b)));
    let close: Vec<f32> = pairs()
        .map(|(a, b)| dot(&vectors[a], &vectors[b]))
        .collect();
    let count = close.len() as f64;
    let mean = close.iter().map(|c| f64::from(*c)).sum::<f64>() / count;
    let spread = close
        .iter()
        .map(|c| (f64::from(*c) - mean).powi(2))
        .sum::<f64>();
    let deviation = (spread / count).sqrt();
    if deviation < 1e-6 {
        return found;
    }
    for ((a, b), c) in pairs().zip(&close) {
        let above = (f64::from(*c) - mean) / deviation;
        // Pointing away from each other is not alike, however far apart all others are.
        if above >= near && *c > 0.0 {
            // Barely alike is half, not nothing.
            let much = 0.5 + 0.5 * ((above - near) / (close_by - near)).min(1.0);
            found[a].push((b, much));
            found[b].push((a, much));
        }
    }
    for near in &mut found {
        near.sort_by(|a, b| b.1.total_cmp(&a.1));
        near.truncate(MOST);
    }
    found
}

/// Takes away what all have in common, and gives each the length 1. All need the same length.
pub fn centered(mut vectors: Vec<Vec<f32>>) -> Vec<Vec<f32>> {
    if vectors.is_empty() {
        return vectors;
    }
    for v in vectors.iter_mut() {
        unit(v);
    }
    let mut mean = vec![0.0; vectors[0].len()];
    for v in vectors.iter() {
        for (m, x) in mean.iter_mut().zip(v) {
            *m += x / vectors.len() as f32;
        }
    }
    for v in vectors.iter_mut() {
        for (x, m) in v.iter_mut().zip(&mean) {
            *x -= m;
        }
        unit(v);
    }
    vectors
}

fn unit(v: &mut [f32]) {
    let length = dot(v, v).sqrt();
    if length > 1e-9 {
        v.iter_mut().for_each(|x| *x /= length);
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    // Eight sums side by side let the compiler use the wide registers. There are millions of these.
    let mut sums = [0.0; 8];
    for (a, b) in a.chunks(8).zip(b.chunks(8)) {
        for ((sum, x), y) in sums.iter_mut().zip(a).zip(b) {
            *sum += x * y;
        }
    }
    sums.iter().sum()
}

/// An answer to an event that is alike.
#[derive(Debug, Clone, PartialEq)]
pub struct Like {
    pub title: String,
    pub answer: Answer,
    /// How it was, if they went and said so.
    pub liked: Option<bool>,
    pub days_ago: f64,
    /// From [`alike`], 1 for the same text.
    pub much: f64,
}

/// What the answers to similar events say together.
#[derive(Debug, Clone, PartialEq)]
pub struct Echo {
    /// The one that says it best, for people to read.
    pub title: String,
    pub answer: Answer,
    pub liked: Option<bool>,
    /// From -1, always no, to 1, always yes.
    pub lean: f64,
}

pub fn echo(likes: impl IntoIterator<Item = Like>) -> Option<Echo> {
    let (mut sum, mut all) = (0.0, 0.0);
    let mut said = Vec::new();
    for l in likes {
        let Some((value, times)) = value(l.answer, l.liked) else {
            continue;
        };
        let weight = l.much * times * fades(l.days_ago);
        sum += value * weight;
        all += weight;
        said.push((value * weight, l));
    }
    let lean = sum / (all + DOUBT);
    if lean.abs() < UNDECIDED {
        return None;
    }
    let best = said
        .into_iter()
        .max_by(|a, b| (a.0 * lean.signum()).total_cmp(&(b.0 * lean.signum())))?;
    Some(Echo {
        title: best.1.title,
        answer: best.1.answer,
        liked: best.1.liked,
        lean,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten themes with four texts each. All lean the same way, as with real models.
    fn town() -> Vec<Vec<f32>> {
        let text = |n: usize| {
            let mut v = vec![0.05; 24];
            v[0] = 3.0;
            v[1 + n / 4] = 1.0;
            v[11 + n % 13] += 0.3;
            v
        };
        (0..40).map(text).collect()
    }

    fn like(title: &str, answer: Answer, much: f64) -> Like {
        Like {
            title: title.into(),
            answer,
            liked: None,
            days_ago: 0.0,
            much,
        }
    }

    #[test]
    fn those_of_one_theme_find_each_other() {
        let found = alike(&centered(town()));
        for (n, near) in found.iter().enumerate() {
            let mut theirs: Vec<_> = near.iter().map(|x| x.0).collect();
            theirs.sort();
            let theme: Vec<_> = (n / 4 * 4..n / 4 * 4 + 4).filter(|m| *m != n).collect();
            assert_eq!(theirs, theme);
            assert!(near.iter().all(|x| x.1 >= 0.5 && x.1 <= 1.0));
        }
    }

    #[test]
    fn too_few_or_all_the_same_say_nothing() {
        let alike = |v| alike(&centered(v));
        let few = town().into_iter().take(LEAST - 1).collect();
        assert!(alike(few).iter().all(Vec::is_empty));
        assert!(alike(vec![vec![1.0, 2.0]; 40]).iter().all(Vec::is_empty));
        assert!(alike(vec![vec![0.0, 0.0]; 40]).iter().all(Vec::is_empty));
        assert!(alike(Vec::new()).is_empty());
    }

    #[test]
    fn venues_are_alike_by_their_whole_programme() {
        // Two venues share each theme; the last two show a bit of everything.
        let mut programmes: Vec<Vec<usize>> = (0..10)
            .flat_map(|theme| {
                [
                    vec![theme * 4, theme * 4 + 1],
                    vec![theme * 4 + 2, theme * 4 + 3],
                ]
            })
            .map(|two| [two.clone(), vec![two[0] / 4 * 4]].concat())
            .collect();
        programmes.push((0..40).step_by(4).collect());
        programmes.push(vec![0, 1]);
        let found = programmes_alike(&centered(town()), &programmes);
        for (n, near) in found.iter().take(20).enumerate() {
            let theirs: Vec<_> = near.iter().map(|x| x.0).collect();
            assert_eq!(theirs, [n ^ 1], "{n}");
        }
        assert!(found[20].is_empty() && found[21].is_empty());
        // A handful of venues has no usual.
        let few = programmes_alike(&centered(town()), &programmes[..LEAST_VENUES - 1]);
        assert!(few.iter().all(Vec::is_empty));
    }

    #[test]
    fn answers_add_up_and_the_closest_is_named() {
        let one = echo([like("A", Answer::Yes, 0.6)]).unwrap();
        let two = echo([like("A", Answer::Yes, 0.6), like("B", Answer::Yes, 0.9)]).unwrap();
        assert!(two.lean > one.lean && one.lean > 0.2);
        assert_eq!(two.title, "B");
        let no = echo([
            like("A", Answer::Yes, 0.5),
            like("B", Answer::No, 0.7),
            like("C", Answer::No, 1.0),
        ]);
        let no = no.unwrap();
        assert!(no.lean < 0.0 && no.title == "C" && no.answer == Answer::No);
        assert_eq!(
            echo([like("A", Answer::Yes, 0.8), like("B", Answer::No, 0.8)]),
            None
        );
        assert_eq!(echo([like("A", Answer::Open, 1.0)]), None);
    }
}
