//! Reads schema.org `Event` data embedded as JSON-LD in web pages, or offered next to them as a
//! file of its own.
//!
//! Checked before any LLM run: cheap, precise and published by the site itself.

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use happenings_core::{classify, matching, web_url, EventCandidate, EventStatus, SchemaType};
use happenings_plugin_api::{Context, Extractor, PluginError};
use scraper::{Html, Selector};
use serde_json::Value;

#[derive(Debug, Default)]
pub struct JsonLd;

impl Extractor for JsonLd {
    fn id(&self) -> &'static str {
        "jsonld"
    }

    fn extract(&self, cx: Context<'_>, raw: &str) -> Result<Vec<EventCandidate>, PluginError> {
        let selector = Selector::parse(r#"script[type="application/ld+json"]"#)
            .map_err(|e| PluginError::Input(e.to_string()))?;
        let mut out = Vec::new();
        if raw.trim_start().starts_with(['{', '[']) {
            let value = serde_json::from_str::<Value>(raw);
            walk(
                &value.map_err(|e| PluginError::Input(e.to_string()))?,
                cx.tz,
                &mut out,
            );
            return Ok(out);
        }
        for script in Html::parse_document(raw).select(&selector) {
            let text: String = script.text().collect();
            // One broken block must not hide the others.
            if let Ok(value) = serde_json::from_str::<Value>(text.trim()) {
                walk(&value, cx.tz, &mut out);
            }
        }
        Ok(out)
    }
}

/// Events hide in arrays, in `@graph`, in item lists and below their organizer.
fn walk(value: &Value, tz: Tz, out: &mut Vec<EventCandidate>) {
    match value {
        Value::Array(list) => list.iter().for_each(|v| walk(v, tz, out)),
        Value::Object(map) => {
            if let Some(schema_type) = event_type(value) {
                let before = out.len();
                out.extend(candidate(value, schema_type, tz));
                // A series lists its dates as sub-events; those are what we want then.
                if let Some(subs) = map.get("subEvent") {
                    let own = out.len();
                    walk(subs, tz, out);
                    if out.len() > own && own > before {
                        out.remove(before);
                    }
                }
            } else {
                for key in [
                    "@graph",
                    "itemListElement",
                    "item",
                    "mainEntity",
                    "event",
                    "events",
                ] {
                    if let Some(v) = map.get(key) {
                        walk(v, tz, out);
                    }
                }
            }
        }
        _ => {}
    }
}

