//! Runs declarative recipes (CSS selectors and field mappings) against web pages.
//!
//! Recipes never contain code (ADR 0006). See `recipes/README.md` for the format. The recipes
//! of this repository are part of the program: [`built_in`].

pub mod draft;
mod when;

use chrono::{NaiveDate, Utc};
use chrono_tz::Tz;
use happenings_core::{classify, web_url, EventCandidate, EventStatus, SchemaType, Slot};
use happenings_extract_ical::Ical;
use happenings_extract_jsonld::JsonLd;
use happenings_plugin_api::{Context, Extractor, PluginError};
use rust_embed::Embed;
use scraper::{node::Node, ElementRef, Html, Selector};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use url::Url;

/// Only the recipes; pages and expected events are for the tests.
#[derive(Embed)]
#[folder = "../../recipes"]
#[include = "*/recipe.toml"]
struct Folder;

/// Entries of one page that are looked at. Some show their archive, too.
const MOST: usize = 2000;

/// The recipes this program came with. One that is broken is left out; the tests find it.
pub fn built_in() -> Vec<Recipe> {
    Folder::iter()
        .filter_map(|path| Folder::get(&path))
        .filter_map(|file| Recipe::parse(std::str::from_utf8(&file.data).ok()?).ok())
        .collect()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    recipe: Head,
    css: Option<Css>,
    lineup: Option<Lineup>,
    #[serde(default)]
    kinds: HashMap<String, String>,
    #[serde(default)]
    defaults: Defaults,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    id: String,
    version: String,
    source_url: String,
    strategy: Strategy,
    saved: NaiveDate,
    #[serde(default)]
    also_for: Vec<String>,
    #[serde(default)]
    instead_of: Vec<String>,
    #[serde(default)]
    more_pages: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Strategy {
    Ical,
    Jsonld,
    Css,
}

/// The table `[css]`: where in the page things are.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Css {
    item: String,
    title: Places,
    start: Places,
    time: Option<Places>,
    end: Option<Places>,
    doors: Option<Places>,
    url: Option<Places>,
    ticket_url: Option<Places>,
    price: Option<Places>,
    description: Option<Places>,
    artists: Option<Places>,
    artists_separator: Option<String>,
    venue: Option<Places>,
    city: Option<Places>,
    kind: Option<Places>,
    cancelled: Option<Places>,
}

/// The table `[lineup]`: who plays when, on the pages of single events (ADR 0072).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lineup {
    /// How the paths of these pages begin.
    pages: String,
    /// One floor or stage with its sets. Without it, the whole page is one.
    group: Option<String>,
    stage: Option<Places>,
    item: String,
    /// Only its own words, not those of the elements inside.
    name: Places,
    label: Option<Places>,
    start: Option<Places>,
    end: Option<Places>,
}

/// The same, with its selectors understood.
#[derive(Debug, Clone)]
struct Sets {
    group: Selector,
    item: Selector,
    of: Lineup,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Defaults {
    venue: Option<String>,
    schema_type: Option<String>,
}

/// One place, or several of which the first that says something counts.
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "OneOrMore")]
struct Places(Vec<Place>);

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMore {
    One(String),
    More(Vec<String>),
}

/// `selector` or `selector@attribute`.
#[derive(Debug, Clone)]
struct Place {
    selector: Selector,
    attribute: Option<String>,
}

fn select(css: &str) -> Result<Selector, String> {
    Selector::parse(css).map_err(|e| format!("{css}: {e}"))
}

impl TryFrom<OneOrMore> for Places {
    type Error = String;

    fn try_from(places: OneOrMore) -> Result<Self, String> {
        let list = match places {
            OneOrMore::One(p) => vec![p],
            OneOrMore::More(l) => l,
        };
        let place = |p: String| {
            // An @ can also be inside of a selector: a[href*="@"].
            let named = |a: &str| {
                let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
                !a.is_empty() && a.bytes().all(plain)
            };
            let (css, attribute) = match p.rsplit_once('@').filter(|(_, a)| named(a)) {
                Some((css, a)) => (css, Some(a.to_owned())),
                None => (p.as_str(), None),
            };
            Ok(Place {
                selector: select(css)?,
                attribute,
            })
        };
        list.into_iter()
            .map(place)
            .collect::<Result<_, _>>()
            .map(Places)
    }
}

