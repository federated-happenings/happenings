//! Core of Happenings: data model, matching, scoring and the few design rules that need arithmetic.
//!
//! Everything in here is pure: no database, no network, no clock. Sources and agents produce
//! [`EventCandidate`]s; only the matching stage turns them into stored events (ADR 0007).

pub mod address;
pub mod affinity;
pub mod billing;
pub mod choice;
pub mod classify;
pub mod fit;
pub mod genre;
pub mod geo;
pub mod hours;
pub mod houses;
pub mod kin;
pub mod learning;
pub mod look;
pub mod matching;
mod model;
pub mod motif;
pub mod quiet;
pub mod repeats;
pub mod scoring;
pub mod similar;
pub mod weekend;

pub use model::*;
