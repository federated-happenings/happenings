//! Signed records that instances exchange (ADR 0016).
//!
//! A record says what one instance has read: a venue, an event, or that it looked at a source.
//! It is signed by its author, so it stays trustworthy when somebody else passes it on, as
//! index nodes will. No I/O here, and nothing that knows how records travel: when ADR 0011
//! picks AT Protocol or ActivityPub, the transport changes and this crate stays.

use chrono::{DateTime, Duration, Utc};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use happenings_core::geo::Point;
use happenings_core::{look, web_url, EventCandidate, Visibility};
use serde::{Deserialize, Serialize};

/// Raised when old instances could misread new records.
pub const FORMAT: u32 = 1;

/// Signed along with every record, so a signature is good for nothing else.
const CONTEXT: &[u8] = b"happenings-record-1\n";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RecordError {
    #[error("key is not an ed25519 key")]
    Key,
    #[error("signature does not fit")]
    Signature,
    #[error("record is by somebody else")]
    Author,
    #[error("record cannot be read")]
    Format,
}

/// `GET /.well-known/happenings`: who is at this address?
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Card {
    pub format: u32,
    pub name: String,
    /// Public key, hex. This is the instance's identity; the address may change.
    pub key: String,
    /// Where the records are, relative to this address.
    pub records: String,
}

/// Everything an instance shares at the moment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub format: u32,
    pub records: Vec<Signed>,
}

