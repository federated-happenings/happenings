//! Counts wrong keys at the door, so that nobody can try them by the thousand (ADR 0059).

use crate::reader::is_private;
use crate::App;
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::HeaderMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Wrong keys from one place, and how long they count.
const FROM_ONE: usize = 10;
const FOR_ONE: Duration = Duration::from_secs(15 * 60);
/// Wrong keys from everywhere, for those who have many addresses.
const FROM_ALL: usize = 500;
const FOR_ALL: Duration = Duration::from_secs(3600);
/// A shorter key may be a word somebody made up.
const SHORT: usize = 16;

#[derive(Debug, PartialEq, Eq)]
pub enum Knock {
    Right,
    Wrong,
    /// Too many wrong ones. This one was not even looked at.
    Wait,
}

/// The wrong keys of the last hour: when and where from. A restart forgets them.
#[derive(Default)]
pub struct Door(Mutex<Vec<(Instant, String)>>);

impl Door {
    /// Looks at one key. Many at the same moment are counted one after the other.
    pub fn knock(&self, from: &str, right: impl FnOnce() -> bool) -> Knock {
        let mut wrong = self.0.lock().unwrap_or_else(|e| e.into_inner());
        wrong.retain(|(when, _)| when.elapsed() < FOR_ALL);
        let here = wrong
            .iter()
            .filter(|(when, who)| who == from && when.elapsed() < FOR_ONE)
            .count();
        if here >= FROM_ONE || wrong.len() >= FROM_ALL {
            return Knock::Wait;
        }
        if right() {
            wrong.retain(|(_, who)| who != from);
            return Knock::Right;
        }
        wrong.push((Instant::now(), from.to_owned()));
        Knock::Wrong
    }
}

/// Is this key so short that somebody might guess it?
pub fn is_short(key: &str) -> bool {
    key.chars().count() < SHORT
}

/// Where a request comes from, for counting only.
pub struct Origin(pub String);

impl FromRequestParts<App> for Origin {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &App) -> Result<Self, Self::Rejection> {
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>();
        Ok(Origin(origin(peer.map(|p| p.0.ip()), &parts.headers)))
    }
}

/// A proxy in front of us is on this machine or in this network, and the last address it names
/// is the one that called it. Anybody else could write there what they like.
fn origin(peer: Option<IpAddr>, headers: &HeaderMap) -> String {
    let named = || {
        let last = headers.get_all("x-forwarded-for").iter().next_back()?;
        last.to_str().ok()?.rsplit(',').next()?.trim().parse().ok()
    };
    let ip = match peer {
        Some(p) if is_private(p) => named().unwrap_or(p),
        Some(p) => p,
        None => return "unknown".into(),
    };
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.to_string(),
        // One connection at home has all addresses that begin like this.
        IpAddr::V6(v6) => {
            let s = v6.segments();
            format!("{:x}:{:x}:{:x}:{:x}", s[0], s[1], s[2], s[3])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn too_many_wrong_keys_close_the_door_for_one_place() {
        let door = Door::default();
        for _ in 0..FROM_ONE {
            assert_eq!(door.knock("a", || false), Knock::Wrong);
        }
        assert_eq!(door.knock("a", || true), Knock::Wait);
        assert_eq!(door.knock("b", || true), Knock::Right);
    }

    #[test]
    fn the_right_key_forgives_the_wrong_ones() {
        let door = Door::default();
        for _ in 0..5 {
            for _ in 0..FROM_ONE - 1 {
                door.knock("a", || false);
            }
            assert_eq!(door.knock("a", || true), Knock::Right);
        }
    }

    #[test]
    fn many_places_together_are_counted_too() {
        let door = Door::default();
        for i in 0..FROM_ALL {
            assert_eq!(door.knock(&i.to_string(), || false), Knock::Wrong);
        }
        assert_eq!(door.knock("new", || false), Knock::Wait);
    }

    #[test]
    fn only_a_proxy_nearby_says_who_called() {
        let mut h = HeaderMap::new();
        h.append("x-forwarded-for", "1.1.1.1, 203.0.113.9".parse().unwrap());
        let from = |peer: &str, h: &HeaderMap| origin(peer.parse().ok(), h);
        assert_eq!(from("172.18.0.1", &h), "203.0.113.9");
        assert_eq!(from("198.51.100.7", &h), "198.51.100.7");
        assert_eq!(from("192.168.0.5", &HeaderMap::new()), "192.168.0.5");
        let a = from("2001:db8:1:2:3::4", &HeaderMap::new());
        assert_eq!(a, from("2001:db8:1:2:ffff::1", &HeaderMap::new()));
        assert_ne!(a, from("2001:db8:1:3::1", &HeaderMap::new()));
    }
}
