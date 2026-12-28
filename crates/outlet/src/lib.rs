//! The seam between an index and other networks (ADR 0049). An [`Outlet`] is a module that
//! brings events into one of them, such as the Fediverse; the index decides what is told and
//! when, the outlet knows how. Outlets keep their own files and never see the index's.

use axum::http::HeaderMap;
use axum::response::Response;
use axum::Router;
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use happenings_core::EventCandidate;
use happenings_network::Venue;
use std::sync::Arc;

pub type Answer<'a, T> = BoxFuture<'a, anyhow::Result<T>>;

/// A venue as one instance reads it, under a name that never changes and never passes to
/// another venue. All networks use the same.
#[derive(Debug, Clone)]
pub struct Calendar {
    /// a-z, 0-9 and `_`, about 40 at most.
    pub handle: String,
    pub venue: Venue,
    /// Name of the instance.
    pub from: String,
    pub since: DateTime<Utc>,
    /// Page about it for people, absolute.
    pub page: String,
}

/// An event a network may know.
#[derive(Debug, Clone)]
pub struct Notice {
    /// Handle of its calendar.
    pub calendar: String,
    /// Its page on the index, absolute. Stays the same when the event changes.
    pub page: String,
    pub event: EventCandidate,
    pub venue: Venue,
    /// When this network was first told, and when something last changed.
    pub first: DateTime<Utc>,
    pub changed: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy)]
pub enum News<'a> {
    New(&'a Notice),
    Changed(&'a Notice),
    /// No longer ours to tell.
    Withdrawn {
        calendar: &'a str,
        page: &'a str,
    },
    /// The venue does not want this calendar. Its events are withdrawn already.
    Closed {
        calendar: &'a str,
    },
}

/// What the index shows an outlet: only authors who agreed to its network, only public events.
pub trait Shelf: Send + Sync {
    fn calendar<'a>(&'a self, network: &'a str, handle: &'a str) -> Answer<'a, Option<Calendar>>;

    /// What the network has been told and is still to come, soonest first.
    fn programme<'a>(
        &'a self,
        network: &'a str,
        handle: &'a str,
        limit: usize,
    ) -> Answer<'a, Vec<Notice>>;
}

/// A module for one network.
pub trait Outlet: Send + Sync {
    /// Its name in records and settings, e.g. `activitypub`. Instances agree to it by this name.
    fn network(&self) -> &'static str;

    /// Changes if and only if the network should hear of the event again.
    fn digest(&self, notice: &Notice) -> String;

    /// Does anybody there hear this calendar? If not, new events are kept but not counted.
    fn heard<'a>(&'a self, calendar: &'a str) -> Answer<'a, bool>;

    /// Takes news over for good. May hear the same news twice after a crash.
    fn tell<'a>(&'a self, news: News<'a>, now: DateTime<Utc>) -> Answer<'a, ()>;

    /// Addresses others call, at the root of the index.
    fn routes(&self, _shelf: Arc<dyn Shelf>) -> Router {
        Router::new()
    }

    /// Whether whoever asks for an event's page wants it in the form of this network.
    fn wants(&self, _headers: &HeaderMap) -> bool {
        false
    }

    /// The event for them.
    fn show(&self, _notice: &Notice) -> Option<Response> {
        None
    }

    /// Under which name people find a calendar there.
    fn address(&self, calendar: &str) -> String;

    /// Works in the background from now on, e.g. delivers.
    fn start(&self) {}
}