/// The payload travels as the exact text that was signed, so nobody has to agree on how to
/// write JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Signed {
    pub payload: String,
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub author: String,
    /// Unique for its author and stable: a new version has the same id.
    pub id: String,
    pub at: DateTime<Utc>,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Body {
    Venue(Venue),
    /// An observation: what the author read, with its provenance.
    Event {
        venue: String,
        event: Box<EventCandidate>,
    },
    /// The author read this address, so others need not (ADR 0010).
    Source {
        venue: String,
        url: String,
        read_at: DateTime<Utc>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Venue {
    pub name: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub city: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub url: Option<String>,
    pub paper: Option<String>,
    pub ink: Option<String>,
}

/// An instance's key pair.
pub struct Identity(SigningKey);

impl Identity {
    /// From 32 random bytes as hex.
    pub fn from_seed(hex: &str) -> Result<Self, RecordError> {
        Ok(Identity(SigningKey::from_bytes(&bytes(hex)?)))
    }

    pub fn key(&self) -> String {
        hex(self.0.verifying_key().as_bytes())
    }

    pub fn sign(&self, id: impl Into<String>, at: DateTime<Utc>, body: Body) -> Signed {
        let record = Record {
            author: self.key(),
            id: id.into(),
            at,
            body,
        };
        let payload = serde_json::to_string(&record).expect("records are plain data");
        let sig = self.0.sign(&message(&payload));
        Signed {
            payload,
            sig: hex(&sig.to_bytes()),
        }
    }
}

impl Signed {
    /// The record inside, if `author` signed it.
    pub fn open(&self, author: &str) -> Result<Record, RecordError> {
        let key = VerifyingKey::from_bytes(&bytes(author)?).map_err(|_| RecordError::Key)?;
        let sig = Signature::from_bytes(&bytes(&self.sig).map_err(|_| RecordError::Signature)?);
        key.verify_strict(&message(&self.payload), &sig)
            .map_err(|_| RecordError::Signature)?;
        let record: Record =
            serde_json::from_str(&self.payload).map_err(|_| RecordError::Format)?;
        if record.author != author {
            return Err(RecordError::Author);
        }
        Ok(record)
    }
}

impl Venue {
    pub fn point(&self) -> Option<Point> {
        Some(Point {
            lat: self.lat?,
            lon: self.lon?,
        })
    }

    /// Signed does not mean sensible: cuts and drops what does not belong on our wall.
    pub fn accept(mut self) -> Option<Venue> {
        self.name = line(&self.name, 80)?;
        self.address = line(&self.address, 120).unwrap_or_default();
        self.city = line(&self.city, 80).unwrap_or_default();
        let valid = self
            .point()
            .is_some_and(|p| (-90.0..=90.0).contains(&p.lat) && (-180.0..=180.0).contains(&p.lon));
        if !valid {
            (self.lat, self.lon) = (None, None);
        }
        self.url = self.url.as_deref().and_then(web_url);
        let colours = [&self.paper, &self.ink];
        if !colours
            .iter()
            .all(|c| c.as_deref().is_some_and(look::is_colour))
        {
            (self.paper, self.ink) = (None, None);
        }
        Some(self)
    }
}

/// The same for events. Only public ones, only from now to about a year ahead.
pub fn accept_event(mut e: EventCandidate, now: DateTime<Utc>) -> Option<EventCandidate> {
    let end = e.end_date.unwrap_or(e.start_date + Duration::hours(24));
    if e.visibility != Visibility::Public
        || end < now
        || end < e.start_date
        || e.start_date > now + Duration::days(400)
    {
        return None;
    }
    e.title = line(&e.title, 200)?;
    e.description = e.description.and_then(|d| text(&d, 2000));
    e.price = e.price.and_then(|p| line(&p, 40));
    e.url = e.url.as_deref().and_then(web_url);
    e.ticket_url = e.ticket_url.as_deref().and_then(web_url);
    e.performers = e
        .performers
        .iter()
        .take(30)
        .filter_map(|p| line(p, 100))
        .collect();
    e.provenance.source = line(&e.provenance.source, 500).unwrap_or_default();
    e.provenance.extractor = line(&e.provenance.extractor, 40).unwrap_or_default();
    e.provenance.model = e.provenance.model.and_then(|m| line(&m, 80));
    e.provenance.raw_hash = line(&e.provenance.raw_hash, 128).unwrap_or_default();
    Some(e)
}

/// One line without control characters.
pub fn line(s: &str, max: usize) -> Option<String> {
    let clean: String = s
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let short: String = clean.chars().take(max).collect();
    (!short.is_empty()).then_some(short)
}

fn text(s: &str, max: usize) -> Option<String> {
    let clean: String = s
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .take(max)
        .collect();
    let clean = clean.trim();
    (!clean.is_empty()).then(|| clean.to_owned())
}

/// "3f2a 91c0 …": short enough to compare on the phone.
pub fn fingerprint(key: &str) -> String {
    let chars: Vec<char> = key.chars().take(16).collect();
    chars
        .chunks(4)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn is_key(key: &str) -> bool {
    bytes(key).is_ok_and(|b| VerifyingKey::from_bytes(&b).is_ok())
}

fn message(payload: &str) -> Vec<u8> {
    [CONTEXT, payload.as_bytes()].concat()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Lower case only: one key has one spelling.
fn bytes<const N: usize>(hex: &str) -> Result<[u8; N], RecordError> {
    let ok = hex.len() == N * 2 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !ok {
        return Err(RecordError::Key);
    }
    let mut out = [0; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| RecordError::Key)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(n: &str) -> Identity {
        Identity::from_seed(&n.repeat(32)).unwrap()
    }

    fn venue() -> Body {
        Body::Venue(Venue {
            name: "Hof 12".into(),
            ..Venue::default()
        })
    }

    #[test]
    fn a_record_opens_with_its_authors_key_only() {
        let (a, b) = (identity("0a"), identity("0b"));
        let signed = a.sign("venue/hof-12", Utc::now(), venue());
        assert_eq!(signed.open(&a.key()).unwrap().body, venue());
        assert_eq!(signed.open(&b.key()), Err(RecordError::Signature));

        let forged = Signed {
            payload: signed.payload.replace("Hof 12", "Hof 13"),
            ..signed.clone()
        };
        assert_eq!(forged.open(&a.key()), Err(RecordError::Signature));

        // B signs a record that claims to be A's.
        let claim = Signed {
            sig: hex(&b.0.sign(&message(&signed.payload)).to_bytes()),
            ..signed
        };
        assert_eq!(claim.open(&b.key()), Err(RecordError::Author));
    }

    #[test]
    fn events_survive_the_journey() {
        let a = identity("0a");
        let event = EventCandidate {
            price: Some("12 €".into()),
            ..EventCandidate::new("Moiré", Utc::now() + Duration::days(2))
        };
        let body = Body::Event {
            venue: "venue/x".into(),
            event: Box::new(event),
        };
        let signed = a.sign("event/1", Utc::now(), body.clone());
        assert_eq!(signed.open(&a.key()).unwrap().body, body);
    }

    #[test]
    fn foreign_facts_are_cleaned() {
        let v = Venue {
            name: " Hof\n12 ".into(),
            url: Some("javascript:alert(1)".into()),
            paper: Some("red;x:url(y)".into()),
            ink: Some("#000000".into()),
            lat: Some(900.0),
            lon: Some(7.0),
            ..Venue::default()
        };
        let v = v.accept().unwrap();
        assert_eq!(v.name, "Hof 12");
        assert_eq!((v.url, v.paper, v.ink, v.lat), (None, None, None, None));

        let now = Utc::now();
        let e = |days| EventCandidate::new("x", now + Duration::days(days));
        assert!(accept_event(e(3), now).is_some());
        assert!(accept_event(e(-3), now).is_none());
        assert!(accept_event(e(4000), now).is_none());
        let private = EventCandidate {
            visibility: Visibility::Circle,
            ..e(3)
        };
        assert!(accept_event(private, now).is_none());
    }
}