fn event_type(v: &Value) -> Option<SchemaType> {
    let names = match v.get("@type")? {
        Value::String(s) => vec![s.as_str()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => return None,
    };
    let known = names.iter().filter_map(|n| n.parse::<SchemaType>().ok());
    known.max_by_key(|t| *t != SchemaType::Event).or_else(|| {
        // SportsEvent, BusinessEvent, HackathonEvent …
        names
            .iter()
            .any(|n| n.ends_with("Event"))
            .then_some(SchemaType::Event)
    })
}

fn candidate(v: &Value, schema_type: SchemaType, tz: Tz) -> Option<EventCandidate> {
    let title = text(v.get("name")?)?;
    let (start, mut all_day) = parse_time(v.get("startDate")?.as_str()?, tz)?;
    let end = v
        .get("endDate")
        .and_then(Value::as_str)
        .and_then(|s| parse_time(s, tz));
    // From midnight to a minute before it: whole days, written as hours.
    let clock = |t: DateTime<Utc>| t.with_timezone(&tz).time();
    all_day |= clock(start) == NaiveTime::MIN
        && end.is_some_and(|(t, _)| (clock(t).hour(), clock(t).minute()) == (23, 59));
    let description = v.get("description").and_then(text);
    let schema_type = match schema_type {
        SchemaType::Event => classify::guess(&title, description.as_deref().unwrap_or_default()),
        known => known,
    };
    let status = v
        .get("eventStatus")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let offer = v.get("offers").map(first);
    let festival = schema_type == SchemaType::Festival;
    let url = link(v.get("url")).or_else(|| link(v.get("@id")));
    Some(EventCandidate {
        source_uid: link(v.get("@id")).or_else(|| url.clone()).map(|u| {
            // One page can announce several dates of the same show.
            format!("{u}#{}", start.format("%Y%m%d"))
        }),
        schema_type,
        all_day,
        end_date: end.map(|(t, bare)| {
            // Some write midnight if they know no hour. The last day still belongs to it.
            let midnight = t.with_timezone(&tz).time() == NaiveTime::MIN;
            if bare || midnight && matching::is_run(start, Some(t)) {
                t + chrono::Duration::minutes(1439)
            } else {
                t
            }
        }),
        door_time: v
            .get("doorTime")
            .and_then(Value::as_str)
            .and_then(|s| parse_time(s, tz))
            .map(|t| t.0),
        status: if status.ends_with("EventCancelled") {
            EventStatus::Cancelled
        } else {
            EventStatus::Scheduled
        },
        venue_name: v.get("location").map(first).and_then(place),
        city: v
            .get("location")
            .map(first)
            .and_then(|l| text(first(l.get("address")?).get("addressLocality")?)),
        description,
        url,
        ticket_url: offer.and_then(|o| link(o.get("url"))),
        price: price(v, festival),
        performers: names(v.get("performer").or_else(|| v.get("performers"))),
        ..EventCandidate::new(title, start)
    })
}

/// "Halle E" says little without its house: "Halle E, Gasteig HP8".
fn place(l: &Value) -> Option<String> {
    let name = text(l.get("name")?)?;
    let house = l.get("containedInPlace").map(first).filter(|h| {
        // Some name the city there, or the country.
        let kind = h.get("@type").map(first).and_then(Value::as_str);
        !kind.is_some_and(|k| ["City", "Country", "State", "AdministrativeArea"].contains(&k))
    });
    let city = l.get("address").map(first);
    let city = city.and_then(|a| text(first(a.get("addressLocality")?)));
    let house = house
        .and_then(|h| text(h.get("name")?))
        .filter(|h| !name.contains(h.as_str()) && Some(h) != city.as_ref());
    Some(match house {
        Some(house) => format!("{name}, {house}"),
        None => name,
    })
}

fn first(v: &Value) -> &Value {
    v.as_array().and_then(|a| a.first()).unwrap_or(v)
}

/// Plain text: entities decoded, tags dropped, white space collapsed.
fn text(v: &Value) -> Option<String> {
    let raw = v.as_str()?;
    let plain = if raw.contains(['<', '&']) {
        // Twice, because descriptions often arrive as escaped HTML.
        let once: String = Html::parse_fragment(raw)
            .root_element()
            .text()
            .collect::<Vec<_>>()
            .join(" ");
        Html::parse_fragment(&once)
            .root_element()
            .text()
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        raw.to_owned()
    };
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    (!plain.is_empty()).then_some(plain)
}

fn link(v: Option<&Value>) -> Option<String> {
    web_url(first(v?).as_str()?)
}

fn names(v: Option<&Value>) -> Vec<String> {
    let list = match v {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(other) => vec![other],
        None => Vec::new(),
    };
    list.into_iter()
        .filter_map(|p| p.get("name").and_then(text).or_else(|| text(p)))
        .collect()
}

/// The lowest price above zero. Many calendars write 0 where nobody entered a price, so a zero
/// is only believed if nothing speaks against it.
fn price(v: &Value, festival: bool) -> Option<String> {
    let free = v.get("isAccessibleForFree").and_then(Value::as_bool);
    if free == Some(true) {
        return Some("frei".into());
    }
    let offers = match v.get("offers")? {
        Value::Array(all) => all.iter().collect(),
        one => vec![one],
    };
    let amount = |offer: &Value| {
        ["price", "lowPrice"]
            .iter()
            .find_map(|k| match offer.get(*k)? {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s.replace(',', ".").trim().parse().ok(),
                _ => None,
            })
    };
    let priced = offers.into_iter().filter_map(|o| Some((amount(o)?, o)));
    let (paid, nothing): (Vec<_>, Vec<_>) = priced.partition(|(a, _)| *a > 0.0);
    let Some((amount, offer)) = paid.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)) else {
        let believed = !nothing.is_empty() && free.is_none() && !festival;
        return believed.then(|| "frei".into());
    };
    let unit = match offer.get("priceCurrency").and_then(Value::as_str) {
        Some("EUR") | None => "€",
        Some(other) => other,
    };
    let amount = if amount.fract() == 0.0 {
        format!("{amount:.0}")
    } else {
        format!("{amount:.2}").replace('.', ",")
    };
    Some(format!("{amount} {unit}"))
}