impl Places {
    /// Everything the first place with something to say holds. The entry itself counts, too.
    fn all(&self, item: ElementRef) -> Vec<String> {
        self.words(item, text)
    }

    fn words(&self, item: ElementRef, text: fn(ElementRef) -> String) -> Vec<String> {
        let read = |p: &Place| -> Vec<String> {
            let own = p.selector.matches(&item).then_some(item);
            own.into_iter()
                .chain(item.select(&p.selector))
                .filter_map(|e| match &p.attribute {
                    Some(a) => e.value().attr(a).map(tidy),
                    None => Some(text(e)),
                })
                .filter(|t| !t.is_empty())
                .collect()
        };
        self.0
            .iter()
            .map(read)
            .find(|l| !l.is_empty())
            .unwrap_or_default()
    }

    fn first(&self, item: ElementRef) -> Option<String> {
        self.all(item).into_iter().next()
    }

    /// Is any of them there, with or without text?
    fn there(&self, item: ElementRef) -> bool {
        self.0
            .iter()
            .any(|p| p.selector.matches(&item) || item.select(&p.selector).next().is_some())
    }
}

/// A recipe that can be run: read, checked, all selectors understood.
#[derive(Debug, Clone)]
pub struct Recipe {
    head: Head,
    css: Option<(Selector, Css)>,
    lineup: Option<Sets>,
    /// In lower case.
    kinds: HashMap<String, SchemaType>,
    venue: Option<String>,
    schema_type: Option<SchemaType>,
    source: Url,
    also_for: HashSet<String>,
    instead_of: HashSet<String>,
    more_pages: Vec<Url>,
}

impl Recipe {
    pub fn parse(toml: &str) -> Result<Recipe, PluginError> {
        let refuse = |why: String| PluginError::Manifest(why);
        let file: File = toml::from_str(toml).map_err(|e| refuse(e.to_string()))?;
        let head = file.recipe;
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
        if head.id.is_empty() || head.id.len() > 60 || !head.id.bytes().all(plain) {
            return Err(refuse("id needs a-z, 0-9 and hyphens, at most 60".into()));
        }
        if head.version.is_empty() || head.version.len() > 20 {
            return Err(refuse("version is missing or too long".into()));
        }
        if (head.strategy == Strategy::Css) != file.css.is_some() {
            return Err(refuse(
                "[css] belongs to strategy \"css\", and only there".into(),
            ));
        }
        let address = |a: &String| {
            Url::parse(a)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
                .ok_or_else(|| refuse(format!("{a} is no web address")))
        };
        let keys = |l: &[String]| -> Result<_, PluginError> {
            l.iter().map(|a| Ok(key(&address(a)?))).collect()
        };
        let kind = |k: &String| {
            k.parse::<SchemaType>()
                .map_err(|_| refuse(format!("there is no type {k}")))
        };
        let css = file
            .css
            .map(|c| Ok((select(&c.item).map_err(refuse)?, c)))
            .transpose()?;
        let lineup = file
            .lineup
            .map(|l| {
                if !l.pages.starts_with('/') || l.pages.len() < 2 {
                    return Err(refuse(
                        "pages needs the start of a path, like /event/".into(),
                    ));
                }
                Ok(Sets {
                    group: select(l.group.as_deref().unwrap_or(":root")).map_err(refuse)?,
                    item: select(&l.item).map_err(refuse)?,
                    of: l,
                })
            })
            .transpose()?;
        let source = address(&head.source_url)?;
        let more = head.more_pages.iter().map(address);
        let more_pages = more.collect::<Result<Vec<Url>, _>>()?;
        // One host has one robots.txt, and more than a few pages are a crawl.
        if more_pages.len() > 3 || more_pages.iter().any(|u| u.host() != source.host()) {
            return Err(refuse("more_pages are at most 3, on the same host".into()));
        }
        Ok(Recipe {
            more_pages,
            css,
            lineup,
            kinds: file
                .kinds
                .iter()
                .map(|(word, k)| Ok((word.to_lowercase(), kind(k)?)))
                .collect::<Result<_, PluginError>>()?,
            venue: file.defaults.venue,
            schema_type: file.defaults.schema_type.as_ref().map(kind).transpose()?,
            source,
            also_for: keys(&head.also_for)?,
            instead_of: keys(&head.instead_of)?,
            head,
        })
    }

