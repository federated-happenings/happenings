//! Signed records that instances exchange (ADR 0016).
//!
//! A record says what one instance has read: a venue, an event, or that it looked at a source.
//! It is signed by its author, so it stays trustworthy when somebody else passes it on, as
//! index nodes will. No I/O here, and nothing that knows how records travel.

use chrono::{DateTime, Duration, Utc};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use happenings_core::geo::Point;
use happenings_core::motif::Print;
use happenings_core::{look, web_url, Details, EventCandidate, Sale, Slot, Visibility};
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
    /// Where the records are, on the same host.
    pub records: String,
    /// Records come in pages, `?since=<cursor>`, as an index has them.
    #[serde(default)]
    pub paged: bool,
}

/// Everything an instance shares at the moment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub format: u32,
    pub records: Vec<Signed>,
    /// Pages: where to go on next time, and whether there is more right now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<i64>,
    #[serde(default)]
    pub more: bool,
}

/// `POST /net/v1/deliver`: records for an index, all by one author.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Delivery {
    pub format: u32,
    pub author: String,
    pub records: Vec<Signed>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    /// `open`, `waiting`, `blocked`, `full` or `invalid`.
    pub state: String,
    pub taken: usize,
    pub refused: usize,
}

/// An instance an index knows near us.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Neighbour {
    pub key: String,
    pub name: String,
    pub venues: i64,
}

/// A rough area as asked of an index: rounded to about ten kilometres, because an index need
/// not know where somebody lives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    lat: f64,
    lon: f64,
    km: f64,
}

impl Area {
    pub fn around(p: Point, km: f64) -> Area {
        let round = |v: f64| (v * 10.0).round() / 10.0;
        Area {
            lat: round(p.lat),
            lon: round(p.lon),
            km: km.clamp(10.0, 500.0),
        }
    }

    /// (south, north, west, east)
    pub fn bounds(self) -> (f64, f64, f64, f64) {
        let lat = self.km / 111.0;
        let lon = lat / self.lat.to_radians().cos().max(0.1);
        (
            self.lat - lat,
            self.lat + lat,
            self.lon - lon,
            self.lon + lon,
        )
    }
}

impl std::fmt::Display for Area {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.1},{:.1},{:.0}", self.lat, self.lon, self.km)
    }
}

impl std::str::FromStr for Area {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, ()> {
        let n: Vec<f64> = s
            .split(',')
            .map(|p| p.parse().map_err(|_| ()))
            .collect::<Result<_, _>>()?;
        match n[..] {
            [lat, lon, km] if lat.abs() <= 90.0 && lon.abs() <= 180.0 && km.is_finite() => {
                Ok(Area::around(Point { lat, lon }, km))
            }
            _ => Err(()),
        }
    }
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
    /// How an artist looks, if the author has set it.
    Artist(Artist),
    /// The author about itself.
    Instance {
        name: String,
        /// Other networks an index may show the author's venues in, e.g. `activitypub`
        /// (ADR 0049).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        networks: Vec<String>,
    },
    /// Please read this page for us: we have no language model (ADR 0022). An address, never
    /// a question, so nobody can use a lent model for anything else.
    Wish {
        url: String,
        venue: String,
        /// Pages where the events were last time.
        #[serde(default)]
        pages: Vec<String>,
        /// Keys of the instances we accept help from.
        helpers: Vec<String>,
    },
    Answer(Box<Answer>),
    /// The author lends its model.
    Offer {
        model: String,
        per_day: u32,
    },
    /// The record with this id is withdrawn.
    Gone,
}

/// What a helper found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    /// Key of whoever asked.
    pub to: String,
    /// Id and time of the wish.
    pub wish: String,
    pub asked: DateTime<Utc>,
    pub events: Vec<EventCandidate>,
    pub pages: Vec<String>,
    pub model: String,
    /// Why there is nothing.
    #[serde(default)]
    pub problem: Option<String>,
}

/// A record as an index hands it on when it is not clear from the address whose it is. The
/// name is hearsay, the rest is signed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Passed {
    pub author: String,
    #[serde(default)]
    pub name: String,
    #[serde(flatten)]
    pub signed: Signed,
}

impl Body {
    pub fn kind(&self) -> &'static str {
        match self {
            Body::Venue(_) => "venue",
            Body::Event { .. } => "event",
            Body::Source { .. } => "source",
            Body::Artist(_) => "artist",
            Body::Instance { .. } => "instance",
            Body::Wish { .. } => "wish",
            Body::Answer(_) => "answer",
            Body::Offer { .. } => "offer",
            Body::Gone => "gone",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Artist {
    pub name: String,
    pub url: Option<String>,
    pub paper: String,
    pub ink: String,
    #[serde(default)]
    pub face: Option<String>,
    /// Who it is at MusicBrainz, if the author is sure (ADR 0026). Then the colours may be
    /// missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub musicbrainz: Option<String>,
}

/// An identifier of MusicBrainz: a UUID.
pub fn is_mbid(s: &str) -> bool {
    s.len() == 36
        && s.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// An object of OpenStreetMap: `node/1`, `way/1` or `relation/1`.
pub fn is_osm_id(s: &str) -> bool {
    let number = s
        .split_once('/')
        .filter(|(kind, _)| ["node", "way", "relation"].contains(kind));
    number.is_some_and(|(_, n)| is_number(n))
}

/// An entry of Wikidata: `Q42`.
pub fn is_wikidata_id(s: &str) -> bool {
    s.strip_prefix('Q').is_some_and(is_number)
}

fn is_number(s: &str) -> bool {
    (1..=15).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()) && !s.starts_with('0')
}

/// The id of an artist's record: the same for everyone who writes the name alike.
pub fn artist_id(name: &str) -> String {
    let plain: String = name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(80)
        .collect();
    format!("artist/{plain}")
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
    #[serde(default)]
    pub face: Option<String>,
    /// Which house it is at OpenStreetMap and Wikidata, if the author knows (ADR 0043).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub osm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wikidata: Option<String>,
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
        self.osm = self.osm.filter(|i| is_osm_id(i));
        self.wikidata = self.wikidata.filter(|i| is_wikidata_id(i));
        let colours = [&self.paper, &self.ink];
        if !colours
            .iter()
            .all(|c| c.as_deref().is_some_and(look::is_colour))
        {
            (self.paper, self.ink) = (None, None);
        }
        self.face = self.face.filter(|f| f.parse::<look::Face>().is_ok());
        Some(self)
    }
}

impl Artist {
    pub fn accept(mut self) -> Option<Artist> {
        self.name = line(&self.name, 100)?;
        self.url = self.url.as_deref().and_then(web_url);
        self.face = self.face.filter(|f| f.parse::<look::Face>().is_ok());
        self.musicbrainz = self.musicbrainz.filter(|m| is_mbid(m));
        if !look::is_colour(&self.paper) || !look::is_colour(&self.ink) {
            self.paper.clear();
            self.ink.clear();
        }
        (self.dressed() || self.musicbrainz.is_some()).then_some(self)
    }

