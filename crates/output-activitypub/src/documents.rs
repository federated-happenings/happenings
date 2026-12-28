//! What a calendar and its events look like to others: FEP-8a8e, as far as Mastodon, Gancio
//! and Mobilizon read it.

use chrono::{DateTime, Datelike, Duration, SecondsFormat, Utc};
use chrono_tz::Tz;
use happenings_core::EventStatus;
use happenings_network::Venue;
use happenings_outlet::{Calendar, Notice};
use happenings_poster::words::{self, MONTHS, WEEKDAYS};
use serde_json::{json, Map, Value};

pub const MIME: &str = "application/activity+json";
const LD: &str = "application/ld+json";
pub const PUBLIC: &str = "https://www.w3.org/ns/activitystreams#Public";

/// Longest text of an event. The page behind the link has the rest.
const TEXT: usize = 500;

/// Does somebody ask for data rather than a page?
pub fn wanted(accept: &str) -> bool {
    accept.contains(MIME) || accept.contains(LD)
}

pub fn context() -> Value {
    json!([
        "https://www.w3.org/ns/activitystreams",
        "https://w3id.org/security/v1",
        {
            "schema": "http://schema.org/",
            "ical": "http://www.w3.org/2002/12/cal/ical#",
            "mz": "https://joinmobilizon.org/ns#",
            "toot": "http://joinmastodon.org/ns#",
            "PropertyValue": "schema:PropertyValue",
            "value": "schema:value",
            "PostalAddress": "schema:PostalAddress",
            "address": "schema:address",
            "streetAddress": "schema:streetAddress",
            "addressLocality": "schema:addressLocality",
            "eventStatus": "schema:eventStatus",
            "status": "ical:status",
            "timezone": "mz:timezone",
            "joinMode": "mz:joinMode",
            "externalParticipationUrl": "mz:externalParticipationUrl",
            "organizers": "https://w3id.org/fep/8a8e/organizers",
            "manuallyApprovesFollowers": "as:manuallyApprovesFollowers",
            "discoverable": "toot:discoverable"
        }
    ])
}

/// Puts the context on a document that travels on its own.
pub fn document(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.insert("@context".into(), context());
    }
    v
}

/// A calendar as an account. It belongs to a program, not to the venue.
pub struct Account<'a> {
    /// Address of the index, without a slash at the end.
    pub base: &'a str,
    pub handle: &'a str,
}