    /// Lower case letters, digits and hyphens; also the name of its folder.
    pub fn id(&self) -> &str {
        &self.head.id
    }

    pub fn version(&self) -> &str {
        &self.head.version
    }

    /// The day its test page was saved.
    pub fn saved(&self) -> NaiveDate {
        self.head.saved
    }

    /// The page it was written for.
    pub fn source(&self) -> &Url {
        &self.source
    }

    /// Other parts of the same programme, built the same way and read with it.
    pub fn more_pages(&self) -> &[Url] {
        &self.more_pages
    }

    /// Which page to open for this address, if the recipe is meant for it.
    pub fn page_for(&self, address: &Url) -> Option<Url> {
        let asked = key(address);
        if asked == key(&self.source) || self.instead_of.contains(&asked) {
            return Some(self.source.clone());
        }
        self.also_for.contains(&asked).then(|| address.clone())
    }

    /// Where the pages of single events begin, if the recipe reads their line-up.
    pub fn event_pages(&self) -> Option<Url> {
        self.source.join(&self.lineup.as_ref()?.of.pages).ok()
    }

    /// Is this the page of an event whose line-up it reads?
    pub fn has_lineup(&self, page: &Url) -> bool {
        let host = |u: &Url| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_owned())
        };
        let sets = self.lineup.as_ref();
        host(page) == host(&self.source)
            && sets.is_some_and(|s| page.path().starts_with(&s.of.pages))
    }

    /// Who plays when, and where, on the page of one event. Empty: not a page of this recipe, or
    /// nothing is there.
    pub fn lineup(&self, page: &Url, raw: &str, tz: Tz) -> Vec<Slot> {
        let Some(sets) = self.lineup.as_ref().filter(|_| self.has_lineup(page)) else {
            return Vec::new();
        };
        let doc = Html::parse_document(raw);
        let of = &sets.of;
        let mut slots = Vec::new();
        for group in doc.select(&sets.group) {
            let stage = of.stage.as_ref().and_then(|p| p.first(group));
            for item in group.select(&sets.item) {
                let Some(name) = of.name.words(item, own_text).into_iter().next() else {
                    continue;
                };
                let when = |p: &Option<Places>| when::exact(&p.as_ref()?.first(item)?, tz);
                let label = of.label.as_ref().map(|p| p.all(item).join(" · "));
                let start = when(&of.start);
                slots.push(Slot {
                    name,
                    stage: stage.clone().unwrap_or_default(),
                    label: label.unwrap_or_default(),
                    end: when(&of.end).filter(|e| start.is_some_and(|t| *e > t)),
                    start,
                });
            }
        }
        slots.truncate(Slot::MOST);
        slots
    }

    /// The same as [`Extractor::extract`] on another day: it tells the year where none is printed.
    pub fn extract_on(
        &self,
        cx: Context<'_>,
        raw: &str,
        today: NaiveDate,
    ) -> Result<Vec<EventCandidate>, PluginError> {
        let mut found = match (&self.css, self.head.strategy) {
            (Some((item, css)), _) => self.select(cx, raw, today, item, css),
            (None, Strategy::Ical) => Ical::default().extract(cx, raw)?,
            (None, _) => JsonLd.extract(cx, raw)?,
        };
        for c in &mut found {
            if c.schema_type == SchemaType::Event {
                c.schema_type = self.schema_type.unwrap_or_default();
            }
            if c.venue_name.is_none() {
                c.venue_name = self.venue.clone();
            }
        }
        Ok(found)
    }

    fn select(
        &self,
        cx: Context<'_>,
        raw: &str,
        today: NaiveDate,
        item: &Selector,
        css: &Css,
    ) -> Vec<EventCandidate> {
        let page = Html::parse_document(raw);
        let base = Url::parse(cx.source).unwrap_or_else(|_| self.source.clone());
        let mut found: Vec<EventCandidate> = page
            .select(item)
            .take(MOST)
            .filter_map(|item| self.candidate(cx, &base, today, item, css))
            .collect();
        // A link of its own is the best sign to recognise an event by when its date moves. One
        // that several entries share says nothing.
        let mut times: HashMap<String, usize> = HashMap::new();
        for url in found.iter().filter_map(|c| c.url.clone()) {
            *times.entry(url).or_default() += 1;
        }
        for c in &mut found {
            c.source_uid = c.url.clone().filter(|u| times.get(u) == Some(&1));
        }
        found
    }

    /// `None` without a title or a day.
    fn candidate(
        &self,
        cx: Context<'_>,
        base: &Url,
        today: NaiveDate,
        item: ElementRef,
        css: &Css,
    ) -> Option<EventCandidate> {
        let first = |p: &Option<Places>| p.as_ref()?.first(item);
        let link = |p: &Option<Places>| web_url(base.join(&first(p)?).ok()?.as_str());
        let title = css.title.first(item)?;

        let said = when::read(&css.start.first(item)?, today, cx.tz);
        let (day, last) = said.days?;
        let hours = first(&css.time)
            .and_then(|t| when::read(&t, today, cx.tz).hours)
            .or(said.hours);
        let start = when::at(day, hours.map_or(0, |h| h.0), cx.tz)?;
        let until = first(&css.end).map(|t| when::read(&t, day, cx.tz));
        let last_day = until.as_ref().and_then(|u| Some(u.days?.0)).or(last);
        let last_hour = until
            .and_then(|u| Some(u.hours?.0))
            .or_else(|| hours.and_then(|h| h.1));
        let end = match (last_day, last_hour) {
            (Some(d), Some(m)) => when::at(d, m, cx.tz),
            // To the end of its last day.
            (Some(d), None) => when::at(d, 24 * 60 - 1, cx.tz),
            // "22:00–06:00" ends on the next morning.
            (None, Some(m)) => {
                let over = hours.is_some_and(|h| m <= h.0);
                when::at(day, m + if over { 24 * 60 } else { 0 }, cx.tz)
            }
            (None, None) => None,
        };

        let kind = first(&css.kind).unwrap_or_default();
        let named = kind
            .split([',', '/', '|', '·'])
            .find_map(|w| self.kinds.get(&w.trim().to_lowercase()).copied());
        let artists = css.artists.as_ref().map(|p| p.all(item));
        let description = css.description.as_ref().map(|p| p.all(item).join(" · "));
        Some(EventCandidate {
            schema_type: named.unwrap_or_else(|| classify::guess(&title, &kind)),
            end_date: end.filter(|e| *e > start),
            all_day: hours.is_none(),
            door_time: first(&css.doors)
                .and_then(|t| when::at(day, when::doors(&t)?, cx.tz))
                .filter(|d| *d <= start),
            status: match css.cancelled.as_ref().is_some_and(|p| p.there(item)) {
                true => EventStatus::Cancelled,
                false => EventStatus::Scheduled,
            },
            venue_name: first(&css.venue),
            city: first(&css.city),
            description: description.filter(|d| !d.is_empty()),
            url: link(&css.url),
            ticket_url: link(&css.ticket_url),
            price: first(&css.price),
            performers: people(
                artists.unwrap_or_default(),
                css.artists_separator.as_deref(),
            ),
            ..EventCandidate::new(title, start)
        })
    }
}

