//! Reads a web address and finds out how: a recipe for this very page, a feed, data on the page,
//! event pages.
//!
//! Cheap and precise ways come first (docs/architecture.md, "Code or agent"). If none of them
//! finds anything, the model is asked (agent.rs).

use chrono::{Datelike, Duration, Utc};
use chrono_tz::Tz;
use happenings_core::quiet::Quiet;
use happenings_core::{EventCandidate, Slot};
use happenings_extract_ical::Ical;
use happenings_extract_jsonld::JsonLd;
use happenings_extract_recipe::Recipe;
use happenings_plugin_api::{Context, Extractor};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use scraper::{Html, Selector};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::net::IpAddr;
use std::time::Duration as Wait;
use texting_robots::Robot;
use url::Url;

const AGENT: &str = concat!(
    "Happenings/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/federated-happenings/happenings)"
);
const MAX_BYTES: usize = 5 * 1024 * 1024;
/// How many single event pages one run may open.
const MAX_PAGES: usize = 12;
/// How many lists of data next to a page one run may open.
const MAX_LISTS: usize = 2;
/// Pause between two requests to the same site.
pub const PAUSE: Wait = Wait::from_millis(700);

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("Eine andere Instanz liest diese Seite für dich. Das kann ein paar Stunden dauern")]
    Asked,
    #[error("Diese Seite wird gerade schon gelesen")]
    Busy,
    #[error("Das ist keine Web-Adresse")]
    Address,
    #[error("Adressen im lokalen Netz sind nicht erlaubt")]
    Private,
    #[error("Die Seite antwortet nicht ({0})")]
    Unreachable(String),
    #[error("Die Seite antwortet nicht (Status {0})")]
    Status(u16),
    #[error("Die Seite möchte nicht automatisch gelesen werden (robots.txt)")]
    Robots,
    #[error("Die Seite behält sich das automatische Auswerten vor")]
    Reserved,
    #[error("Das ist eine Datei, keine Website")]
    File,
    #[error("Die Seite ist zu groß")]
    TooLarge,
    #[error("Kein Kalender-Feed und keine Event-Daten gefunden")]
    Nothing,
    #[error("Die Seite ist ohne Browser leer. Ein Agent mit Browser kann sie lesen.")]
    Empty,
    #[error("Im Text der Seite stehen keine kommenden Termine, und sie sagt nicht, warum. Vielleicht erscheint das Programm nur im Browser. Dann kann ein Agent es lesen.")]
    Unseen,
    #[error("Das Sprachmodell hilft gerade nicht ({0})")]
    Model(String),
    /// It was never asked: it is away, or the server in front of it turned the question down.
    #[error("Das Sprachmodell hilft gerade nicht ({0})")]
    Away(String),
    #[error("{}", .0.used_up())]
    Budget(Period),
}

/// How long a number of questions has to last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Day,
    Week,
}

impl Period {
    pub fn used_up(self) -> &'static str {
        match self {
            Period::Day => "Das Tageslimit für das Sprachmodell ist erreicht",
            Period::Week => "Das Wochenbudget für das Sprachmodell ist aufgebraucht",
        }
    }
}

impl ReadError {
    /// Is this kept message about the model, not the page? Then trying again soon may help.
    pub fn is_outage(message: &str) -> bool {
        message.starts_with("Das Sprachmodell hilft gerade nicht")
    }

    /// Is this kept message about questions running out?
    pub fn is_budget(message: &str) -> bool {
        [Period::Day, Period::Week]
            .iter()
            .any(|p| message == p.used_up())
    }
}

pub type Result<T, E = ReadError> = std::result::Result<T, E>;

/// What an address gave us.
#[derive(Debug, Clone)]
pub struct Reading {
    pub candidates: Vec<EventCandidate>,
    pub extractor: &'static str,
    pub feed_url: Option<String>,
    pub raw_hash: String,
    pub site_name: Option<String>,
    /// Pages the built-in agent found events on.
    pub pages: Vec<String>,
    /// Why nothing is on, if a page says so.
    pub quiet: Option<Quiet>,
}

pub struct Reader {
    http: reqwest::Client,
    tz: Tz,
    allow_private: bool,
    /// Pages somebody has already worked out (ADR 0040).
    pub recipes: Vec<Recipe>,
}

