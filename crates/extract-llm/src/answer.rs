//! From a model's answer to candidates that can be trusted.

use crate::Page;
use chrono::{
    DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc,
};
use chrono_tz::Tz;
use happenings_core::quiet::{self, Quiet, Why};
use happenings_core::{classify, matching, EventCandidate, EventStatus, SchemaType};
use serde::Deserialize;
use std::collections::HashSet;
use url::Url;

#[derive(Debug, Default)]
pub struct Answer {
    pub events: Vec<EventCandidate>,
    /// Pages the model wants to see, on the same site.
    pub open: Vec<Url>,
    /// Events that are not on the page: misread or invented.
    pub doubtful: usize,
    /// Why nothing is on, if the page says so.
    pub quiet: Option<Quiet>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Raw {
    events: Vec<serde_json::Value>,
    open: Vec<serde_json::Value>,
    quiet: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct Said {
    quote: String,
    date: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Found {
    title: String,
    start: String,
    end: Option<String>,
    kind: Option<String>,
    price: Option<String>,
    description: Option<String>,
    artists: Option<Vec<String>>,
    link: Option<usize>,
    cancelled: Option<bool>,
    venue: Option<String>,
    city: Option<String>,
}

/// Whose page it is decides what an entry must say.
#[derive(Clone, Copy)]
enum Host<'a> {
    Venue,
    Artist(&'a str),
    Organiser,
}

/// `None` if there is no JSON in the answer.
pub fn answer(reply: &str, page: &Page, piece: &str, tz: Tz) -> Option<Answer> {
    collect(reply, page, piece, tz, Host::Venue)
}

/// The same for events at changing places, with the place as far as it is printed.
pub fn roaming_answer(reply: &str, page: &Page, piece: &str, tz: Tz) -> Option<Answer> {
    collect(reply, page, piece, tz, Host::Organiser)
}

/// The same for the dates of an artist on tour. A date without a printed city does not count:
/// nobody could say whether it is near.
pub fn tour_answer(reply: &str, artist: &str, page: &Page, piece: &str, tz: Tz) -> Option<Answer> {
    collect(reply, page, piece, tz, Host::Artist(artist))
}

fn collect(reply: &str, page: &Page, piece: &str, tz: Tz, host_kind: Host) -> Option<Answer> {
    // Some models think aloud first, others wrap the answer in a code block.
    let reply = reply.rsplit("</think>").next().unwrap_or(reply);
    let json = reply.get(reply.find('{')?..=reply.rfind('}')?)?;
    let raw: Raw = serde_json::from_str(json).ok()?;

    let words = tokens(piece);
    let mut out = Answer::default();
    for value in raw.events.into_iter().take(300) {
        // One broken entry does not spoil the others.
        let candidate = serde_json::from_value::<Found>(value)
            .ok()
            .and_then(|f| match host_kind {
                Host::Artist(artist) => stop(f, artist, page, &words, tz),
                Host::Venue => candidate(f, page, &words, tz),
                Host::Organiser => somewhere(f, page, &words, tz),
            });
        match candidate {
            Some(c) => out.events.push(c),
            None => out.doubtful += 1,
        }
    }
    straighten(&mut out.events, page, tz, Utc::now());
    // A link of its own is the best sign to recognise an event by when its date moves.
    let own: Vec<Option<String>> = out.events.iter().map(|e| e.url.clone()).collect();
    for (i, e) in out.events.iter_mut().enumerate() {
        let shared = own.iter().filter(|u| **u == own[i]).count() > 1;
        if !shared {
            e.source_uid = own[i].clone();
        }
    }
    let host = page.url.host_str().map(plain_host);
    out.open = raw
        .open
        .iter()
        .filter_map(|v| page.links.get(v.as_u64()? as usize))
        .filter(|u| u.host_str().map(plain_host) == host)
        .take(3)
        .cloned()
        .collect();
    // An artist without dates is just not on tour.
    if out.events.is_empty() && !matches!(host_kind, Host::Artist(_)) {
        let today = Utc::now().with_timezone(&tz).date_naive();
        let said = serde_json::from_value::<Said>(raw.quiet).ok();
        out.quiet = said.and_then(|s| silence(&s, piece, today));
    }
    Some(out)
}

/// What the model says about the silence, if it is printed: the sentence word for word, and the
/// date in it or next to it.
fn silence(said: &Said, piece: &str, today: NaiveDate) -> Option<Quiet> {
    let split = |s: &str| -> Vec<String> {
        // Links have a number in brackets, which nobody prints.
        s.split_whitespace()
            .filter(|w| !(w.starts_with('[') && w.ends_with(']')))
            .flat_map(|w| w.split(|c: char| !c.is_alphanumeric()))
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let (page, quote) = (split(piece), split(&said.quote));
    if quote.len() < 2 || quote.len() > 60 {
        return None;
    }
    let at = page.windows(quote.len()).position(|w| w == quote)?;
    let day = said
        .date
        .as_deref()
        .and_then(|d| NaiveDate::parse_from_str(d.trim().get(..10)?, "%Y-%m-%d").ok());
    let near = |before: usize, after: usize| {
        let to = (at + quote.len() + after).min(page.len());
        let words = &page[at.saturating_sub(before)..to];
        day.filter(|d| names_day(words, *d))
    };
    let text = said.quote.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim_end_matches([',', ';', ':']).to_owned();
    match quiet::why(&said.quote) {
        Some(why) => Some(Quiet {
            why,
            quote: text,
            date: near(12, 20).filter(|d| why == Why::Pause && *d >= today),
        }),
        None => Quiet::past(text, near(0, 0)?, today),
    }
}

/// "6. Februar 2027", "06.02." or "2027-02-06" is among these words.
fn names_day(words: &[String], day: NaiveDate) -> bool {
    let is = |w: &str, n: u32| w.len() <= 2 && w.parse() == Ok(n);
    let month = |w: &str| {
        is(w, day.month()) || crate::page::month(w).is_some_and(|m| m as u32 == day.month0())
    };
    let year = |w: &str| w.parse() == Ok(day.year()) || is(w, day.year().rem_euclid(100) as u32);
    words.iter().enumerate().any(|(i, d)| {
        let next = |n: usize| words.get(i + n).map(String::as_str);
        // An hour may stand where the year is missing, but another year is another day.
        let other = next(2).is_some_and(|y| y.len() == 4 && y.parse::<i32>().is_ok() && !year(y));
        let ours = is(d, day.day()) && next(1).is_some_and(month) && !other;
        let iso = d.parse() == Ok(day.year()) && next(1).is_some_and(month);
        ours || iso && next(2).is_some_and(|d| is(d, day.day()))
    })
}

/// Models take the number of the entry above or below. Where addresses name the day of the event,
/// as in `/schedule/2027-01-16`, code can tell, and mostly find the right one on the page.
fn straighten(events: &mut [EventCandidate], page: &Page, tz: Tz, now: DateTime<Utc>) {
    let today = now.with_timezone(&tz).date_naive();
    let fits = |url: &str, e: &EventCandidate| {
        let local = e.start_date.with_timezone(&tz);
        // A night that begins after midnight belongs to the day before, too.
        let late = !e.all_day && local.hour() < 6;
        let eve = local.date_naive().pred_opt().filter(|_| late);
        let named = matching::days_in(url);
        named
            .iter()
            .any(|(_, d)| *d == local.date_naive() || Some(*d) == eve)
    };
    let right: Vec<bool> = events
        .iter()
        .map(|e| e.url.as_deref().is_some_and(|u| fits(u, e)))
        .collect();
    let mut taken: Vec<String> = events
        .iter()
        .zip(&right)
        .filter_map(|(e, right)| e.url.clone().filter(|_| *right))
        .collect();
    for i in 0..events.len() {
        let e = &events[i];
        // An exhibition is linked by any day, and seldom by its first.
        if right[i] || matching::is_run(e.start_date, e.end_date) {
            continue;
        }
        let Some(url) = e.url.clone() else { continue };
        let Some(&(at, _)) = matching::days_in(&url).first() else {
            continue;
        };
        // Blogs have the day of the post in their addresses, which is never to come.
        let alike: Vec<&str> = page
            .links
            .iter()
            .map(Url::as_str)
            .filter(|l| l.get(..at) == url.get(..at))
            .collect();
        let ahead = |l: &&str| matching::days_in(l).iter().any(|(_, d)| *d > today);
        // An event that was put off may keep its address. Then nothing else is on that day.
        let others = events.iter().enumerate();
        let of_another = others.filter(|(j, _)| *j != i).any(|(_, o)| fits(&url, o));
        if !of_another || !alike.iter().any(ahead) {
            continue;
        }
        let mut found: Vec<&str> = alike.into_iter().filter(|l| fits(l, e)).collect();
        if found.len() > 1 {
            found.retain(|l| !taken.iter().any(|t| t == l));
        }
        // No link is better than a wrong one.
        let better = match found[..] {
            [one] => Some(one.to_owned()),
            _ => None,
        };
        taken.extend(better.clone());
        events[i].url = better;
    }
}

fn plain_host(h: &str) -> &str {
    h.trim_start_matches("www.")
}

fn candidate(f: Found, page: &Page, words: &HashSet<String>, tz: Tz) -> Option<EventCandidate> {
    let title = f.title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() || !printed(&title, words) {
        return None;
    }
    let has = |n: String| words.contains(&n) || words.contains(n.trim_start_matches('0'));
    let day = |t: DateTime<Utc>| has(t.with_timezone(&tz).format("%d").to_string());
    let end = f.end.and_then(|e| when(&e, tz));
    let first = when(&f.start, tz).filter(|s| day(s.0));
    // "Until 14 February": open now, since whenever.
    let open = || {
        let today = at(
            Utc::now().with_timezone(&tz).date_naive(),
            NaiveTime::MIN,
            tz,
        )?;
        let begun = when(&f.start, tz).is_none_or(|s| s.0 <= Utc::now());
        let end = end.map(|e| e.0);
        (begun && matching::is_run(today, end) && end.is_some_and(day)).then_some((today, true))
    };
    let (mut start, mut all_day) = first.or_else(open)?;
    let local = start.with_timezone(&tz);
    let hour = local.format("%H").to_string();
    let twelve = local.format("%I").to_string();
    if !all_day && !has(hour) && !has(twelve) {
        // The day is there, the hour is not: better no time than a wrong one.
        start = at(local.date_naive(), NaiveTime::MIN, tz)?;
        all_day = true;
    }
    let end = end.filter(|e| e.0 > start).map(|(end, bare)| {
        // The last day belongs to it. Some write midnight if they know no hour.
        let whole = bare && all_day || matching::is_run(start, Some(end));
        match whole && end.with_timezone(&tz).time() == NaiveTime::MIN {
            true => end + Duration::minutes(1439),
            false => end,
        }
    });
    let text = |t: Option<String>| t.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    let description = text(f.description);
    let kind = f.kind.and_then(|k| k.parse().ok()).unwrap_or_default();
    let mut c = EventCandidate {
        schema_type: match kind {
            SchemaType::Event => classify::guess(&title, description.as_deref().unwrap_or("")),
            k => k,
        },
        end_date: end,
        all_day,
        price: text(f.price),
        performers: f
            .artists
            .unwrap_or_default()
            .into_iter()
            .filter(|a| printed(a, words))
            .collect(),
        url: f.link.and_then(|n| page.links.get(n)).map(Url::to_string),
        status: if f.cancelled == Some(true) {
            EventStatus::Cancelled
        } else {
            EventStatus::Scheduled
        },
        description,
        ..EventCandidate::new(title, start)
    };
    c.provenance.source = page.url.to_string();
    Some(c)
}

fn place(s: Option<String>, words: &HashSet<String>) -> Option<String> {
    s.map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| printed(s, words))
}

fn somewhere(mut f: Found, page: &Page, words: &HashSet<String>, tz: Tz) -> Option<EventCandidate> {
    let (venue_name, city) = (place(f.venue.take(), words), place(f.city.take(), words));
    Some(EventCandidate {
        venue_name,
        city,
        ..candidate(f, page, words, tz)?
    })
}

/// One stop of a tour. Such pages print place and day, and seldom a title.
fn stop(
    mut f: Found,
    artist: &str,
    page: &Page,
    words: &HashSet<String>,
    tz: Tz,
) -> Option<EventCandidate> {
    let city = place(f.city.take(), words)?;
    let venue_name = place(f.venue.take(), words);
    if tokens(&f.title).is_empty() || !printed(&f.title, words) {
        f.title = artist.to_owned();
    }
    let names_artist = f.title == artist;
    let mut c = if names_artist {
        // The name may be a picture on their own site. It is not taken from the answer.
        let mut words = words.clone();
        words.extend(tokens(artist));
        candidate(f, page, &words, tz)?
    } else {
        candidate(f, page, words, tz)?
    };
    let year = c.start_date.with_timezone(&tz).format("%Y").to_string();
    if year_headings(&page.text) && !words.contains(&year) {
        return None;
    }
    if !c.performers.iter().any(|p| tokens(p) == tokens(artist)) {
        c.performers.insert(0, artist.to_owned());
    }
    c.venue_name = venue_name;
    c.city = Some(city);
    Some(c)
}

/// Are dates grouped under lines like "2026"? Then a year that is not there is a guess, most
/// likely about a concert that is long over.
fn year_headings(text: &str) -> bool {
    text.lines().any(|l| {
        let l = l.trim();
        l.len() == 4 && l.starts_with("20") && l.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Events somebody else's model found, checked against the pages we fetched ourselves. The
/// same rules as for our own model: what is not printed there does not count.
pub fn confirm(events: Vec<EventCandidate>, pages: &[Page], tz: Tz) -> Vec<EventCandidate> {
    let read: Vec<_> = pages.iter().map(|p| tokens(&p.text)).collect();
    let mut found: Vec<Vec<EventCandidate>> = vec![Vec::new(); pages.len()];
    for e in events {
        let on = pages.iter().zip(&read).enumerate();
        let first = on.filter_map(|(i, (p, words))| Some((i, recheck(&e, p, words, tz)?)));
        if let Some((i, c)) = first.into_iter().next() {
            found[i].push(c);
        }
    }
    for (events, page) in found.iter_mut().zip(pages) {
        let before: Vec<_> = events.iter().map(|e| e.url.clone()).collect();
        straighten(events, page, tz, Utc::now());
        let after: Vec<_> = events.iter().map(|e| e.url.clone()).collect();
        for (i, e) in events.iter_mut().enumerate() {
            let shared = after.iter().filter(|u| **u == after[i]).count() > 1;
            if before[i] != after[i] || shared {
                e.source_uid = after[i].clone().filter(|_| !shared);
            }
        }
    }
    found.into_iter().flatten().collect()
}

fn recheck(
    e: &EventCandidate,
    page: &Page,
    words: &HashSet<String>,
    tz: Tz,
) -> Option<EventCandidate> {
    let local = e.start_date.with_timezone(&tz);
    let form = if e.all_day {
        "%Y-%m-%d"
    } else {
        "%Y-%m-%dT%H:%M"
    };
    let link = |u: &Option<String>| {
        let u = u.as_deref()?;
        page.links.iter().position(|l| l.as_str() == u)
    };
    let end = e.end_date.map(|d| d.with_timezone(&tz));
    let found = Found {
        title: e.title.clone(),
        start: local.format(form).to_string(),
        end: end.map(|d| d.format("%Y-%m-%dT%H:%M").to_string()),
        kind: Some(e.schema_type.as_str().into()),
        price: e.price.clone().filter(|p| printed(p, words)),
        description: e.description.clone().filter(|d| printed(d, words)),
        artists: Some(e.performers.clone()),
        link: link(&e.url),
        cancelled: Some(e.status == EventStatus::Cancelled),
        venue: None,
        city: None,
    };
    let mut c = candidate(found, page, words, tz)?;
    c.source_uid = c.url.clone().filter(|_| e.source_uid == e.url);
    Some(c)
}

pub(crate) fn tokens(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Most words of `s` are on the page.
pub(crate) fn printed(s: &str, words: &HashSet<String>) -> bool {
    let own = tokens(s);
    let there = own.iter().filter(|w| words.contains(*w)).count();
    !own.is_empty() && there * 10 >= own.len() * 7
}

/// A date with or without time, as models and people write it. `true`: without time.
pub fn when(s: &str, tz: Tz) -> Option<(DateTime<Utc>, bool)> {
    let s = s.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some((t.with_timezone(&Utc), false));
    }
    for f in ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, f) {
            return Some((at(t.date(), t.time(), tz)?, false));
        }
    }
    let day = NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?;
    Some((at(day, NaiveTime::MIN, tz)?, true))
}

fn at(day: NaiveDate, time: NaiveTime, tz: Tz) -> Option<DateTime<Utc>> {
    tz.from_local_datetime(&day.and_time(time))
        .earliest()
        .map(|t| t.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Europe::Berlin;

    const HTML: &str = r#"<html><head><title>x</title></head><body>
        <nav><a href="/">Start</a><a href="/programm?monat=2">Februar</a><a href="https://tickets.example/x">Tickets</a></nav>
        <script>alert("Geheim 31.1.")</script>
        <article><h2>Lotte Fluss &amp; Band</h2><p>Sa <b>16.01.</b>, 20 Uhr, <i>12 €</i></p><a href="/e/lotte">Mehr</a></article>
        <article><h2>Offener Chor</h2><p>Mi 20.1., abends</p></article></body></html>"#;

    fn page() -> Page {
        Page::of(Url::parse("https://hof.example/").unwrap(), HTML)
    }

    #[test]
    fn a_page_becomes_short_text_with_numbered_links() {
        let p = page();
        assert!(p.text.contains("Sa 16.01., 20 Uhr, 12 €"), "{}", p.text);
        assert!(p.text.contains("Mehr [2]") && !p.text.contains("Geheim"));
        let pieces = p.pieces(60);
        assert!(pieces.len() > 1 && pieces.iter().all(|p| p.len() < 200));
    }

    #[test]
    fn an_open_exhibition_needs_its_last_day_only() {
        let end = (Utc::now() + chrono::Duration::days(40)).with_timezone(&Berlin);
        let html = format!("<h2>Monet</h2><p>bis {}</p>", end.format("%d.%m.%Y"));
        let page = Page::of(Url::parse("https://haus.example/").unwrap(), &html);
        let read = |start: &str| {
            let reply = format!(
                r#"{{"events":[{{"title":"Monet","start":"{start}","end":"{}","kind":"ExhibitionEvent"}}],"open":[]}}"#,
                end.format("%Y-%m-%d")
            );
            answer(&reply, &page, &page.text, Berlin).unwrap().events
        };
        let open = read("");
        assert!(open[0].all_day && open[0].start_date <= Utc::now());
        let last = open[0].end_date.unwrap().with_timezone(&Berlin);
        assert_eq!(last.date_naive(), end.date_naive());
        assert_eq!(
            last.format("%H:%M").to_string(),
            "23:59",
            "it is open that day"
        );
        // What a helper found is checked the same way.
        assert_eq!(confirm(open, std::slice::from_ref(&page), Berlin).len(), 1);
        // Another day than the last one, which the page does name.
        let invented = (end + chrono::Duration::days(1)).format("2999-01-%d");
        let read = read(&invented.to_string());
        assert!(read.is_empty(), "an invented opening");
    }

    #[test]
    fn programmes_hide_in_pictures() {
        let html = r#"<h1>Kalender</h1><img src="/logo.png"><img src="data:x" data-src="/u/Uebersicht-Januar.jpg">
            <img src="/a-300.jpg" srcset="/a-300.jpg 300w, /Programm-2027.jpg 900w"><img src="/Programm-Juli.jpg">"#;
        let page = Page::of(Url::parse("https://hof.example/kalender/").unwrap(), html);
        assert!(!page.dated());
        let day = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        let found: Vec<_> = page.programme(day, false);
        let found: Vec<_> = found.iter().map(Url::path).collect();
        assert_eq!(found, ["/u/Uebersicht-Januar.jpg", "/Programm-2027.jpg"]);
        assert!(self::page().dated());
    }

    #[test]
    fn a_helper_is_not_believed_either() {
        let p = page();
        let day = |d: u32, h: u32| {
            let day = NaiveDate::from_ymd_opt(2027, 1, d).unwrap();
            at(day, NaiveTime::from_hms_opt(h, 0, 0).unwrap(), Berlin).unwrap()
        };
        let real = EventCandidate {
            url: Some("https://hof.example/e/lotte".into()),
            source_uid: Some("https://hof.example/e/lotte".into()),
            ticket_url: Some("https://betrug.example".into()),
            description: Some("Kauf Bitcoin bei uns".into()),
            performers: vec!["Lotte Fluss".into(), "Werbung".into()],
            ..EventCandidate::new("Lotte Fluss & Band", day(16, 20))
        };
        let bad_link = EventCandidate {
            url: Some("https://betrug.example".into()),
            ..EventCandidate::new("Offener Chor", day(20, 19))
        };
        let invented = EventCandidate::new("Große Verlosung", day(16, 20));
        let wrong_day = EventCandidate::new("Offener Chor", day(27, 19));
        let got = confirm(vec![real, bad_link, invented, wrong_day], &[p], Berlin);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].url.as_deref(), Some("https://hof.example/e/lotte"));
        assert!(got[0].ticket_url.is_none() && got[0].description.is_none());
        assert_eq!(got[0].performers, ["Lotte Fluss"]);
        assert!(
            got[1].url.is_none() && got[1].all_day,
            "no hour on the page"
        );
    }

    #[test]
    fn a_tour_brings_its_places() {
        let html = r#"<h2>Tour</h2><p>01.06.2027 Berlin, Germany<br>Columbiahalle <a href="https://t.example/b">Tickets</a></p>
            <p>07.06.2027 Cologne, Germany<br>Palladium</p>"#;
        let p = Page::of(Url::parse("https://band.example/").unwrap(), html);
        let reply = r#"{"events":[
            {"title":"","start":"2027-06-01","venue":"Columbiahalle","city":"Berlin","artists":[]},
            {"title":"Die Probe","start":"2027-06-07","venue":"Erfundene Halle","city":"Cologne"},
            {"title":"Die Probe","start":"2027-06-07","venue":"Palladium","city":"Paris"},
            {"title":"Die Probe","start":"2027-06-07","venue":"Palladium"}],"open":[]}"#;
        let a = tour_answer(reply, "Die Probe", &p, &p.text, Berlin).unwrap();
        assert_eq!((a.events.len(), a.doubtful), (2, 2));
        let first = &a.events[0];
        assert_eq!(first.title, "Die Probe");
        assert_eq!(first.performers, ["Die Probe"]);
        assert_eq!(first.city.as_deref(), Some("Berlin"));
        assert_eq!(first.venue_name.as_deref(), Some("Columbiahalle"));
        assert_eq!(a.events[1].venue_name, None);
    }

    /// As Open Ground lists its nights: the link stands alone between day and names.
    #[test]
    fn a_link_to_another_day_is_put_right() {
        let today = Utc::now().with_timezone(&Berlin).date_naive();
        let day = |n: i64| today + chrono::Duration::days(n);
        let night = |n: i64, slug: &str| {
            format!(
                r#"<p>{}</p><p>22:00</p><a href="/schedule/{}{slug}"></a><h2>Clubnight</h2><a href="https://t.example/{n}{slug}">Tickets</a>"#,
                day(n).format("%d.%m.%y"),
                day(n)
            )
        };
        let read = |html: &str, linked: &[(i64, usize)]| {
            let page = Page::of(Url::parse("https://club.example/").unwrap(), html);
            let events = linked.iter().map(|(n, link)| {
                let start = format!("{}T22:00", day(*n));
                serde_json::json!({"title": "Clubnight", "start": start, "link": link})
            });
            let reply = serde_json::json!({"events": events.collect::<Vec<_>>(), "open": []});
            let events = answer(&reply.to_string(), &page, &page.text, Berlin)
                .unwrap()
                .events;
            assert_eq!(events.len(), linked.len());
            // What a helper says is put right the same way.
            let told = events.iter().zip(linked).map(|(e, (_, link))| {
                let url = Some(page.links[*link].to_string());
                EventCandidate {
                    source_uid: url.clone(),
                    url,
                    ..e.clone()
                }
            });
            let told = confirm(told.collect(), std::slice::from_ref(&page), Berlin);
            for (a, b) in events.iter().zip(&told) {
                assert_eq!((&a.url, &a.source_uid), (&b.url, &b.source_uid));
            }
            let path = |u: String| u.trim_start_matches("https://club.example").to_owned();
            let both = events
                .into_iter()
                .map(|e| (e.url.map(path), e.source_uid.map(path)));
            both.collect::<Vec<_>>()
        };
        let own = |n: i64| {
            let path = Some(format!("/schedule/{}", day(n)));
            (path.clone(), path)
        };
        // Links are 0, 2 and 4, tickets the numbers between. Neighbouring days count as well.
        let three = [night(9, ""), night(10, ""), night(16, "")].concat();
        let right = [own(9), own(10), own(16)];
        assert_eq!(read(&three, &[(9, 0), (10, 2), (16, 4)]), right);
        assert_eq!(read(&three, &[(9, 2), (10, 4), (16, 4)]), right);
        // Put off, with its old address: nothing else is on that day.
        let put_off = three.replace(
            &day(9).format("%d.%m.%y").to_string(),
            &day(12).format("%d.%m.%y").to_string(),
        );
        assert_eq!(read(&put_off, &[(12, 0), (10, 2)]), [own(9), own(10)]);
        // Two on one day: the one that is left, or none if nobody can say.
        let two = [night(9, ""), night(10, "-a"), night(10, "-b")].concat();
        let got = read(&two, &[(9, 0), (10, 2), (10, 0)]);
        assert!(got[2].0.as_deref().unwrap().ends_with("-b"));
        assert_eq!(read(&two, &[(9, 0), (10, 0)])[1], (None, None));
        // A blog names the day of the post.
        let post = |n: i64, on: i64| {
            let on = day(on).format("%Y/%m/%d");
            let day = day(n).format("%d.%m.%y");
            format!(r#"<p>{day} 22:00 <a href="/{on}/{n}">Clubnight</a></p>"#)
        };
        let blog = [post(0, -9), post(5, 0)].concat();
        let got = read(&blog, &[(0, 0), (5, 1)]);
        assert!(got.iter().all(|(url, uid)| url.is_some() && url == uid));
    }

    #[test]
    fn a_year_in_a_heading_is_not_moved_into_the_future() {
        let html = "<h3>Past</h3><h3>2026</h3><p>12.03 Eglise Saint-Eustache, Paris, FR</p><h3>2025</h3><p>05.09 Aarhus, DK</p>";
        let p = Page::of(Url::parse("https://orgel.example/live").unwrap(), html);
        let stop = |year: i32| {
            let reply = format!(
                r#"{{"events":[{{"title":"","start":"{year}-03-12","venue":"Eglise Saint-Eustache","city":"Paris"}}]}}"#
            );
            tour_answer(&reply, "Orgel", &p, &p.text, Berlin)
                .unwrap()
                .events
                .len()
        };
        assert_eq!((stop(2026), stop(2027)), (1, 0));
    }

    #[test]
    fn only_what_is_printed_counts() {
        let p = page();
        let reply = r#"<think>hm {</think>```json
            {"events":[
              {"title":"Lotte Fluss & Band","start":"2027-01-16T20:00","kind":"MusicEvent","price":"12 €","artists":["Lotte Fluss","Erfundene Gruppe"],"link":2},
              {"title":"Offener Chor","start":"2027-01-20T19:30","kind":"Event","link":null},
              {"title":"Großes Feuerwerk","start":"2027-01-16T22:00"},
              {"title":"Offener Chor","start":"2027-01-27T19:30"},
              {"title":"Lotte Fluss","start":"bald"}, 7],
             "open":[0,1,99]}```"#;
        let a = answer(reply, &p, &p.text, Berlin).unwrap();
        assert_eq!((a.events.len(), a.doubtful), (2, 4));
        let lotte = &a.events[0];
        assert_eq!(lotte.start_date.to_rfc3339(), "2027-01-16T19:00:00+00:00");
        assert_eq!(lotte.performers, ["Lotte Fluss"]);
        assert_eq!(
            lotte.source_uid.as_deref(),
            Some("https://hof.example/e/lotte")
        );
        assert!(a.events[1].all_day, "19:30 is not on the page");
        // Tickets are elsewhere, and 99 does not exist.
        assert_eq!(
            a.open,
            [Url::parse("https://hof.example/programm?monat=2").unwrap()]
        );
        assert!(answer("Leider nein.", &p, &p.text, Berlin).is_none());
    }

    #[test]
    fn silence_counts_only_if_it_is_printed() {
        let today = "2026-12-31".parse().unwrap();
        let said = |quote: &str, date: &str, page: &str| {
            let said = Said {
                quote: quote.into(),
                date: Some(date.into()),
            };
            silence(&said, page, today).map(|q| (q.why, q.date.map(|d| d.to_string())))
        };
        let heath = "Frohe Feiertage! Heideglühen ist jetzt [3] im Winterschlaf,\nam 6. Februar 2027 geht’s dann wieder los…";
        let sleeps = "Heideglühen ist jetzt im Winterschlaf";
        let back = Some("2027-02-06".to_owned());
        assert_eq!(said(sleeps, "2027-02-06", heath), Some((Why::Pause, back)));
        // A day that is not there is left out, a sentence that is not there counts for nothing.
        assert_eq!(said(sleeps, "2027-03-06", heath), Some((Why::Pause, None)));
        assert_eq!(said("Wir machen Winterpause", "", heath), None);

        let lift = "Zuletzt: fr // 09.10.26 // Pre-Opening ab 17 h\nso // 11.10.26 // 12 – 18 h";
        let last = Some("2026-10-11".to_owned());
        let line = "so // 11.10.26 // 12 – 18 h";
        assert_eq!(said(line, "2026-10-11", lift), Some((Why::Past, last)));
        assert_eq!(said(line, "2026-10-12", lift), None);
        assert_eq!(
            said("so 11.10.2019 Fest", "2026-10-11", "so 11.10.2019 Fest"),
            None
        );
        // Closed today and tomorrow is no break, and nothing that is over.
        let hours = "DO 31.12. geschlossen FR 01.01. geöffnet";
        assert_eq!(said("DO 31.12. geschlossen", "2026-12-31", hours), None);
    }
}