    /// Has colours, not only an identity.
    pub fn dressed(&self) -> bool {
        !self.paper.is_empty()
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
    e.city = e.city.and_then(|c| line(&c, 100));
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
    e.sales = accept_sales(e.sales);
    e.details = e.details.and_then(accept_details);
    e.look = e.look.and_then(look::Look::accept);
    Some(e)
}

fn accept_sales(sales: Vec<Sale>) -> Vec<Sale> {
    let mut sales: Vec<Sale> = sales
        .into_iter()
        .take(Sale::MOST)
        .map(|s| Sale {
            label: line(&s.label, 80).unwrap_or_default(),
            note: s.note.and_then(|n| line(&n, 300)),
            end: s.end.filter(|e| *e > s.start),
            ..s
        })
        .collect();
    sales.sort_by_key(|s| s.start);
    sales
}

fn accept_details(d: Details) -> Option<Details> {
    Some(Details {
        poster: d.poster.and_then(Print::accept),
        sales: accept_sales(d.sales),
        start: None,
        slots: d
            .slots
            .iter()
            .take(Slot::MOST)
            .filter_map(|s| {
                Some(Slot {
                    name: line(&s.name, 100)?,
                    stage: line(&s.stage, 60).unwrap_or_default(),
                    label: line(&s.label, 60).unwrap_or_default(),
                    start: s.start,
                    end: s.end.filter(|e| s.start.is_some_and(|t| *e > t)),
                })
            })
            .collect(),
        lineup: d
            .lineup
            .iter()
            .take(200)
            .filter_map(|n| line(n, 100))
            .collect(),
        description: d.description.and_then(|t| text(&t, 2000)),
        genres: d
            .genres
            .iter()
            .take(4)
            .filter_map(|g| line(g, 30))
            .collect(),
        source: web_url(&line(&d.source, 500)?)?,
        model: d.model.and_then(|m| line(&m, 80)),
    })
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

pub fn text(s: &str, max: usize) -> Option<String> {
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
        let look = |paper: &str, face: &str| {
            let look = look::Look {
                paper: paper.into(),
                ink: "#ffffff".into(),
                face: Some(face.into()),
            };
            let look = Some(look);
            accept_event(EventCandidate { look, ..e(3) }, now)
                .unwrap()
                .look
        };
        assert_eq!(look("red;x:url(y)", "mono"), None);
        // Shapes from a newer version or beside the sheet go, the rest stays.
        let details = r##"{"description":null,"source":"https://hof.example/1","model":null,"poster":{
            "paper":"#0f3d3e","ink":"#ffffff","accent":"url(x)","motif":[
            {"form":"disc","x":0,"y":0,"w":4,"h":4},{"form":"spiral","x":0,"y":0,"w":4,"h":4},
            {"form":"block","x":99,"y":0,"w":4,"h":4}]}}"##;
        let details = Some(serde_json::from_str(details).unwrap());
        let event = accept_event(EventCandidate { details, ..e(3) }, now).unwrap();
        let print = event.details.unwrap().poster.unwrap();
        assert_eq!((print.motif.len(), &*print.accent), (1, "#ffffff"));
        assert_eq!(look("#102a72", "comic").unwrap().face, None);
        assert!(accept_event(e(-3), now).is_none());
        assert!(accept_event(e(4000), now).is_none());
        let private = EventCandidate {
            visibility: Visibility::Circle,
            ..e(3)
        };
        assert!(accept_event(private, now).is_none());
    }

    #[test]
    fn ids_of_houses_are_ids_and_nothing_else() {
        for good in ["node/1", "way/9", "relation/123456"] {
            assert!(is_osm_id(good), "{good}");
        }
        for bad in ["", "way/", "way/0", "way/1/2", "area/1", "way/1?x", "way/x"] {
            assert!(!is_osm_id(bad), "{bad}");
        }
        assert!(is_wikidata_id("Q42") && !is_wikidata_id("42") && !is_wikidata_id("Q4x"));
        let v = Venue {
            name: "Loch".into(),
            osm: Some("way/9".into()),
            wikidata: Some("Q9\"><b>".into()),
            ..Venue::default()
        };
        let v = v.accept().unwrap();
        assert_eq!((v.osm.as_deref(), v.wikidata), (Some("way/9"), None));
    }
}