struct Document {
    url: Url,
    body: String,
    reserved: bool,
}

impl Document {
    fn is_feed(&self) -> bool {
        self.body
            .trim_start_matches('\u{feff}')
            .trim_start()
            .starts_with("BEGIN:VCALENDAR")
    }

    /// A PDF, a picture or an archive, by its first bytes.
    fn is_file(&self) -> bool {
        let first: String = self.body.chars().take(12).collect();
        [
            "%PDF-",
            "GIF8",
            "RIFF",
            "PK\u{3}\u{4}",
            "\u{fffd}PNG",
            "\u{fffd}\u{fffd}",
        ]
        .iter()
        .any(|start| first.starts_with(start))
    }
}

impl Reader {
    pub fn new(tz: Tz, allow_private: bool) -> anyhow::Result<Self> {
        let mut builder = reqwest::Client::builder()
            .user_agent(AGENT)
            .timeout(Wait::from_secs(20))
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                if attempt.previous().len() > 5 {
                    attempt.error("too many redirects")
                } else if !allow_private && is_private_url(attempt.url()) {
                    attempt.error("redirect into the local network")
                } else {
                    attempt.follow()
                }
            }));
        if !allow_private {
            builder = builder.dns_resolver(std::sync::Arc::new(PublicOnly));
        }
        Ok(Reader {
            http: builder.build()?,
            tz,
            allow_private,
            recipes: happenings_extract_recipe::built_in(),
        })
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub async fn read(&self, address: &str) -> Result<Reading> {
        self.read_with(address, None).await
    }

    /// `own`: a recipe somebody took over for this source. It counts before ours.
    pub async fn read_with(&self, address: &str, own: Option<&Recipe>) -> Result<Reading> {
        let typed = parse_address(address)?;
        let (recipe, url) = match own {
            Some(r) => (Some(r), r.source().clone()),
            None => self.programme(typed),
        };
        if !self.allow_private && is_private_url(&url) {
            return Err(ReadError::Private);
        }
        let robots = self.robots(&url).await;
        let allowed = |u: &Url| robots.as_ref().is_none_or(|r| r.allowed(u.as_str()));
        if !allowed(&url) {
            return Err(ReadError::Robots);
        }
        let page = self.fetch(url).await?;
        if page.reserved && !page.is_feed() {
            return Err(ReadError::Reserved);
        }
        if let Some(recipe) = recipe {
            let mut found = self.extract(recipe, &page);
            if !found.is_empty() {
                // A better recipe reads an unchanged page again.
                let mut raw = format!("{}{}{}", recipe.id(), recipe.version(), page.body);
                let whole = page.url == *recipe.source();
                let more = recipe.more_pages().iter().filter(|u| whole && allowed(u));
                for url in more {
                    tokio::time::sleep(PAUSE).await;
                    // One that fails today is read next time. What we know from it stays.
                    let doc = match self.fetch(url.clone()).await {
                        Ok(doc) if !doc.reserved => doc,
                        Ok(_) => continue,
                        Err(e) => {
                            tracing::warn!("{url}: {e}");
                            continue;
                        }
                    };
                    found.extend(self.extract(recipe, &doc));
                    raw += &doc.body;
                }
                let about = (!page.is_feed()).then(|| About::of(&page));
                return self.finish(found, "recipe", None, &raw, about);
            }
            tracing::warn!(
                "{}: recipe {} finds nothing any more",
                page.url,
                recipe.id()
            );
        }
        if page.is_feed() {
            let candidates = self.extract(&Ical::default(), &page);
            return self.finish(
                candidates,
                "ical",
                Some(page.url.to_string()),
                &page.body,
                None,
            );
        }
        let about = About::of(&page);

        // The whole programme for machines says more than a calendar: performers, prices, halls.
        for list in about.lists.iter().filter(|u| allowed(u)).take(MAX_LISTS) {
            tokio::time::sleep(PAUSE).await;
            let Ok(doc) = self.fetch(list.clone()).await else {
                continue;
            };
            let found = match doc.reserved {
                true => Vec::new(),
                false => self.extract(&JsonLd, &doc),
            };
            if found.len() > 1 {
                return self.finish(found, "jsonld", None, &lasting(&doc.body), Some(about));
            }
        }

        let mut from_feeds = Vec::new();
        let mut feed_url = None;
        for feed in about.feeds.iter().filter(|u| allowed(u)).take(MAX_PAGES) {
            tokio::time::sleep(PAUSE).await;
            let Ok(doc) = self.fetch(feed.clone()).await else {
                continue;
            };
            if !doc.is_feed() {
                continue;
            }
            let found = self.extract(&Ical::default(), &doc);
            let whole = found.len() > 1;
            from_feeds.extend(found);
            if whole {
                feed_url = Some(feed.to_string());
                break;
            }
        }
        if !from_feeds.is_empty() {
            return self.finish(from_feeds, "ical", feed_url, &page.body, Some(about));
        }

        let mut found = self.extract(&JsonLd, &page);
        if found.is_empty() {
            for link in about
                .event_pages
                .iter()
                .filter(|u| allowed(u))
                .take(MAX_PAGES)
            {
                tokio::time::sleep(PAUSE).await;
                if let Ok(doc) = self.fetch(link.clone()).await {
                    if !doc.reserved {
                        found.extend(self.extract(&JsonLd, &doc));
                    }
                }
            }
        }
        if found.is_empty() {
            return Err(ReadError::Nothing);
        }
        self.finish(found, "jsonld", None, &page.body, Some(about))
    }

    /// The recipe for an address, and the page with the programme it leads to.
    fn programme(&self, typed: Url) -> (Option<&Recipe>, Url) {
        let known = |r| Some((Some(r), Recipe::page_for(r, &typed)?));
        self.recipes.iter().find_map(known).unwrap_or((None, typed))
    }

    /// Can a recipe tell who plays when on this page of an event?
    pub fn knows_lineup(&self, page: &Url) -> bool {
        self.recipes.iter().any(|r| r.has_lineup(page))
    }

    /// Who plays when, and where, if a recipe knows this page of an event.
    pub fn lineup(&self, page: &Url, body: &str) -> Vec<Slot> {
        let read = |r: &Recipe| Some(r.lineup(page, body, self.tz)).filter(|s| !s.is_empty());
        self.recipes.iter().find_map(read).unwrap_or_default()
    }

    /// One look before a venue is added: may we read this, and what is the site called?
    pub async fn glance(&self, address: &str) -> Result<Option<String>> {
        Ok(self.site(address).await?.name)
    }

    /// The page behind an address somebody typed, if we may read it.
    pub async fn site(&self, address: &str) -> Result<Site> {
        // Start pages can be too large to read or say nothing, while the programme is fine.
        let (recipe, url) = self.programme(parse_address(address)?);
        let recipe = recipe.is_some();
        if !self.allow_private && is_private_url(&url) {
            return Err(ReadError::Private);
        }
        let robots = self.robots(&url).await;
        if robots.is_some_and(|r| !r.allowed(url.as_str())) {
            return Err(ReadError::Robots);
        }
        let page = self.fetch(url).await?;
        let feed = page.is_feed();
        if page.reserved && !feed {
            return Err(ReadError::Reserved);
        }
        if page.is_file() {
            return Err(ReadError::File);
        }
        let about = About::of(&page);
        Ok(Site {
            leads: ![&about.feeds, &about.lists, &about.event_pages]
                .iter()
                .all(|l| l.is_empty()),
            recipe,
            name: about.name.filter(|_| !feed),
            url: page.url,
            body: page.body,
            feed,
        })
    }

    /// What a recipe finds on a page we have opened already.
    pub fn run_recipe(&self, recipe: &Recipe, url: &Url, body: &str) -> Vec<EventCandidate> {
        let doc = Document {
            url: url.clone(),
            body: body.to_owned(),
            reserved: false,
        };
        self.extract(recipe, &doc)
    }

    /// What the website of a page we have opened already is called.
    pub fn name_on(&self, url: &Url, body: &str) -> Option<String> {
        let doc = Document {
            url: url.clone(),
            body: body.to_owned(),
            reserved: false,
        };
        About::of(&doc).name
    }

    /// The events a page we have opened already declares for machines.
    pub fn declared(&self, url: &Url, body: &str) -> Vec<EventCandidate> {
        let doc = Document {
            url: url.clone(),
            body: body.to_owned(),
            reserved: false,
        };
        self.extract(&JsonLd, &doc)
    }

    fn extract(&self, extractor: &dyn Extractor, doc: &Document) -> Vec<EventCandidate> {
        let cx = Context {
            source: doc.url.as_str(),
            tz: self.tz,
        };
        let mut found = extractor.extract(cx, &doc.body).unwrap_or_default();
        for c in &mut found {
            c.provenance.source = doc.url.to_string();
            c.provenance.extractor = extractor.id().to_owned();
            c.provenance.raw_hash = hash(&doc.body);
        }
        found
    }

    fn finish(
        &self,
        mut candidates: Vec<EventCandidate>,
        extractor: &'static str,
        feed_url: Option<String>,
        raw: &str,
        about: Option<About>,
    ) -> Result<Reading> {
        let now = Utc::now();
        candidates.retain(|c| {
            let end = c.end_date.unwrap_or(c.start_date + Duration::hours(24));
            end >= now && c.start_date < now + Duration::days(400)
        });
        let mut seen = HashSet::new();
        // The same tour in two houses of a museum is two (ADR 0038).
        candidates.retain(|c| seen.insert((c.title.clone(), c.start_date, c.venue_name.clone())));
        candidates.sort_by_key(|c| c.start_date);
        candidates.truncate(500);
        // The week is part of the hash: series grow at their end even if the feed stays the same.
        let week = now.iso_week();
        let about = about.unwrap_or_default();
        Ok(Reading {
            candidates,
            extractor,
            feed_url,
            raw_hash: hash(&format!("{week:?}{raw}")),
            site_name: about.name,
            pages: Vec::new(),
            quiet: None,
        })
    }

    /// Plain text for the network between instances. `None`: unchanged since `etag`.
    pub async fn text(
        &self,
        address: &str,
        etag: Option<&str>,
    ) -> Result<Option<(String, Option<String>)>> {
        let url = parse_address(address)?;
        if !self.allow_private && is_private_url(&url) {
            return Err(ReadError::Private);
        }
        let mut request = self.http.get(url);
        if let Some(tag) = etag {
            request = request.header("if-none-match", tag);
        }
        let response = checked(request.send().await)?;
        if response.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(None);
        }
        let tag = response
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let bytes = body(response).await?;
        Ok(Some((String::from_utf8_lossy(&bytes).into_owned(), tag)))
    }

    /// Sends JSON and returns the answer, also with an error status: it says why.
    pub async fn post(&self, address: &str, json: String) -> Result<String> {
        let url = parse_address(address)?;
        if !self.allow_private && is_private_url(&url) {
            return Err(ReadError::Private);
        }
        let request = self
            .http
            .post(url)
            .header("content-type", "application/json")
            .body(json);
        let response = request
            .send()
            .await
            .map_err(|_| ReadError::Unreachable("keine Verbindung".into()))?;
        Ok(String::from_utf8_lossy(&body(response).await?).into_owned())
    }

    /// A page for reading events, if the site allows it.
    pub async fn allowed_page(&self, url: Url) -> Result<(Url, String)> {
        if !self.allow_private && is_private_url(&url) {
            return Err(ReadError::Private);
        }
        let robots = self.robots(&url).await;
        if robots.is_some_and(|r| !r.allowed(url.as_str())) {
            return Err(ReadError::Robots);
        }
        let doc = self.fetch(url).await?;
        if doc.reserved {
            return Err(ReadError::Reserved);
        }
        Ok((doc.url, doc.body))
    }

    /// A page as it is, for its looks (style.rs).
    pub async fn page(&self, address: &str) -> Result<(Url, String)> {
        let url = parse_address(address)?;
        if !self.allow_private && is_private_url(&url) {
            return Err(ReadError::Private);
        }
        let doc = self.fetch(url).await?;
        Ok((doc.url, doc.body))
    }

    /// A picture of a programme, if its server allows it. Often that is another server.
    pub async fn allowed_bytes(&self, url: Url) -> Result<Vec<u8>> {
        if !self.allow_private && is_private_url(&url) {
            return Err(ReadError::Private);
        }
        let robots = self.robots(&url).await;
        if robots.is_some_and(|r| !r.allowed(url.as_str())) {
            return Err(ReadError::Robots);
        }
        let response = checked(self.http.get(url).send().await)?;
        let reserved = response.headers().get("tdm-reservation");
        if reserved.is_some_and(|v| v.as_bytes() == b"1") {
            return Err(ReadError::Reserved);
        }
        body(response).await
    }

    pub async fn bytes(&self, url: &Url) -> Result<Vec<u8>> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(ReadError::Address);
        }
        if !self.allow_private && is_private_url(url) {
            return Err(ReadError::Private);
        }
        body(checked(self.http.get(url.clone()).send().await)?).await
    }

    async fn fetch(&self, url: Url) -> Result<Document> {
        let response = checked(self.http.get(url).send().await)?;
        let url = response.url().clone();
        let reserved = response
            .headers()
            .get("tdm-reservation")
            .is_some_and(|v| v.as_bytes() == b"1");
        let kind = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let bytes = body(response).await?;
        // Old sites still send Latin-1; everything else is UTF-8.
        let body = if kind.contains("iso-8859-1") || kind.contains("windows-1252") {
            bytes.iter().map(|b| char::from(*b)).collect()
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        };
        Ok(Document {
            url,
            body,
            reserved,
        })
    }

    /// `None` means there are no rules: no file, or the site cannot be asked.
    async fn robots(&self, url: &Url) -> Option<Robot> {
        let doc = self.fetch(url.join("/robots.txt").ok()?).await.ok()?;
        Robot::new("Happenings", doc.body.as_bytes()).ok()
    }
}