fn parse_time(s: &str, tz: Tz) -> Option<(DateTime<Utc>, bool)> {
    let s = s.trim();
    let local = |t: NaiveDateTime| {
        tz.from_local_datetime(&t)
            .earliest()
            .map(|t| t.with_timezone(&Utc))
    };
    if let Ok(t) = DateTime::parse_from_rfc3339(s)
        .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%z"))
        .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M%z"))
        .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M%:z"))
    {
        return Some((t.with_timezone(&Utc), false));
    }
    for f in [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, f) {
            return Some((local(t)?, false));
        }
    }
    let d = NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?;
    Some((local(d.and_hms_opt(0, 0, 0)?)?, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(raw: &str) -> Vec<EventCandidate> {
        let cx = Context {
            source: "test",
            tz: chrono_tz::Europe::Berlin,
        };
        JsonLd.extract(cx, raw).unwrap()
    }

    #[test]
    fn reads_a_graph_with_details() {
        let events = read(include_str!("../tests/fixtures/graph.html"));
        assert_eq!(events.len(), 1);
        let e = &events[0];
        assert_eq!(e.title, "Moiré Moiré & Rasterfeld");
        assert_eq!(e.schema_type, SchemaType::MusicEvent);
        assert_eq!(e.start_date.to_rfc3339(), "2027-01-15T19:00:00+00:00");
        assert_eq!(e.price.as_deref(), Some("14,50 €"));
        assert_eq!(e.performers, ["Moiré Moiré", "Rasterfeld"]);
        assert_eq!(
            e.description.as_deref(),
            Some("Zwei Gitarren, zwei Projektoren.")
        );
        assert_eq!(
            e.ticket_url.as_deref(),
            Some("https://tickets.example/moire")
        );
    }

    #[test]
    fn reads_a_list_and_survives_a_broken_block() {
        let events = read(include_str!("../tests/fixtures/list.html"));
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].price.as_deref(), Some("frei"));
        assert_eq!(events[1].status, EventStatus::Cancelled);
        assert_ne!(events[0].source_uid, events[1].source_uid);
    }

    #[test]
    fn an_exhibition_ends_at_the_end_of_its_last_day() {
        let events = read(
            r#"<script type="application/ld+json">{"@type":"ExhibitionEvent","name":"Stühle",
            "startDate":"2026-12-01","endDate":"2027-01-10"}</script>"#,
        );
        assert!(events[0].all_day);
        assert_eq!(
            events[0].end_date.unwrap().to_rfc3339(),
            "2027-01-10T22:59:00+00:00"
        );
        // Midnight is how some write a day, but a night may well end then.
        let end = |start: &str, end: &str| {
            let page = format!(
                r#"<script type="application/ld+json">{{"@type":"Event","name":"Stühle",
                "startDate":"{start}","endDate":"{end}"}}</script>"#
            );
            read(&page)[0].end_date.unwrap().to_rfc3339()
        };
        let until = end("2026-12-01T00:00", "2027-01-10T00:00:00+01:00");
        assert_eq!(until, "2027-01-10T22:59:00+00:00");
        let until = end("2027-01-09T20:00", "2027-01-10T00:00");
        assert_eq!(until, "2027-01-09T23:00:00+00:00");
    }

    #[test]
    fn reads_a_file_of_its_own_with_rooms_in_houses() {
        let events = read(include_str!("../tests/fixtures/programme.json"));
        assert_eq!(events.len(), 3);
        let places: Vec<_> = events.iter().filter_map(|e| e.venue_name.clone()).collect();
        assert_eq!(
            places,
            ["Halle E, Haus am Fluss", "Showroom, Haus am Markt", "Saal"]
        );
        // From midnight to a minute before it are whole days.
        assert!(events[0].all_day && !events[1].all_day);
        assert_eq!(events[1].price.as_deref(), Some("31 €"));
        let cx = Context {
            source: "test",
            tz: chrono_tz::Europe::Berlin,
        };
        assert!(JsonLd.extract(cx, "{broken").is_err());
    }

    #[test]
    fn a_zero_is_not_always_free() {
        let price = |kind: &str, rest: &str| {
            let page = format!(
                r#"<script type="application/ld+json">{{"@type":"Event","name":"{kind}",
                "startDate":"2027-05-14",{rest}}}</script>"#
            );
            read(&page)[0].price.clone().unwrap_or_default()
        };
        let zero = r#""offers":{"price":"0"}"#;
        assert_eq!(price("Repair Café", zero), "frei");
        assert_eq!(price("moers festival", zero), "");
        assert_eq!(
            price(
                "Konzert",
                r#""isAccessibleForFree":false,"offers":{"price":0}"#
            ),
            ""
        );
        let two = r#""offers":[{"price":0,"name":"Kinder"},{"price":18},{"price":"12,00"}]"#;
        assert_eq!(price("Konzert", two), "12 €");
        assert_eq!(
            price("moers festival", r#""isAccessibleForFree":true"#),
            "frei"
        );
    }

    #[test]
    fn drops_links_that_are_not_web_addresses() {
        let events = read(
            r#"<script type="application/ld+json">{"@type":"Event","name":"x",
            "startDate":"2027-01-01T20:00","url":"javascript:alert(1)"}</script>"#,
        );
        assert_eq!(events[0].url, None);
    }
}