impl Extractor for Recipe {
    fn id(&self) -> &'static str {
        "recipe"
    }

    fn extract(&self, cx: Context<'_>, raw: &str) -> Result<Vec<EventCandidate>, PluginError> {
        let today = Utc::now().with_timezone(&cx.tz).date_naive();
        self.extract_on(cx, raw, today)
    }
}

/// The same page, however somebody types its address.
fn key(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    let query = url.query().map(|q| format!("?{q}")).unwrap_or_default();
    format!(
        "{}{port}{}{query}",
        host.trim_start_matches("www."),
        url.path().trim_end_matches('/')
    )
}

/// Names, each once. "…" stands for those who are not known yet.
fn people(entries: Vec<String>, separator: Option<&str>) -> Vec<String> {
    let split = |e: String| -> Vec<String> {
        match separator.filter(|s| !s.is_empty()) {
            Some(s) => e.split(s).map(tidy).collect(),
            None => vec![e],
        }
    };
    let mut seen = HashSet::new();
    entries
        .into_iter()
        .flat_map(split)
        .filter(|n| n.contains(char::is_alphanumeric) && seen.insert(n.to_lowercase()))
        .collect()
}

fn tidy(s: &str) -> String {
    // Invisible characters come from copying names; they would make another artist of them.
    let visible = s.replace(['\u{200b}', '\u{feff}', '\u{ad}'], "");
    visible.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words of an element without those of the elements inside.
fn own_text(element: ElementRef) -> String {
    let words = element.children().filter_map(|c| match c.value() {
        Node::Text(t) => Some(&**t),
        _ => None,
    });
    tidy(&words.collect::<Vec<_>>().join(" "))
}

const SKIP: [&str; 5] = ["script", "style", "svg", "template", "noscript"];
/// Around these there is no gap to be seen.
const INLINE: [&str; 13] = [
    "a", "b", "strong", "i", "em", "span", "small", "time", "abbr", "sup", "sub", "mark", "u",
];

/// What people read, on one line.
fn text(element: ElementRef) -> String {
    fn walk(element: ElementRef, out: &mut String) {
        for child in element.children() {
            if let Node::Text(t) = child.value() {
                out.push_str(t);
            }
            let Some(e) = ElementRef::wrap(child) else {
                continue;
            };
            let name = e.value().name();
            if SKIP.contains(&name) {
                continue;
            }
            let gap = if INLINE.contains(&name) { "" } else { " " };
            out.push_str(gap);
            walk(e, out);
            out.push_str(gap);
        }
    }
    let mut out = String::new();
    walk(element, &mut out);
    tidy(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALL: &str = r##"
        [recipe]
        id = "hall"
        version = "1.0.0"
        source_url = "https://hall.example/programm"
        strategy = "css"
        saved = "2026-12-27"
        also_for = ["https://hall.example/en"]
        instead_of = ["https://hall.example"]
        [css]
        item = "li"
        title = ["h3", ".kind"]
        start = ".day"
        end = ".until"
        doors = ".doors"
        url = "a@href"
        price = ".price"
        artists = "b"
        kind = ".kind"
        cancelled = ".off"
        [kinds]
        Klub = "DanceEvent"
        [defaults]
        venue = "Hall"
        schema_type = "MusicEvent"
    "##;

    fn read(page: &str) -> Vec<EventCandidate> {
        let cx = Context {
            source: "https://hall.example/programm",
            tz: chrono_tz::Europe::Berlin,
        };
        let recipe = Recipe::parse(HALL).unwrap();
        recipe.extract_on(cx, page, recipe.saved()).unwrap()
    }

    #[test]
    fn an_entry_becomes_an_event() {
        let page = r#"<ul>
            <li class="off"><h3>Lotte <i>Fluss</i><br>&amp; Band</h3><svg><text>x</text></svg>
              <p class="day">Fr 8.1., Einlass 19 Uhr, Beginn 20 Uhr</p><p class="doors">Einlass 19 Uhr</p>
              <b>Lotte Fluss</b><b>…</b><b>lotte fluss</b><span class="price">12 €</span><a href="/e/1">Mehr</a></li>
            <li><h3> </h3><span class="kind">Bar, Klub</span><p class="day">9.1.</p><p class="until">12.1.</p>
              <a href="javascript:alert(1)">x</a></li>
            <li><h3>Ohne Tag</h3><p class="day">bald</p></li></ul>"#;
        let found = read(page);
        assert_eq!(found.len(), 2, "nothing without a day");
        let (a, b) = (&found[0], &found[1]);
        assert_eq!(a.title, "Lotte Fluss & Band");
        assert_eq!(a.start_date.to_rfc3339(), "2027-01-08T19:00:00+00:00");
        assert_eq!(
            a.door_time.unwrap().to_rfc3339(),
            "2027-01-08T18:00:00+00:00"
        );
        assert_eq!((a.status, a.all_day), (EventStatus::Cancelled, false));
        assert_eq!(a.performers, ["Lotte Fluss"]);
        assert_eq!(a.price.as_deref(), Some("12 €"));
        assert_eq!(a.url.as_deref(), Some("https://hall.example/e/1"));
        assert_eq!(a.source_uid, a.url);
        assert_eq!(a.schema_type, SchemaType::MusicEvent, "the default");
        assert_eq!(a.venue_name.as_deref(), Some("Hall"));

        assert_eq!(b.title, "Bar, Klub", "the next place, if one is empty");
        assert_eq!(
            (b.schema_type, b.all_day, b.status),
            (SchemaType::DanceEvent, true, EventStatus::Scheduled)
        );
        assert_eq!(
            b.end_date.unwrap().to_rfc3339(),
            "2027-01-12T22:59:00+00:00"
        );
        assert_eq!((&b.url, &b.source_uid), (&None, &None));
    }

    #[test]
    fn a_link_for_all_tells_nobody_apart() {
        let entry = |d: u32| {
            format!(r#"<li><h3>Chor</h3><i class="day">{d}.1.</i><a href="/chor">x</a></li>"#)
        };
        let found = read(&(entry(8) + &entry(15)));
        assert_eq!(found.len(), 2);
        assert!(found
            .iter()
            .all(|c| c.url.is_some() && c.source_uid.is_none()));
    }

    #[test]
    fn a_recipe_knows_its_pages() {
        let recipe = Recipe::parse(HALL).unwrap();
        let page = |a: &str| {
            recipe
                .page_for(&Url::parse(a).unwrap())
                .map(|u| u.to_string())
        };
        let own = Some("https://hall.example/programm".to_owned());
        assert_eq!(page("http://www.hall.example/programm/"), own);
        assert_eq!(page("https://hall.example/"), own);
        assert_eq!(
            page("https://hall.example/en/").as_deref(),
            Some("https://hall.example/en/")
        );
        assert_eq!(page("https://hall.example/programm?monat=2"), None);
        assert_eq!(page("https://other.example/programm"), None);
    }

    #[test]
    fn mistakes_are_named() {
        let why = |from: &str, to: &str| {
            assert!(HALL.contains(from));
            let e = Recipe::parse(&HALL.replace(from, to)).unwrap_err();
            e.to_string()
        };
        assert!(why("title = [\"h3\"", "title = [\"h3[\"").contains("h3["));
        assert!(why("price =", "prize =").contains("prize"));
        assert!(why("DanceEvent", "Tanz").contains("Tanz"));
        assert!(why("\"css\"", "\"ical\"").contains("[css]"));
        assert!(why("https://hall.example/programm", "file:///etc/passwd").contains("web address"));
        assert!(why("id = \"hall\"", "id = \"../hall\"").contains("a-z"));
    }

    #[test]
    fn other_strategies_get_the_defaults_too() {
        let toml = r#"
            [recipe]
            id = "data"
            version = "1"
            source_url = "https://hall.example/"
            strategy = "jsonld"
            saved = "2026-12-27"
            [defaults]
            venue = "Hall"
            schema_type = "MusicEvent""#;
        let page = r#"<script type="application/ld+json">{"@type":"Event","name":"Moiré",
            "startDate":"2027-01-08T20:00"}</script>"#;
        let cx = Context {
            source: "https://hall.example/",
            tz: chrono_tz::Europe::Berlin,
        };
        let found = Recipe::parse(toml).unwrap().extract(cx, page).unwrap();
        assert_eq!(found[0].venue_name.as_deref(), Some("Hall"));
        assert_eq!(found[0].schema_type, SchemaType::MusicEvent);
    }
}