fn checked(r: reqwest::Result<reqwest::Response>) -> Result<reqwest::Response> {
    r.and_then(reqwest::Response::error_for_status)
        .map_err(|e| match e.status() {
            Some(s) => ReadError::Status(s.as_u16()),
            None if e.is_timeout() => ReadError::Unreachable("Zeit abgelaufen".into()),
            None => ReadError::Unreachable("keine Verbindung".into()),
        })
}

async fn body(mut response: reqwest::Response) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| broken())? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_BYTES {
            return Err(ReadError::TooLarge);
        }
    }
    Ok(bytes)
}

fn broken() -> ReadError {
    ReadError::Unreachable("Verbindung abgebrochen".into())
}

/// A page and whose it says it is.
pub struct Site {
    pub url: Url,
    pub body: String,
    pub name: Option<String>,
    /// A calendar rather than a page.
    pub feed: bool,
    /// It links to a feed, to data or to pages of events.
    pub leads: bool,
    /// Somebody has worked out how to read it.
    pub recipe: bool,
}

/// What a page says about itself and where it leads.
#[derive(Debug, Default)]
struct About {
    name: Option<String>,
    feeds: Vec<Url>,
    /// The same as data: `<link rel="alternate" type="application/json">`.
    lists: Vec<Url>,
    event_pages: Vec<Url>,
}

