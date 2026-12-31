//! What is being read right now, and what came of it. Kept in memory only: after a restart
//! the scheduler finds whatever was not finished.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long a page says what the last reading brought.
const FRESH: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Opening the website for its looks.
    Opening,
    /// Looking for a feed and for event data.
    Searching,
    /// The language model is busy with another venue.
    Queued,
    /// The language model reads. Pages and parts count from 1.
    /// The model looks at an event's poster.
    Poster,
    Model {
        page: usize,
        part: usize,
        parts: usize,
        found: usize,
    },
}

#[derive(Debug)]
enum State {
    Reading(Step, Instant),
    Done {
        found: usize,
        new: usize,
        at: Instant,
    },
}

/// By channel, or by event.
#[derive(Debug, Clone, Default)]
pub struct Progress(Arc<Mutex<HashMap<i64, State>>>);

impl Progress {
    fn all(&self) -> MutexGuard<'_, HashMap<i64, State>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `None` if somebody is reading this channel already.
    pub fn claim(&self, channel: i64) -> Option<Claim> {
        let mut all = self.all();
        if matches!(all.get(&channel), Some(State::Reading(..))) {
            return None;
        }
        all.retain(|_, s| match s {
            State::Reading(..) => true,
            State::Done { at, .. } => at.elapsed() < FRESH,
        });
        all.insert(channel, State::Reading(Step::Opening, Instant::now()));
        Some(Claim {
            progress: self.clone(),
            channel,
        })
    }

    pub fn step(&self, channel: i64) -> Option<Step> {
        match self.all().get(&channel) {
            Some(State::Reading(step, _)) => Some(*step),
            _ => None,
        }
    }

    /// Everything that is being read right now, and for how long.
    pub fn running(&self) -> Vec<(i64, Step, Duration)> {
        let all = self.all();
        let mut out: Vec<_> = all
            .iter()
            .filter_map(|(id, s)| match s {
                State::Reading(step, since) => Some((*id, *step, since.elapsed())),
                State::Done { .. } => None,
            })
            .collect();
        out.sort_by_key(|r| r.0);
        out
    }

    /// (found, new) of a reading somebody asked for a moment ago.
    pub fn result(&self, channel: i64) -> Option<(usize, usize)> {
        match self.all().get(&channel) {
            Some(State::Done { found, new, at }) if at.elapsed() < FRESH => Some((*found, *new)),
            _ => None,
        }
    }
}

/// The right to read a channel. Ends when dropped, also if reading fails.
#[derive(Debug)]
pub struct Claim {
    progress: Progress,
    channel: i64,
}

impl Claim {
    pub fn step(&self, step: Step) {
        if let Some(State::Reading(now, _)) = self.progress.all().get_mut(&self.channel) {
            *now = step;
        }
    }

    /// Ends the claim and keeps the result for the page.
    pub fn done(self, found: usize, new: usize) {
        let at = Instant::now();
        let done = State::Done { found, new, at };
        self.progress.all().insert(self.channel, done);
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut all = self.progress.all();
        if matches!(all.get(&self.channel), Some(State::Reading(..))) {
            all.remove(&self.channel);
        }
    }
}

/// What else is done in the background, one thing at a time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// The programme of a venue.
    Programme,
    /// The page of an event.
    Event,
    /// Who is that artist, at MusicBrainz and on the web?
    Artist,
    Profile,
    /// Are these two events one?
    Double,
    /// In which house is an event?
    House,
    /// Can a website be read without the model?
    Recipe,
    /// Colours and logo of a venue.
    Look,
    /// Dates on the website of an artist.
    Tour,
    /// What a person had to say before.
    Question,
    /// A job for an agent system (errands.rs).
    Errand,
}

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Programme,
        Kind::Event,
        Kind::Artist,
        Kind::Profile,
        Kind::Double,
        Kind::House,
        Kind::Recipe,
        Kind::Look,
        Kind::Tour,
        Kind::Question,
        Kind::Errand,
    ];

    /// How it is written down. Never change one.
    pub fn id(self) -> &'static str {
        match self {
            Kind::Programme => "programme",
            Kind::Event => "event",
            Kind::Artist => "artist",
            Kind::Profile => "profile",
            Kind::Double => "double",
            Kind::House => "house",
            Kind::Recipe => "recipe",
            Kind::Look => "look",
            Kind::Tour => "tour",
            Kind::Question => "question",
            Kind::Errand => "errand",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Task {
    pub kind: Kind,
    /// Whom it is about, and their page.
    pub name: String,
    pub href: String,
    pub since: Instant,
}

/// All tasks that are being worked on, by number.
#[derive(Debug, Clone, Default)]
pub struct Bench(Arc<Mutex<(u64, BTreeMap<u64, Task>)>>);

impl Bench {
    fn all(&self) -> MutexGuard<'_, (u64, BTreeMap<u64, Task>)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// It is worked on until the answer is dropped.
    #[must_use]
    pub fn begin(&self, kind: Kind, name: &str, href: String) -> AtWork {
        let mut all = self.all();
        all.0 += 1;
        let number = all.0;
        let task = Task {
            kind,
            name: name.to_owned(),
            href,
            since: Instant::now(),
        };
        all.1.insert(number, task);
        AtWork {
            bench: self.clone(),
            number,
        }
    }

    /// The oldest first.
    pub fn tasks(&self) -> Vec<Task> {
        self.all().1.values().cloned().collect()
    }
}

#[derive(Debug)]
pub struct AtWork {
    bench: Bench,
    number: u64,
}

impl Drop for AtWork {
    fn drop(&mut self) {
        self.bench.all().1.remove(&self.number);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_is_there_while_somebody_works_on_it() {
        let bench = Bench::default();
        let first = bench.begin(Kind::Artist, "Lotte Fluss", "/kuenstler/1".into());
        let second = bench.begin(Kind::Look, "Hof", "/ort/hof".into());
        assert_eq!(bench.tasks().len(), 2);
        drop(first);
        assert_eq!(bench.tasks()[0].kind, Kind::Look);
        drop(second);
        assert!(bench.tasks().is_empty());
    }

    #[test]
    fn one_reader_at_a_time() {
        let p = Progress::default();
        let claim = p.claim(1).unwrap();
        assert!(p.claim(1).is_none() && p.claim(2).is_some());
        claim.step(Step::Searching);
        assert_eq!(p.step(1), Some(Step::Searching));
        claim.done(3, 2);
        assert_eq!((p.step(1), p.result(1)), (None, Some((3, 2))));
        drop(p.claim(1).unwrap());
        assert_eq!((p.step(1), p.result(1)), (None, None));
    }
}
