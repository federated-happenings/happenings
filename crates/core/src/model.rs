//! Types follow schema.org names where a schema.org term exists.

use crate::look::Look;
use crate::motif::Print;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// The three kinds of paper on the wall (DESIGN.md): listening, watching, taking part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stock {
    Loud,
    Watch,
    Join,
}

impl Stock {
    pub const ALL: [Stock; 3] = [Stock::Loud, Stock::Watch, Stock::Join];

    pub fn as_str(self) -> &'static str {
        match self {
            Stock::Loud => "loud",
            Stock::Watch => "watch",
            Stock::Join => "join",
        }
    }
}

macro_rules! schema_types {
    ($($variant:ident => $stock:expr),+ $(,)?) => {
        /// The schema.org event type. Add a new one here and give it a paper; the compiler
        /// then points to every place that needs a label or a pictogram.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
        pub enum SchemaType {
            #[default]
            $($variant),+
        }

        impl SchemaType {
            pub const ALL: &'static [SchemaType] = &[$(SchemaType::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $(SchemaType::$variant => stringify!($variant)),+ }
            }

            /// Paper colour, or `None` for an event nobody has categorised.
            pub fn stock(self) -> Option<Stock> {
                match self { $(SchemaType::$variant => $stock),+ }
            }
        }
    };
}

schema_types! {
    Event => None,
    MusicEvent => Some(Stock::Loud),
    DanceEvent => Some(Stock::Loud),
    Festival => Some(Stock::Loud),
    TheaterEvent => Some(Stock::Watch),
    ComedyEvent => Some(Stock::Watch),
    LiteraryEvent => Some(Stock::Watch),
    ScreeningEvent => Some(Stock::Watch),
    ExhibitionEvent => Some(Stock::Watch),
    EducationEvent => Some(Stock::Join),
    SocialEvent => Some(Stock::Join),
    SaleEvent => Some(Stock::Join),
}

impl FromStr for SchemaType {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let name = s.rsplit(['/', ':']).next().unwrap_or(s);
        Ok(match name {
            "VisualArtsEvent" => SchemaType::ExhibitionEvent,
            "CourseInstance" | "ChildrensEvent" => SchemaType::EducationEvent,
            "FoodEvent" => SchemaType::SocialEvent,
            _ => *SchemaType::ALL
                .iter()
                .find(|t| t.as_str() == name)
                .ok_or(())?,
        })
    }
}

/// schema.org `eventStatus`, reduced to what changes the poster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventStatus {
    #[default]
    Scheduled,
    Cancelled,
}

impl EventStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            EventStatus::Scheduled => "scheduled",
            EventStatus::Cancelled => "cancelled",
        }
    }
}

/// Who may see a record (see docs/architecture.md, network model).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    #[default]
    Public,
    Unlisted,
    Circle,
    Private,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Public => "public",
            Visibility::Unlisted => "unlisted",
            Visibility::Circle => "circle",
            Visibility::Private => "private",
        }
    }
}

/// A person's answer to an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    #[default]
    Open,
    Yes,
    Maybe,
    No,
}

impl Answer {
    pub fn as_str(self) -> &'static str {
        match self {
            Answer::Open => "open",
            Answer::Yes => "yes",
            Answer::Maybe => "maybe",
            Answer::No => "no",
        }
    }
}

impl FromStr for Answer {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        [Answer::Open, Answer::Yes, Answer::Maybe, Answer::No]
            .into_iter()
            .find(|a| a.as_str() == s)
            .ok_or(())
    }
}

/// Where a candidate came from. Every stored fact links back to one of these.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Provenance {
    /// Address the data was read from.
    pub source: String,
    /// Extractor that produced the candidate, e.g. `ical`, `jsonld`, `recipe`, `llm`.
    pub extractor: String,
    /// Model name if an LLM was involved.
    pub model: Option<String>,
    /// Hash of the raw input, used to skip unchanged pages.
    pub raw_hash: String,
}