const EVENT_WORDS: [&str; 12] = [
    "event",
    "veranstaltung",
    "programm",
    "termin",
    "konzert",
    "kalender",
    "show",
    "ausstellung",
    "/film",
    "party",
    "lesung",
    "workshop",
];

impl About {
    fn of(doc: &Document) -> About {
        let html = Html::parse_document(&doc.body);
        let attr = |css: &str, name: &str| -> Vec<String> {
            let Ok(s) = Selector::parse(css) else {
                return Vec::new();
            };
            html.select(&s)
                .filter_map(|e| e.value().attr(name))
                .map(str::to_owned)
                .collect()
        };
        let title = Selector::parse("head title")
            .ok()
            .and_then(|s| html.select(&s).next())
            .map(|t| t.text().collect::<String>())
            .unwrap_or_default();
        let absolute = |href: &String| {
            let href = href.replacen("webcal://", "https://", 1);
            doc.url
                .join(&href)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
        };
        let mut seen = HashSet::new();
        let links = attr("a[href]", "href");
        let feeds = attr(r#"link[type="text/calendar"]"#, "href")
            .iter()
            .chain(links.iter().filter(|h| {
                let h = h.to_ascii_lowercase();
                let path = h.split(['?', '#']).next().unwrap_or_default();
                path.ends_with(".ics")
                    || h.starts_with("webcal:")
                    || h.contains("ical=1")
                    || h.contains("outlook-ical=1")
            }))
            .filter_map(absolute)
            .filter(|u| seen.insert(u.clone()))
            .collect();
        let lists = [
            r#"link[rel~="alternate"][type="application/ld+json"]"#,
            r#"link[rel~="alternate"][type="application/json"]"#,
        ]
        .iter()
        .flat_map(|css| attr(css, "href"))
        .filter_map(|h| absolute(&h))
        // Every WordPress offers each page that way, as text without dates. And whether another
        // site may be read, nobody has asked it.
        .filter(|u| u.host() == doc.url.host() && !u.as_str().contains("/wp/v2/"))
        .filter(|u| seen.insert(u.clone()))
        .collect();
        let event_pages = links
            .iter()
            .filter_map(absolute)
            .map(|mut u| {
                u.set_fragment(None);
                u
            })
            .filter(|u| {
                let path = u.path().to_ascii_lowercase();
                u.host() == doc.url.host()
                    && path.len() > doc.url.path().len()
                    && !path.ends_with(".pdf")
                    && !path.ends_with(".jpg")
                    && EVENT_WORDS.iter().any(|w| path.contains(w))
            })
            .filter(|u| seen.insert(u.clone()))
            .collect();
        About {
            name: attr(r#"meta[property="og:site_name"]"#, "content")
                .into_iter()
                .map(|s| s.trim().to_owned())
                .find(|s| !s.is_empty())
                .or_else(|| named_like(&title, doc.url.host_str()?))
                .or_else(|| signed(&title, &html)),
            feeds,
            lists,
            event_pages,
        }
    }
}

/// "Programm | LOCH" is "Programm" and "LOCH".
fn parts(title: &str) -> impl Iterator<Item = String> {
    let parts: Vec<String> = title
        .replace([':', '|', '–', '—', '·', '•', '»', '«', '→'], "|")
        .replace(" - ", "|")
        .split('|')
        .map(|part| part.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    parts.into_iter()
}

/// The part of a page's title that is the site's name: "Programm | LOCH" at loch-wuppertal.de
/// is "LOCH". Only what the address confirms, because titles say all sorts of things.
fn named_like(title: &str, host: &str) -> Option<String> {
    let plain = |s: &str| crate::pages::slug(s).replace('-', "");
    let host = host.trim_start_matches("www.");
    let host = plain(host.rsplit_once('.').map_or(host, |(name, _)| name));
    parts(title)
        .filter(|part| {
            let part = plain(part);
            part.len() >= 3 && host.len() >= 3 && (host.contains(&part) || part.contains(&host))
        })
        .max_by_key(|part| part.chars().count())
}

/// The part of a title that also signs the page: "© 2026 Staatliche Sammlungen".
fn signed(title: &str, html: &Html) -> Option<String> {
    let all = Selector::parse("body *").ok()?;
    let says = |t: scraper::ElementRef| t.text().collect::<Vec<_>>().join(" ");
    let own = |e: &scraper::ElementRef| {
        let mut texts = e.children().filter_map(|c| c.value().as_text());
        texts.any(|t| t.contains('©'))
    };
    // The name may go on after a line break, or stand beside an element with the sign alone.
    let around = |e: scraper::ElementRef| {
        let above = e.parent().and_then(scraper::ElementRef::wrap);
        [Some(says(e)), above.map(says)]
    };
    let signs: Vec<String> = html
        .select(&all)
        .filter(own)
        .flat_map(around)
        .flatten()
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|t| t.chars().count() < 120)
        .map(|t| t.to_lowercase())
        .collect();
    parts(title)
        .filter(|p| p.chars().count() > 4)
        .filter(|p| signs.iter().any(|s| s.contains(&p.to_lowercase())))
        .max_by_key(|p| p.chars().count())
}

/// A list of data without what changes with every answer, such as when it was made.
fn lasting(json: &str) -> String {
    match serde_json::from_str(json) {
        Ok(serde_json::Value::Object(mut o)) => {
            o.retain(|_, v| v.is_array() || v.is_object());
            serde_json::Value::Object(o).to_string()
        }
        _ => json.to_owned(),
    }
}

fn hash(s: &str) -> String {
    Sha256::digest(s)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// People type "hof12.de", "https://…" or paste a webcal link.
pub fn parse_address(s: &str) -> Result<Url> {
    let s = s.trim().replacen("webcal://", "https://", 1);
    // "http://nas:8080" is meant, "Programm" is a slip.
    let meant = s.contains("://");
    let s = if meant { s } else { format!("https://{s}") };
    Url::parse(&s)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .filter(|u| {
            u.host_str()
                .is_some_and(|h| meant || h.contains('.') || h == "localhost")
        })
        .ok_or(ReadError::Address)
}

pub(crate) fn is_private_url(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => is_private(ip.into()),
        Some(url::Host::Ipv6(ip)) => is_private(ip.into()),
        Some(url::Host::Domain(d)) => d == "localhost" || d.ends_with(".localhost"),
        None => true,
    }
}

pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.to_ipv4_mapped().is_some_and(|v4| is_private(v4.into()))
        }
    }
}