impl Account<'_> {
    pub fn id(&self) -> String {
        format!("{}/ap/{}", self.base, self.handle)
    }

    pub fn followers(&self) -> String {
        format!("{}/followers", self.id())
    }

    pub fn key_id(&self) -> String {
        format!("{}#main-key", self.id())
    }

    pub fn actor(&self, c: &Calendar, key: &str) -> Value {
        let (id, venue) = (self.id(), &c.venue);
        let mut about = vec![
            json!({
                "type": "PropertyValue",
                "name": "Gelesen von",
                "value": escape(&c.from),
            }),
            json!({
                "type": "PropertyValue",
                "name": "Euer Ort?",
                "value": link(&format!("{}#ort", c.page), "Abschalten lassen"),
            }),
        ];
        if let Some(url) = &venue.url {
            about.insert(
                0,
                json!({ "type": "PropertyValue", "name": "Quelle", "value": link(url, url) }),
            );
        }
        json!({
            "id": id,
            "type": "Service",
            "preferredUsername": self.handle,
            "name": format!("{} (inoffiziell)", venue.name),
            "summary": format!(
                "<p>Inoffizieller Kalender: was bei {} ansteht, automatisch gelesen. {} hat damit \
                 nichts zu tun und schreibt hier nicht. Antworten liest niemand.</p>",
                escape(&place_line(venue)),
                escape(&venue.name)
            ),
            "url": c.page,
            "inbox": format!("{id}/inbox"),
            "outbox": format!("{id}/outbox"),
            "followers": self.followers(),
            "endpoints": { "sharedInbox": format!("{}/ap-inbox", self.base) },
            "published": stamp(c.since),
            "manuallyApprovesFollowers": false,
            "discoverable": true,
            "attachment": about,
            "icon": {
                "type": "Image",
                "mediaType": "image/png",
                "url": format!("{}/static/icons/any-512.png", self.base),
            },
            "publicKey": { "id": self.key_id(), "owner": id, "publicKeyPem": key },
        })
    }

    /// An event as in FEP-8a8e, without the times of telling. Its id is the address of its page.
    ///
    /// Mastodon shows name, `summary` and the link; Gancio and Mobilizon show `content` and
    /// read time and place from their own fields.
    pub fn event(&self, n: &Notice, tz: Tz) -> Value {
        let (id, e, venue) = (&n.page, &n.event, &n.venue);
        let when = when(e.start_date, e.end_date, e.all_day, tz);
        let end = e.end_date.filter(|end| *end > e.start_date);
        // FEP-8a8e wants an end even where nobody knows it.
        let end = end.unwrap_or(e.start_date + Duration::hours(if e.all_day { 24 } else { 3 }));
        let cancelled = e.status == EventStatus::Cancelled;
        let mut line = vec![when, place_line(venue)];
        line.extend(e.price.clone());
        let mut summary = line.join(" · ");
        if cancelled {
            summary = format!("Abgesagt. {summary}");
        }
        let alt = format!("Plakat: {}, {summary}", e.title);
        let source = e.url.as_ref().or(venue.url.as_ref());
        // A post that is shared travels without the profile.
        if let Some(site) = source.and_then(|url| site(url)) {
            summary += &format!(" · Quelle: {site}");
        }
        let mut content = String::new();
        if let Some(d) = e.description.as_deref().filter(|d| !d.trim().is_empty()) {
            content = format!("<p>{}</p>", escape(&shorten(d)).replace('\n', "<br>"));
        }
        if let Some(url) = source {
            content += &format!("<p>Quelle: {}</p>", link(url, url));
        }
        let mut out = json!({
            "id": id,
            "type": "Event",
            "attributedTo": self.id(),
            // We are not the organiser and do not know who is.
            "organizers": null,
            "to": [PUBLIC],
            "cc": [self.followers()],
            "url": id,
            // Gancio shows nothing else that would tell.
            "name": if cancelled { format!("Abgesagt: {}", e.title) } else { e.title.clone() },
            "summary": format!("<p>{}</p>", escape(&summary)),
            "content": content,
            "startTime": stamp(e.start_date),
            "endTime": stamp(end),
            "timezone": tz.name(),
            "location": place(venue),
            "eventStatus": if cancelled { "EventCancelled" } else { "EventScheduled" },
            "status": if cancelled { "CANCELLED" } else { "CONFIRMED" },
            "attachment": [{
                "type": "Document",
                "mediaType": "image/png",
                "url": format!("{id}.png"),
                "name": alt,
            }],
        });
        match &e.ticket_url {
            Some(url) => {
                out["joinMode"] = "external".into();
                out["externalParticipationUrl"] = url.as_str().into();
            }
            None => out["joinMode"] = "none".into(),
        }
        out
    }

    /// Something about an event of ours: `Create` or `Update`.
    pub fn say(&self, verb: &str, event: Value, at: DateTime<Utc>) -> Value {
        let id = event["id"].as_str().unwrap_or_default();
        json!({
            "id": format!("{id}#{}-{}", verb.to_lowercase(), at.timestamp_millis()),
            "type": verb,
            "actor": self.id(),
            "published": stamp(at),
            "to": [PUBLIC],
            "cc": [self.followers()],
            "object": event,
        })
    }

    pub fn delete(&self, id: &str, at: DateTime<Utc>) -> Value {
        let gone = json!({ "id": id, "type": "Tombstone", "formerType": "Event" });
        self.say("Delete", gone, at)
    }

    /// The account itself is gone.
    pub fn farewell(&self, at: DateTime<Utc>) -> Value {
        let mut out = self.say("Delete", json!({ "id": self.id() }), at);
        // Only the address: servers tell the end of an account from that of a post by it.
        out["object"] = self.id().into();
        out
    }

    /// Yes to somebody who follows, with their request word for word.
    pub fn accept(&self, follow: &Value, at: DateTime<Utc>) -> Value {
        json!({
            "id": format!("{}#accept-{}", self.id(), at.timestamp_micros()),
            "type": "Accept",
            "actor": self.id(),
            "object": follow,
        })
    }

    /// `/.well-known/webfinger`: how a name typed into a search leads here.
    pub fn webfinger(&self, host: &str, page: &str) -> Value {
        let id = self.id();
        json!({
            "subject": format!("acct:{}@{host}", self.handle),
            "aliases": [id],
            "links": [
                { "rel": "self", "type": MIME, "href": id },
                { "rel": "http://webfinger.net/rel/profile-page", "type": "text/html", "href": page },
            ],
        })
    }
}

/// The same with the times of telling, as it travels.
pub fn dated(mut event: Value, n: &Notice) -> Value {
    event["published"] = stamp(n.first).into();
    if n.changed > n.first {
        event["updated"] = stamp(n.changed).into();
    }
    event
}

/// "Sa 2. Januar 2027, 20:00 Uhr". A post stays, so nothing in it may depend on today.
fn when(start: DateTime<Utc>, end: Option<DateTime<Utc>>, all_day: bool, tz: Tz) -> String {
    let day = |t: DateTime<Utc>| {
        let t = t.with_timezone(&tz);
        let month = MONTHS[t.month0() as usize];
        format!("{}. {month} {}", t.day(), t.year())
    };
    if let Some(end) = end.filter(|e| *e - start > Duration::hours(36)) {
        return format!("{} bis {}", day(start), day(end - Duration::seconds(1)));
    }
    let weekday = start.with_timezone(&tz).weekday().num_days_from_monday();
    let date = format!("{} {}", WEEKDAYS[weekday as usize], day(start));
    match all_day {
        true => date,
        false => format!("{date}, {} Uhr", words::time(start, tz)),
    }
}

fn place_line(v: &Venue) -> String {
    match v.city.is_empty() || v.name.contains(&v.city) {
        true => v.name.clone(),
        false => format!("{}, {}", v.name, v.city),
    }
}