/// One time at which tickets can be bought: "2. Vorverkauf", a lottery, a round of a congress.
/// How it works is data, so that no event needs a program of its own (ADR 0030).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Sale {
    /// As printed. May be empty if there is only one.
    #[serde(default)]
    pub label: String,
    pub start: DateTime<Utc>,
    /// Only the day is known.
    #[serde(default)]
    pub all_day: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<DateTime<Utc>>,
    /// What to know before: a lottery, a registration, tickets with names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Sale {
    /// More rounds than this are no plan any more.
    pub const MOST: usize = 12;

    /// Without an end it counts for a day: people look later, too.
    pub fn over(&self, now: DateTime<Utc>) -> bool {
        self.end.unwrap_or(self.start + chrono::Duration::hours(24)) < now
    }
}

/// One set: who plays when, and on which floor or stage. What the page does not say is empty.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Slot {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stage: String,
    /// What stands behind the name: a label, "live".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<DateTime<Utc>>,
}

impl Slot {
    /// More than this is no line-up.
    pub const MOST: usize = 300;

    /// Hours of another evening on the same page are none of this one.
    pub fn fit(slots: &mut [Slot], start: DateTime<Utc>, end: Option<DateTime<Utc>>) {
        let hours = chrono::Duration::hours;
        let last = end.unwrap_or(start).max(start) + hours(72);
        for s in slots {
            s.start = s.start.filter(|t| (start - hours(12)..=last).contains(t));
            s.end = s.end.filter(|e| s.start.is_some_and(|t| *e > t));
        }
    }
}

/// What an event's own page says beyond the programme (ADR 0025).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Details {
    pub description: Option<String>,
    /// As printed on the page: "Indie-Rock", "Folk".
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sales: Vec<Sale>,
    /// Who plays, as the page names them: the programme often leaves them out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lineup: Vec<String>,
    /// The same with hours and floors, if the page has them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<Slot>,
    /// When it starts, if the programme named only the day. Not for others: they have the event.
    #[serde(skip)]
    pub start: Option<DateTime<Utc>>,
    /// Colours and shapes after the event's own poster (ADR 0031).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<Print>,
    /// Address of the page.
    pub source: String,
    pub model: Option<String>,
}

/// An event as delivered by a source or agent, before matching.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventCandidate {
    /// Identifier the source itself uses, if it has one. Stable across changes of date or title.
    pub source_uid: Option<String>,
    pub title: String,
    pub schema_type: SchemaType,
    pub start_date: DateTime<Utc>,
    pub end_date: Option<DateTime<Utc>>,
    /// The source gave dates without times.
    pub all_day: bool,
    pub door_time: Option<DateTime<Utc>>,
    pub status: EventStatus,
    pub venue_name: Option<String>,
    /// Where the venue is, if the source says so apart from its name. Tours need it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub ticket_url: Option<String>,
    /// As printed on the poster: "12 €", "frei", "Hut".
    pub price: Option<String>,
    pub performers: Vec<String>,
    /// When tickets go on sale, if that is something to know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sales: Vec<Sale>,
    pub visibility: Visibility,
    pub provenance: Provenance,
    /// Only from other instances: what they have found out already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Details>,
    /// Only from other instances: a look somebody there gave to this event alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
}

impl EventCandidate {
    /// A candidate with the two facts nothing works without. Set the rest with struct update syntax.
    pub fn new(title: impl Into<String>, start_date: DateTime<Utc>) -> Self {
        EventCandidate {
            source_uid: None,
            title: title.into(),
            schema_type: SchemaType::default(),
            start_date,
            end_date: None,
            all_day: false,
            door_time: None,
            status: EventStatus::default(),
            venue_name: None,
            city: None,
            description: None,
            url: None,
            ticket_url: None,
            price: None,
            performers: Vec::new(),
            sales: Vec::new(),
            visibility: Visibility::default(),
            provenance: Provenance::default(),
            details: None,
            look: None,
        }
    }
}

/// Only web addresses may reach a template as a link.
pub fn web_url(s: &str) -> Option<String> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://")).then(|| s.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_schema_org_names_and_urls() {
        assert_eq!("MusicEvent".parse(), Ok(SchemaType::MusicEvent));
        assert_eq!(
            "https://schema.org/VisualArtsEvent".parse(),
            Ok(SchemaType::ExhibitionEvent)
        );
        assert_eq!("Person".parse::<SchemaType>(), Err(()));
    }

    #[test]
    fn rejects_links_that_are_not_web_addresses() {
        assert!(web_url("https://example.org").is_some());
        assert!(web_url("javascript:alert(1)").is_none());
    }
}