/// Resolves names, but only to addresses on the public internet.
pub(crate) struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let all = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let public: Vec<_> = all.filter(|a| !is_private(a.ip())).collect();
            if public.is_empty() {
                return Err("no public address".into());
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_as_people_type_them() {
        assert_eq!(
            parse_address(" hof12.de/programm ").unwrap().as_str(),
            "https://hof12.de/programm"
        );
        assert_eq!(
            parse_address("webcal://hof12.de/x.ics").unwrap().scheme(),
            "https"
        );
        assert!(parse_address("http://tal:8080").is_ok());
        assert!(parse_address("Programm").is_err());
        assert!(parse_address("Hof 12").is_err());
        assert!(parse_address("file:///etc/passwd").is_err());
    }

    #[test]
    fn the_local_network_is_off_limits() {
        for a in [
            "http://192.168.0.1/",
            "http://127.0.0.1/",
            "http://169.254.169.254/",
            "http://[::1]/",
            "http://[::ffff:10.0.0.1]/",
            "http://localhost/",
        ] {
            assert!(is_private_url(&Url::parse(a).unwrap()), "{a}");
        }
        assert!(!is_private_url(
            &Url::parse("https://93.184.216.34/").unwrap()
        ));
    }

    #[test]
    fn names_from_titles() {
        let name = |t, h| named_like(t, h).unwrap_or_default();
        assert_eq!(name("Programm | LOCH", "loch-wuppertal.de"), "LOCH");
        assert_eq!(name("Programm → LOCH", "loch-wuppertal.de"), "LOCH");
        assert_eq!(name("Die Börse - Termine", "www.dieboerse.de"), "Die Börse");
        assert_eq!(
            name("Utopiastadt – Startseite", "utopiastadt.eu"),
            "Utopiastadt"
        );
        assert_eq!(name("Herzlich willkommen", "hof12.de"), "");
        assert_eq!(name("Programm", "127.0.0.1"), "");
    }

    #[test]
    fn finds_feeds_and_event_pages() {
        let doc = Document {
            url: Url::parse("https://hof12.example/programm/").unwrap(),
            body: r##"<meta name="theme-color" content="#FF9FC6"><meta property="og:site_name" content="Hof 12">
                <a href="webcal://hof12.example/programm/?ical=1">Abo</a>
                <a href="/programm/chor/#karten">Chor</a><a href="/programm/chor/">Chor</a>
                <a href="/impressum/">Impressum</a><a href="https://other.example/event/1">x</a>"##.into(),
            reserved: false,
        };
        let a = About::of(&doc);
        assert_eq!(a.name.as_deref(), Some("Hof 12"));
        assert_eq!(a.feeds.len(), 1);
        assert_eq!(a.event_pages.len(), 1);
    }

    #[test]
    fn a_programme_for_machines_stands_in_the_head() {
        let doc = Document {
            url: Url::parse("https://halle.example/programm/").unwrap(),
            body: r#"<link rel="alternate" type="application/json" href="/wp-json/wp/v2/pages/7">
                <link rel="alternate" type="application/json+oembed" href="/wp-json/oembed/1.0/embed">
                <link rel="alternate" type="application/json" href="https://other.example/events">
                <link rel="alternate" type="application/json" href="/wp-json/api/events?lang=de">"#
                .into(),
            reserved: false,
        };
        let lists = About::of(&doc).lists;
        assert_eq!(lists.len(), 1, "{lists:?}");
        assert_eq!(lists[0].path(), "/wp-json/api/events");
        let at = |t| {
            lasting(&format!(
                r#"{{"generated":"{t}","events":[{{"name":"A"}}]}}"#
            ))
        };
        assert_eq!(at("8:00"), at("9:00"));
        assert!(at("8:00").contains("\"A\""));
    }
}