fn place(v: &Venue) -> Value {
    let mut out = Map::new();
    out.insert("type".into(), "Place".into());
    out.insert("name".into(), v.name.as_str().into());
    let mut address = Map::new();
    for (k, s) in [("streetAddress", &v.address), ("addressLocality", &v.city)] {
        if !s.is_empty() {
            address.insert(k.into(), s.as_str().into());
        }
    }
    if !address.is_empty() {
        address.insert("type".into(), "PostalAddress".into());
        out.insert("address".into(), address.into());
    }
    if let Some(p) = v.point() {
        out.insert("latitude".into(), p.lat.into());
        out.insert("longitude".into(), p.lon.into());
    }
    out.into()
}

/// "https://www.hof12.de/programm" → "hof12.de".
fn site(url: &str) -> Option<&str> {
    let host = url.split_once("://")?.1.split(['/', '?', '#']).next()?;
    Some(host.strip_prefix("www.").unwrap_or(host)).filter(|h| !h.is_empty())
}

fn stamp(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn shorten(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() <= TEXT {
        return s.to_owned();
    }
    let cut: String = s.chars().take(TEXT).collect();
    let end = cut.rfind(char::is_whitespace).unwrap_or(cut.len());
    format!("{} …", cut[..end].trim_end())
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn link(url: &str, text: &str) -> String {
    let text = text.split_once("://").map_or(text, |t| t.1);
    format!(
        "<a href=\"{}\" rel=\"nofollow noopener\">{}</a>",
        escape(url),
        escape(text.trim_end_matches('/'))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use happenings_core::EventCandidate;

    const HOF: Account = Account {
        base: "https://index.example",
        handle: "hof_12",
    };

    fn hof() -> Venue {
        Venue {
            name: "Hof 12".into(),
            city: "Wuppertal".into(),
            address: "Hofaue 12".into(),
            lat: Some(51.26),
            lon: Some(7.15),
            ..Venue::default()
        }
    }

    #[test]
    fn dates_that_stay_true() {
        let at = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        let tz = chrono_tz::Europe::Berlin;
        let start = at("2027-01-02T19:00:00Z");
        assert_eq!(when(start, None, false, tz), "Sa 2. Januar 2027, 20:00 Uhr");
        let end = Some(at("2027-03-31T22:00:00Z"));
        assert_eq!(
            when(start, end, true, tz),
            "2. Januar 2027 bis 31. März 2027"
        );
    }

    #[test]
    fn an_event_has_what_the_fep_asks_for() {
        let start: DateTime<Utc> = "2027-01-02T19:00:00Z".parse().unwrap();
        let mut e = EventCandidate {
            description: Some("Mit <script>\nund Tanz".into()),
            url: Some("https://hof12.example/a?b=1&c=2".into()),
            ..EventCandidate::new("Lotte & Fluss", start)
        };
        let tell = |e: &EventCandidate| {
            let notice = Notice {
                calendar: "hof_12".into(),
                page: "https://index.example/i/ab/e/7".into(),
                event: e.clone(),
                venue: hof(),
                first: start,
                changed: start,
            };
            HOF.event(&notice, chrono_tz::Europe::Berlin)
        };
        let v = tell(&e);
        assert_eq!(v["type"], "Event");
        assert_eq!(v["name"], "Lotte & Fluss");
        assert_eq!(v["startTime"], "2027-01-02T19:00:00Z");
        assert_eq!(v["endTime"], "2027-01-02T22:00:00Z");
        assert_eq!(v["timezone"], "Europe/Berlin");
        assert_eq!(v["eventStatus"], "EventScheduled");
        assert_eq!(v["joinMode"], "none");
        assert_eq!(v["location"]["address"]["addressLocality"], "Wuppertal");
        // There, and empty: nobody shall take us for the organiser.
        assert!(v.as_object().unwrap().contains_key("organizers") && v["organizers"].is_null());
        assert_eq!(
            v["summary"],
            "<p>Sa 2. Januar 2027, 20:00 Uhr · Hof 12, Wuppertal · Quelle: hof12.example</p>"
        );
        let content = v["content"].as_str().unwrap();
        assert!(content.contains("&lt;script&gt;<br>und Tanz"), "{content}");
        assert!(content.contains("b=1&amp;c=2\""), "{content}");

        e.status = EventStatus::Cancelled;
        e.ticket_url = Some("https://tickets.example/7".into());
        let v = tell(&e);
        assert_eq!(v["eventStatus"], "EventCancelled");
        assert_eq!(v["name"], "Abgesagt: Lotte & Fluss");
        assert_eq!(v["externalParticipationUrl"], "https://tickets.example/7");
        assert!(v["summary"].as_str().unwrap().starts_with("<p>Abgesagt. "));
    }

    #[test]
    fn data_or_page() {
        assert!(wanted("application/activity+json, application/ld+json"));
        assert!(wanted(
            r#"application/ld+json; profile="https://www.w3.org/ns/activitystreams""#
        ));
        assert!(!wanted("text/html,application/xhtml+xml,*/*;q=0.8"));
    }
}
