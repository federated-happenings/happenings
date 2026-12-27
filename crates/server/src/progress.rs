//! What is being read right now, and what came of it. Kept in memory only: after a restart
//! the scheduler finds whatever was not finished.

use std::collections::HashMap;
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
    Reading(Step),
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
        if matches!(all.get(&channel), Some(State::Reading(_))) {
            return None;
        }
        all.retain(|_, s| match s {
            State::Reading(_) => true,
            State::Done { at, .. } => at.elapsed() < FRESH,
        });
        all.insert(channel, State::Reading(Step::Opening));
        Some(Claim {
            progress: self.clone(),
            channel,
        })
    }

    pub fn step(&self, channel: i64) -> Option<Step> {
        match self.all().get(&channel) {
            Some(State::Reading(step)) => Some(*step),
            _ => None,
        }
    }

    /// Everything that is being read right now.
    pub fn running(&self) -> Vec<(i64, Step)> {
        let all = self.all();
        let mut out: Vec<_> = all
            .iter()
            .filter_map(|(id, s)| match s {
                State::Reading(step) => Some((*id, *step)),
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
        self.progress
            .all()
            .insert(self.channel, State::Reading(step));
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
        if matches!(all.get(&self.channel), Some(State::Reading(_))) {
            all.remove(&self.channel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
