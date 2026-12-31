//! Venues: list, detail, adding one by address, colours, reading now.

use super::events::FollowForm;
use super::mutes::{self, Hidden};
use super::series;
use super::tips::{self, Tip, Tips};
use super::{artists, feeds, html, links, return_path, slug, Page};
use crate::auth::{Curator, Me};
use crate::error::{AppError, Result};
use crate::opening::Opening;
use crate::plugins::{self, Summary};
use crate::present::{
    self, emblem, mark_style, Line, Person, Poster, Presenter, Size, Ticket, World,
};
use crate::progress::Claim;
use crate::reader::parse_address;
use crate::recognise::{self, Doubt, Seen, What};
use crate::style::{self, Style};
use crate::{houses, labels, network, schedule, taste, whereabouts, App};
use askama::Template;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use chrono::Utc;
use happenings_core::geo::{distance_km, Point};
use happenings_core::look::{self, Face};
use happenings_core::repeats::{self, key};
use happenings_core::{classify, genre};
use happenings_store::{
    Channel, City, EventRow, Origin, Role, Rules, Venue, GONE, HAND, PEER, TOUR,
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Nobody plans a journey for less.
const FAR_KM: f64 = 60.0;

/// A venue in a list.
pub struct Row {
    pub venue: Venue,
    /// Its colours, for a style attribute, and its typeface.
    pub style: String,
    pub face: &'static str,
    pub motif: String,
    /// Its logo, instead of the name: a style with its address and shape.
    pub mark: Option<String>,
    /// The longest word of the name, so that it fits.
    pub word: usize,
    pub distance: String,
    pub events: String,
    /// "So 27.12. 19:00 Yuki Arai", for those the person follows.
    pub next: String,
    pub follows: bool,
    /// "wird gerade gelesen", or that it cannot be read.
    pub state: &'static str,
}

impl Row {
    pub fn of(app: &App, show: &Presenter<'_>, channels: &[Channel], v: &Venue) -> Row {
        let person = show.person;
        let quiet = person.profile.settings.quiet;
        let follows = person.follows.venues.contains(&v.id);
        let here = show
            .world
            .events
            .iter()
            .filter(|e| e.belongs_to(&v.id))
            .filter(|e| !e.cancelled());
        let n = here.clone().count();
        let next = here.clone().find(|e| follows && !e.is_run());
        let paper = v.paper.as_deref().filter(|p| !quiet && look::is_colour(p));
        Row {
            style: colours(v, quiet),
            face: paper
                .and(v.face.as_deref())
                .and_then(|f| f.parse::<Face>().ok())
                .unwrap_or_default()
                .as_str(),
            motif: emblem(&v.name, paper, v.ink.as_deref(), quiet),
            mark: present::mark(v).filter(|_| !quiet),
            word: look::fit(&v.name).0,
            next: next
                .map(|e| {
                    let p = show.poster(e);
                    format!("{} {} {}", p.date, p.time, p.first(2))
                })
                .unwrap_or_default(),
            distance: person.km(Some(v)).map(labels::distance).unwrap_or_default(),
            events: labels::count(n, "Event", "Events"),
            follows,
            state: state(app, channels, &v.id, person.profile.role >= Role::Curator),
            venue: v.clone(),
        }
    }
}

/// A venue whose website speaks for several houses, with their signs.
struct Group {
    whole: Row,
    about: String,
    houses: Vec<Row>,
}

impl Group {
    fn of(whole: Row, houses: Vec<Row>) -> Group {
        let n = match houses.iter().all(|h| h.venue.floor) {
            true => labels::count(houses.len(), "Floor", "Floors"),
            false => labels::count(houses.len(), "Haus", "Häuser"),
        };
        Group {
            about: match whole.state {
                "" => format!("{n}, eine Website"),
                state => format!("{n}, eine Website, {state}"),
            },
            whole,
            houses,
        }
    }
}

/// Its colours for a style attribute, unless the person wants it quiet.
pub fn colours(v: &Venue, quiet: bool) -> String {
    let paper = v.paper.as_deref().filter(|p| !quiet && look::is_colour(p));
    paper.map_or(String::new(), |p| {
        let ink = look::readable_ink(p, v.ink.as_deref());
        format!("--gp:{p};--gi:{ink}")
    })
}

/// What to know about reading a venue, in a few words. Empty if all is well, or if somebody asks who
/// cannot do anything about it.
pub fn state(app: &App, channels: &[Channel], venue: &str, curator: bool) -> &'static str {
    let mut own = channels.iter().filter(|c| c.venue_id == venue);
    if own.clone().any(|c| app.progress.step(c.id).is_some()) {
        "wird gerade gelesen"
    } else if !curator {
        ""
    } else if own.clone().any(|c| c.doubt.is_some()) {
        "wartet auf eine Antwort"
    } else if own.any(|c| c.last_error.is_some()) {
        "lässt sich gerade nicht lesen"
    } else {
        ""
    }
}

/// What somebody looks for among all venues.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Search {
    q: String,
    /// A city, as in an address.
    stadt: String,
    /// So many are shown.
    mehr: usize,
}

/// Shown at once, and with every "Mehr zeigen".
const STEP: usize = 24;
/// Nobody reads on: a search finds it sooner.
const MOST: usize = 600;
/// So few need no search.
const FEW: usize = 12;
/// Cities to choose from. The others are found by their name.
const CITIES: usize = 8;
/// Museums with their houses above all others. The rest stand among them.
const GROUPS: usize = 6;

impl Search {
    /// The words, spelled as in an address: "Köln" is "koeln".
    fn words(&self) -> Vec<String> {
        self.q.split_whitespace().map(slug).collect()
    }

    fn href(&self, city: &str, more: usize) -> String {
        let mut q = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in [("q", self.q.trim()), ("stadt", city)] {
            if !value.is_empty() {
                q.append_pair(key, value);
            }
        }
        if more > 0 {
            q.append_pair("mehr", &more.to_string());
        }
        match q.finish() {
            q if q.is_empty() => "/orte".into(),
            q => format!("/orte?{q}"),
        }
    }
}

/// A city as a filter.
struct Town {
    name: String,
    href: String,
    venues: usize,
    on: bool,
}

/// The biggest first, and the chosen one in any case.
fn towns(venues: &[(f64, &Venue)], q: &Search) -> Vec<Town> {
    let mut all: HashMap<String, (&str, usize)> = HashMap::new();
    for (_, v) in venues.iter().filter(|(_, v)| !v.city.trim().is_empty()) {
        all.entry(slug(&v.city)).or_insert((&v.city, 0)).1 += 1;
    }
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by(|a, b| b.1 .1.cmp(&a.1 .1).then(a.0.cmp(&b.0)));
    let chosen = all.iter().position(|(key, _)| *key == q.stadt);
    if let Some(at) = chosen.filter(|at| *at >= CITIES) {
        let city = all.remove(at);
        all.insert(CITIES - 1, city);
    }
    all.truncate(CITIES);
    if all.len() < 2 && chosen.is_none() {
        return Vec::new();
    }
    let town = |(key, (name, venues)): (String, (&str, usize))| Town {
        on: key == q.stadt,
        name: name.to_owned(),
        // Once more takes it back.
        href: q.href(if key == q.stadt { "" } else { &key }, 0),
        venues,
    };
    all.into_iter().map(town).collect()
}

#[derive(Template)]
#[template(path = "pages/venues.html")]
struct VenuesPage {
    page: Page,
    q: String,
    city: String,
    towns: Vec<Town>,
    /// Enough of them for a search.
    many: bool,
    /// "14 Orte", if somebody looks for something.
    hits: Option<String>,
    followed: Vec<Row>,
    groups: Vec<Group>,
    others: Vec<Row>,
    /// Where to see more, and how many are left.
    more: Option<(String, usize)>,
    /// More than anybody wants to see on one page.
    too_many: bool,
    curator: bool,
    /// Worth reading.
    unread: Vec<Tip>,
    tips: Tips,
}

pub async fn list(
    State(app): State<App>,
    Me(me): Me,
    Query(q): Query<Search>,
) -> Result<Html<String>> {
    let world = World::load(&app, Some(me.id)).await?;
    let person = Person::load(&app, me).await?;
    let channels = app.store.channels().await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: None,
    };
    let row = |v: &Venue| Row::of(&app, &show, &channels, v);
    // Series have a page of their own.
    let roams: HashSet<&str> = channels
        .iter()
        .filter(|c| c.rules.roams)
        .map(|c| c.venue_id.as_str())
        .collect();
    let mut venues: Vec<(f64, &Venue)> = world
        .venues
        .values()
        .filter(|v| !roams.contains(v.id.as_str()))
        .map(|v| (person.km(Some(v)).unwrap_or(f64::MAX), v))
        .collect();
    venues.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
    let many = venues.len() > FEW;
    let words = q.words();
    let curator = person.profile.role >= Role::Curator;
    let shown = q.mehr.clamp(STEP, MOST);
    let mut out = VenuesPage {
        page: Page::scene(&app, "Orte", "orte", &person).await?,
        q: q.q.trim().to_owned(),
        towns: if many { towns(&venues, &q) } else { Vec::new() },
        city: q.stadt.clone(),
        many,
        hits: None,
        followed: Vec::new(),
        groups: Vec::new(),
        others: Vec::new(),
        more: None,
        too_many: false,
        curator,
        unread: Vec::new(),
        tips: Tips::default(),
    };
    let rest: Vec<&Venue> = if !words.is_empty() || !q.stadt.is_empty() {
        venues.retain(|(_, v)| {
            let said = slug(&format!("{} {} {} {}", v.name, v.address, v.city, v.region));
            (q.stadt.is_empty() || slug(&v.city) == q.stadt)
                && words.iter().all(|w| said.contains(w.as_str()))
        });
        out.hits = Some(match venues.len() {
            0 => "Nichts gefunden".into(),
            n => labels::count(n, "Ort", "Orte"),
        });
        venues.iter().map(|(_, v)| *v).collect()
    } else {
        let (groups, rest) = sort_out(&venues, &person);
        out.groups = groups
            .into_iter()
            .map(|(whole, houses)| Group::of(row(whole), houses.into_iter().map(row).collect()))
            .collect();
        let (followed, mut rest): (Vec<&Venue>, Vec<&Venue>) = rest
            .into_iter()
            .partition(|v| person.follows.venues.contains(&v.id));
        out.followed = followed.into_iter().map(row).collect();
        // Where something is on comes before names that are only left from last year.
        let mut on: HashSet<&str> = HashSet::new();
        for e in world.events.iter().filter(|e| !e.cancelled()) {
            on.insert(&e.venue_id);
            on.extend(e.floors.iter().map(|(id, _)| id.as_str()));
            on.extend(e.organisers.iter().map(|(id, _)| id.as_str()));
        }
        rest.sort_by_key(|v| !on.contains(v.id.as_str()));
        if curator {
            out.unread = tips::unread(&app, &show, &channels);
        }
        out.tips = tips::of(&app, &world, &person, &channels, &out.unread).await?;
        rest
    };
    let left = rest.len().saturating_sub(shown);
    if left > 0 && shown < MOST {
        out.more = Some((q.href(&q.stadt, shown + STEP), left));
    }
    out.too_many = left > 0 && shown == MOST;
    out.others = rest.into_iter().take(shown).map(row).collect();
    let first = out.followed.first().or(out.others.first());
    let paper = first.and_then(|r| r.venue.paper.clone());
    out.page = out.page.lit(&person, paper.as_deref());
    html(&out)
}

type Family<'a> = (&'a Venue, Vec<&'a Venue>);

/// Venues with several houses, first those somebody follows, and all others. Families that find no
/// room above stand among the others.
fn sort_out<'a>(venues: &[(f64, &'a Venue)], person: &Person) -> (Vec<Family<'a>>, Vec<&'a Venue>) {
    let mut houses: HashMap<&str, Vec<&'a Venue>> = HashMap::new();
    for (_, v) in venues {
        if let Some(whole) = &v.part_of {
            houses.entry(whole).or_default().push(v);
        }
    }
    let follows = |v: &Venue| person.follows.venues.contains(&v.id);
    let mut families: Vec<Family<'a>> = venues
        .iter()
        .filter_map(|(_, v)| Some((*v, houses.get(v.id.as_str())?.clone())))
        .collect();
    families.sort_by_key(|(whole, all)| !(follows(whole) || all.iter().any(|h| follows(h))));
    families.truncate(GROUPS);
    let above: HashSet<&str> = families
        .iter()
        .flat_map(|(whole, all)| std::iter::once(whole).chain(all))
        .map(|v| v.id.as_str())
        .collect();
    let rest = venues.iter().map(|(_, v)| *v);
    let rest = rest.filter(|v| !above.contains(v.id.as_str())).collect();
    (families, rest)
}

struct ChannelView {
    c: Channel,
    how: &'static str,
    read: String,
    /// The peer that read it for us within the interval.
    by: String,
    host: String,
    /// See `ChannelRecipe::state`. Empty also if there is none.
    recipe: String,
    /// Somebody has to say whether the proposal is good.
    asks: bool,
    /// Somebody took a recipe over for it.
    own_recipe: bool,
    /// "14 Events"
    ahead: String,
    /// Where to take it away.
    leave: String,
}

/// The colour form of a venue or an artist.
pub struct Look {
    pub paper: String,
    pub ink: String,
    /// Can it be read, in words.
    pub contrast: String,
    /// (value, name, chosen)
    pub faces: Vec<(&'static str, &'static str, bool)>,
}

impl Look {
    pub fn of(paper: Option<&str>, ink: Option<&str>, face: Option<&str>) -> Look {
        let chosen: Face = face.and_then(|f| f.parse().ok()).unwrap_or_default();
        let contrast = match paper {
            None => "Noch ohne eigene Farben. Es gilt das Hausplakat.".into(),
            Some(p) => {
                let ink = ink.unwrap_or("#000000");
                let ratio = look::contrast(p, ink).unwrap_or(1.0);
                let shown = format!("{ratio:.1}").replace('.', ",");
                if ratio >= 4.5 {
                    format!("Kontrast {shown} zu 1. Gut lesbar.")
                } else {
                    let used = match look::readable_ink(p, Some(ink)).as_str() {
                        "#000000" => "schwarz",
                        _ => "weiß",
                    };
                    format!("Kontrast {shown} zu 1. Zu schwach, die Schrift wird {used}.")
                }
            }
        };
        Look {
            paper: paper.unwrap_or("#ffffff").into(),
            ink: ink.unwrap_or("#000000").into(),
            contrast,
            faces: Face::ALL
                .into_iter()
                .map(|f| (f.as_str(), labels::face(f), f == chosen))
                .collect(),
        }
    }
}

#[derive(Template)]
#[template(path = "pages/venue.html")]
struct VenuePage {
    page: Page,
    venue: Venue,
    /// If exhibitions are on there.
    opening: Option<Opening>,
    /// The same house under another name.
    twin: Option<Venue>,
    motif: String,
    /// The way there, on a map.
    map: Option<String>,
    distance: String,
    /// Region, state and country.
    wider: String,
    follows: bool,
    lines: Vec<Line>,
    /// What is usual here: genre, how many of a hundred.
    usual: Vec<(String, u32)>,
    /// So many evenings say so.
    evenings: usize,
    /// Genres somebody took away here.
    unfit: Vec<String>,
    /// What plugins say about all of them together.
    summaries: Vec<Summary>,
    curator: bool,
    channels: Vec<ChannelView>,
    /// Its profiles elsewhere, which we only show.
    shown: Vec<links::Link>,
    leaving: Option<links::Leaving>,
    /// Peers that tell us about this venue.
    told_by: String,
    /// Artists whose websites name this venue.
    touring: String,
    own: bool,
    /// An organiser rather than a place.
    roams: bool,
    /// The venue with the website, if this is one of its houses.
    whole: Option<Venue>,
    /// The houses its website speaks for.
    houses: Vec<Row>,
    /// Its floors with an entry of their own.
    floors: Vec<Row>,
    /// Those the pages of its events name, too, for curators.
    stages: Vec<String>,
    /// Events that are in one of them, and nobody knows in which.
    unhoused: usize,
    /// Its events are left out, because nobody here has said where they live.
    homeless: bool,
    /// Only some of its events are wanted.
    filtered: bool,
    /// What comes again and again.
    often: Vec<Again>,
    hidden: Vec<Hidden>,
    /// Too far for the wall at home, and in none of their other cities.
    far: bool,
    shares: bool,
    sharing: bool,
    sample: Option<Ticket>,
    look: Look,
    /// Its mark is its name, which stands here anyway.
    lettered: bool,
    /// Marks to choose from: version, style, chosen.
    marks: Vec<(String, String, bool)>,
    feed: String,
    /// How far reading is, if somebody is at it.
    reading: Option<String>,
    /// Why nothing is on, and the sentence on its website that says so.
    silence: Option<(String, String)>,
    /// What a reading brought a moment ago.
    note: String,
    /// Read, and still no events: offer ways on.
    fruitless: bool,
    /// An agent system could read it.
    agent: Option<&'static str>,
}

/// A series on the page of its venue.
struct Again {
    words: String,
    events: usize,
    genres: String,
    /// See [`series::path`]. Empty if it only says what it is: "Konzert" is no series.
    path: String,
    follows: bool,
}

impl VenuePage {
    fn path(&self) -> String {
        format!("/ort/{}", self.venue.id)
    }

    /// Something is wrong with reading it, or was chosen by hand: worth seeing at once.
    fn source_matters(&self) -> bool {
        self.fruitless || self.filtered || self.channels.iter().any(|v| v.c.last_error.is_some())
    }
}

pub async fn show(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<String>,
    Query(away): Query<links::Away>,
) -> Result<Html<String>> {
    let world = World::load(&app, Some(me.id)).await?;
    let venue = world.venue(&id).cloned().ok_or(AppError::NotFound)?;
    let feed = feeds::address(&app, &me, &format!("ort/{id}"));
    let person = Person::load(&app, me).await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: None,
    };
    let events: Vec<&EventRow> = world.events.iter().filter(|e| e.belongs_to(&id)).collect();
    let events_empty = events.is_empty();
    let peers = app.store.peers().await?;
    let mut channels: Vec<ChannelView> = Vec::new();
    let mut told_by = Vec::new();
    let mut touring = Vec::new();
    let artist_of: HashMap<String, String> = app
        .store
        .touring()
        .await?
        .into_iter()
        .filter_map(|a| Some((a.url?, a.name)))
        .collect();
    let organisers: HashMap<String, String> = app
        .store
        .channels()
        .await?
        .into_iter()
        .filter(|c| c.rules.roams)
        .filter_map(|c| Some((c.url, world.venue(&c.venue_id)?.name.clone())))
        .collect();
    let mut own = false;
    let mut failed = false;
    let mut silence = None;
    let mut steps = Vec::new();
    let mut result: Option<(usize, usize)> = None;
    for c in app.store.channels().await? {
        if c.venue_id != id {
            continue;
        }
        if c.kind == PEER {
            told_by.extend(
                peers
                    .iter()
                    .find(|p| p.url == c.url)
                    .map(|p| p.name.clone()),
            );
            continue;
        }
        if c.kind == HAND || c.kind == GONE {
            continue;
        }
        if c.kind == TOUR {
            touring.extend(artist_of.get(&c.url).or(organisers.get(&c.url)).cloned());
            continue;
        }
        own = true;
        failed |= c.last_error.is_some();
        if let Some(q) = c.silence().filter(|_| c.last_error.is_none()) {
            silence = Some((labels::quiet(&q), q.quote));
        }
        steps.extend(app.progress.step(c.id));
        if let Some((found, new)) = app.progress.result(c.id) {
            let (f, n) = result.unwrap_or_default();
            result = Some((f + found, n + new));
        }
        let by = network::already_read(&app, &c).await?;
        let recipe = app.store.recipe(c.id).await?.unwrap_or_default();
        channels.push(ChannelView {
            asks: recipe.state == "open" && crate::judge::asks_for_recipe(&app, c.id).await?,
            own_recipe: recipe.used.is_some(),
            recipe: recipe.state,
            by: by.unwrap_or_default(),
            how: c
                .extractor
                .as_deref()
                .map_or("noch nicht gelesen", labels::extractor),
            read: c.last_success.map(labels::ago).unwrap_or_default(),
            host: links::site(&c.url),
            ahead: labels::count(
                app.store.ahead(c.id, Utc::now()).await? as usize,
                "Event",
                "Events",
            ),
            leave: links::leave(&format!("/ort/{id}"), &c.url),
            c,
        });
    }
    let all = app.store.channels().await?;
    let mut houses: Vec<Row> = world
        .venues
        .values()
        .filter(|v| v.part_of.as_ref() == Some(&id))
        .map(|v| Row::of(&app, &show, &all, v))
        .collect();
    houses.sort_by(|a, b| a.venue.name.cmp(&b.venue.name));
    let (floors, houses): (Vec<Row>, Vec<Row>) = houses.into_iter().partition(|r| r.venue.floor);
    let mut stages = Vec::new();
    let curates = person.profile.role >= Role::Curator;
    let fixed = !channels.iter().any(|c| c.c.rules.roams);
    if curates && fixed && venue.part_of.is_none() && venue.profile_id.is_none() {
        let named = app.store.stages(&id).await?;
        stages = named.into_iter().map(|s| s.0).collect();
    }
    let missing = |e: &&&EventRow| e.venue_id == id && e.houses.is_empty();
    let unhoused = match houses.is_empty() {
        true => 0,
        false => events.iter().filter(missing).count(),
    };
    let look = Look::of(
        venue.paper.as_deref(),
        venue.ink.as_deref(),
        venue.face.as_deref(),
    );
    let marks = app.store.marks(&id).await?.into_iter();
    let marks = marks
        .map(|(hash, ratio)| {
            let on = venue.mark.as_ref() == Some(&hash);
            (hash.clone(), mark_style(&id, &hash, ratio), on)
        })
        .collect();
    let mut lines = show.lines(events.iter().copied());
    for (l, e) in lines.iter_mut().zip(&events) {
        // An organiser's evenings are somewhere else.
        if e.venue_id == id && e.spot().is_none() && e.houses.is_empty() {
            l.at_home();
        }
    }
    let heard = taste::heard_at(&app, &id, Utc::now()).await?;
    let usual = genre::usual(&heard);
    let followed = person.follows.series.iter();
    let followed = followed.filter(|s| s.venue_id == id).map(|s| {
        let coming = events.iter().filter(|e| s.has(e)).count();
        (s.words.clone(), coming, true)
    });
    let mut often: Vec<(String, usize, bool)> = followed.collect();
    for (words, n) in mutes::often(&events, &person) {
        if !often.iter().any(|o| key(&o.0) == key(&words)) {
            often.push((words, n, false));
        }
    }
    let often = often
        .into_iter()
        .map(|(words, events, follows)| {
            let same = heard.iter().filter(|h| repeats::names(&h.title, &words));
            Again {
                genres: series::genres(same).join(", "),
                path: match repeats::could_name(&words) {
                    true => series::path(&id, &words),
                    false => String::new(),
                },
                words,
                events,
                follows,
            }
        })
        .collect();
    let page = format!("/ort/{id}");
    let shown = app.store.venue_links(&id).await?;
    let shown = shown.iter().map(|l| links::Link::shown(l, &page)).collect();
    let leaving = links::leaving_venue(&app, &id, &away.weg).await?;
    let agent = match channels.iter().any(|v| crate::errands::can_go(&v.c)) {
        true => crate::errands::setup(&app).await?.map(|s| s.system.name()),
        false => None,
    };
    html(&VenuePage {
        agent,
        evenings: usual.evenings,
        unfit: app
            .store
            .unfit_genres()
            .await?
            .remove(&id)
            .unwrap_or_default(),
        usual: usual
            .genres
            .into_iter()
            .map(|(g, part)| (g, (part * 100.0).round() as u32))
            .collect(),
        page: Page::new(venue.name.clone(), "szene", &person)
            .of(
                &person,
                venue.paper.as_deref(),
                venue.ink.as_deref(),
                venue.face.as_deref(),
            )
            .lit(&person, lines.first().and_then(|l| l.p.paper()))
            .back("/orte", "Orte"),
        motif: emblem(
            &venue.name,
            venue.paper.as_deref(),
            venue.ink.as_deref(),
            person.profile.settings.quiet,
        ),
        summaries: plugins::about_venue(&app, &events).await?,
        opening: events
            .iter()
            .any(|e| e.kind() == happenings_core::SchemaType::ExhibitionEvent)
            .then(|| Opening::of(&venue, Utc::now(), app.config.tz))
            .flatten(),
        twin: world
            .venues
            .values()
            .find(|v| {
                let family = v.part_of.as_ref() == Some(&id)
                    || venue.part_of.as_ref() == Some(&v.id)
                    || v.part_of.is_some() && v.part_of == venue.part_of;
                v.id != id && !family && v.profile_id.is_none() && v.is_same_as(&venue)
            })
            .cloned(),
        map: labels::route(&venue),
        distance: person
            .km(Some(&venue))
            .map(labels::distance)
            .unwrap_or_default(),
        wider: whereabouts::wider(&venue),
        follows: person.follows.venues.contains(&id),
        sample: events.first().map(|e| {
            let mut t = show.ticket(e, Size::A6);
            t.p = Poster {
                id: 0,
                was: None,
                cancelled: false,
                ..t.p
            };
            t
        }),
        lines,
        curator: person.profile.role >= Role::Curator && venue.profile_id.is_none(),
        look,
        lettered: app.store.prints_name(&id).await?,
        marks,
        reading: steps.first().map(|s| labels::step(*s)),
        fruitless: silence.is_none()
            && steps.is_empty()
            && own
            && events_empty
            && (failed || result.is_some_and(|(found, _)| found == 0)),
        silence,
        note: match result.filter(|_| steps.is_empty()) {
            Some((0, _)) => "Keine kommenden Events gefunden.".into(),
            Some((n, new)) => {
                format!(
                    "{} gelesen, {new} neu.",
                    labels::count(n, "Event", "Events")
                )
            }
            None => String::new(),
        },
        told_by: told_by.join(", "),
        touring: touring.join(", "),
        own,
        far: !venue.city.is_empty()
            && person.km(Some(&venue)).is_some_and(|km| {
                let s = &person.profile.settings;
                let there = |c: &City| {
                    let at = Point {
                        lat: c.lat,
                        lon: c.lon,
                    };
                    venue
                        .point()
                        .is_some_and(|v| distance_km(at, v) <= c.radius_km)
                };
                km > s.radius_km.max(FAR_KM) && !s.elsewhere.iter().any(there)
            }),
        often,
        hidden: mutes::hidden(&world, &person)
            .into_iter()
            .filter(|h| {
                h.venue_id == id
                    || (h.venue_id.is_empty()
                        && events.iter().any(|e| repeats::names(&e.title, &h.words)))
            })
            .collect(),
        roams: channels.iter().any(|c| c.c.rules.roams),
        whole: venue.part_of.as_ref().and_then(|w| world.venue(w)).cloned(),
        houses,
        floors,
        stages,
        unhoused,
        homeless: channels
            .iter()
            .any(|c| c.c.rules.roams && c.c.rules.cities.is_empty())
            && crate::tour::homeless(&app).await?,
        filtered: channels.iter().any(|c| {
            let r = &c.c.rules;
            r.exhibitions || !r.cities.is_empty() || !r.only_with.is_empty()
        }),
        shares: channels.iter().any(|c| c.c.share),
        sharing: network::sharing(&app).await?,
        channels,
        shown,
        leaving,
        feed,
        venue,
    })
}

pub async fn follow(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<String>,
    headers: HeaderMap,
    Form(f): Form<FollowForm>,
) -> Result<Redirect> {
    app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    app.store.set_follow(me.id, "venue", &id, f.on == 1).await?;
    Ok(Redirect::to(&return_path(&headers, &format!("/ort/{id}"))))
}

#[derive(Deserialize)]
pub struct LookForm {
    paper: String,
    ink: String,
    #[serde(default)]
    face: Face,
    /// Version of the mark to print. Empty: the name instead.
    mark: Option<String>,
    /// `website`: take everything from there. `reset`: no look.
    #[serde(default)]
    from: String,
}

pub async fn look(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
    Form(f): Form<LookForm>,
) -> Result<Redirect> {
    let venue = app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    match f.from.as_str() {
        "reset" => {
            app.store.set_look(&id, None).await?;
            app.store.choose_mark(&id, None).await?;
        }
        "website" => {
            let url = venue
                .url
                .ok_or_else(|| AppError::Invalid("Für diesen Ort fehlt die Website.".into()))?;
            let style = style::read(&app.reader, &url)
                .await
                .map_err(|e| AppError::Invalid(e.to_string()))?;
            dress(&app, &id, &style).await?;
            // Somebody's choice stays while the website still has it. Anything else from
            // before goes, a wrong mark too.
            let marks = app.store.marks(&id).await?;
            match venue
                .mark
                .filter(|m| marks.iter().any(|(hash, _)| hash == m))
            {
                Some(chosen) => app.store.choose_mark(&id, Some(&chosen)).await?,
                None if style.mark.is_none() => app.store.choose_mark(&id, None).await?,
                None => {}
            }
        }
        _ if look::is_colour(&f.paper) && look::is_colour(&f.ink) => {
            let look = (f.paper.as_str(), f.ink.as_str(), f.face.as_str());
            app.store.set_look(&id, Some(look)).await?;
            if let Some(m) = &f.mark {
                let chosen = Some(m.as_str()).filter(|m| !m.is_empty());
                app.store.choose_mark(&id, chosen).await?;
            }
            // In the typeface that was just chosen.
            houses::letter(&app, &id).await?;
        }
        _ => {
            return Err(AppError::Invalid(
                "Farben brauchen die Form #rrggbb.".into(),
            ))
        }
    }
    Ok(Redirect::to(&format!("/ort/{id}#aussehen")))
}

/// A logo is small. Photos from a phone are no logos.
pub const MAX_LOGO: usize = 8 * 1024 * 1024;

/// Prints a picture from somebody's device as the venue's mark. Only the mask made from it stays.
pub async fn upload(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
    mut form: Multipart,
) -> Result<Redirect> {
    app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    let broken = || AppError::Invalid("Das Bild ist nicht angekommen oder zu groß.".into());
    let mut picture = None;
    while let Some(field) = form.next_field().await.map_err(|_| broken())? {
        if field.name() == Some("bild") {
            picture = Some(field.bytes().await.map_err(|_| broken())?);
        }
    }
    let picture = picture.filter(|p| !p.is_empty()).ok_or_else(broken)?;
    let made = tokio::task::spawn_blocking(move || style::mark(&picture)).await;
    let m = made.ok().flatten().ok_or_else(|| {
        AppError::Invalid(
            "Daraus wird kein Logo. Nimm ein Bild, auf dem es allein auf einfarbigem oder durchsichtigem Grund steht, als PNG, JPG oder SVG.".into(),
        )
    })?;
    let version = m.version();
    let mark = (m.png.as_slice(), m.ratio, version.as_str());
    app.store.make_mark(&id, Origin::Own, mark, true).await?;
    Ok(Redirect::to(&format!("/ort/{id}#aussehen")))
}

pub async fn dress(app: &App, id: &str, style: &Style) -> Result<()> {
    if let (Some(paper), Some(ink)) = (&style.paper, &style.ink) {
        let look = (paper.as_str(), ink.as_str(), style.face.as_str());
        app.store.set_look(id, Some(look)).await?;
    }
    let found: Vec<_> = style
        .mark
        .iter()
        .chain(&style.others)
        .map(|m| (m.png.as_slice(), m.ratio, m.version()))
        .collect();
    app.store.keep_marks(id, &found).await?;
    if let Some(m) = &style.mark {
        app.store.choose_mark(id, Some(&m.version())).await?;
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct MarkQuery {
    #[serde(default)]
    v: String,
}

/// The venue's mark as a mask. Its address changes with it, so browsers may keep it.
pub async fn mark(
    State(app): State<App>,
    Path(id): Path<String>,
    Query(q): Query<MarkQuery>,
) -> Result<Response> {
    let png = app.store.mark(&id, &q.v).await?.ok_or(AppError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "private, max-age=2592000"),
        ],
        png,
    )
        .into_response())
}

pub async fn read_now(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
) -> Result<Redirect> {
    app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    for c in app.store.channels().await? {
        if c.venue_id == id && c.is_own() {
            read_one(&app, c);
        }
    }
    Ok(Redirect::to(&format!("/ort/{id}")))
}

/// Reads a source behind the scenes, unless somebody is at it.
pub fn read_one(app: &App, c: Channel) {
    let Some(claim) = app.progress.claim(c.id) else {
        return;
    };
    // Pressing the button means: look again, even if nothing seems to have changed.
    let fresh = Channel {
        raw_hash: None,
        ..c
    };
    let app = app.clone();
    tokio::spawn(async move {
        match schedule::read(&app, &fresh, &claim).await {
            Ok(Ok(t)) if t.held => {}
            Ok(Ok(t)) => claim.done(t.found, t.new),
            Ok(Err(e)) => tracing::info!("{}: {e}", fresh.venue_id),
            Err(e) => tracing::error!("{}: {e:#}", fresh.venue_id),
        }
    });
}

#[derive(Deserialize)]
pub struct VenueForm {
    name: String,
    address: String,
    city: String,
    #[serde(default)]
    hours: Option<i64>,
    #[serde(default)]
    share: Option<String>,
}

pub async fn save(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
    Form(f): Form<VenueForm>,
) -> Result<Redirect> {
    let old = app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    if f.name.trim().is_empty() {
        return Err(AppError::Invalid("Der Ort braucht einen Namen.".into()));
    }
    let v = Venue {
        name: f.name.trim().into(),
        address: f.address.trim().into(),
        city: f.city.trim().into(),
        ..old.clone()
    };
    app.store.save_venue(&v).await?;
    let moved = v.address != old.address || v.city != old.city;
    if moved {
        app.store.forget_whereabouts(&id).await?;
    }
    let renamed = v.name != old.name;
    if renamed {
        app.store.forget_identity(&id).await?;
        houses::letter(&app, &id).await?;
    }
    if moved || renamed || v.lat.is_none() {
        whereabouts::find(&app, &id).await?;
    }
    let hours = f.hours.filter(|h| (6..=24 * 30).contains(h));
    for c in app.store.channels().await? {
        if c.venue_id == id && c.is_own() {
            let hours = hours.unwrap_or(c.interval_hours);
            app.store.configure_channel(c.id, hours, c.enabled).await?;
            app.store.set_share(c.id, f.share.is_some()).await?;
        }
    }
    Ok(Redirect::to(&format!("/ort/{id}")))
}

/// How to read a source, in people's words.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RulesForm {
    only_with: String,
    cities: String,
    hint: String,
    roams: Option<String>,
    pictures: Option<String>,
    exhibitions: Option<String>,
}

impl RulesForm {
    fn rules(&self) -> Rules {
        let list = |s: &str, by: &[char], with: &str| {
            let parts = s.split(by).map(str::trim).filter(|p| !p.is_empty());
            let short: Vec<String> = parts
                .take(50)
                .map(|p| p.chars().take(100).collect())
                .collect();
            short.join(with)
        };
        Rules {
            only_with: list(&self.only_with, &['\n'], "\n"),
            cities: list(&self.cities, &[',', '\n'], ", "),
            hint: self.hint.trim().chars().take(500).collect(),
            roams: self.roams.is_some(),
            pictures: self.pictures.is_some(),
            exhibitions: self.exhibitions.is_some(),
        }
    }
}

pub async fn rules(
    State(app): State<App>,
    curator: Curator,
    Path((id, channel)): Path<(String, i64)>,
    Form(f): Form<RulesForm>,
) -> Result<Redirect> {
    let old = app.store.channel(channel).await?;
    let old = old
        .filter(|c| c.venue_id == id && c.is_own())
        .ok_or(AppError::NotFound)?;
    choose(&app, old, f.rules()).await?;
    read_now(State(app), curator, Path(id)).await
}

/// From now on the source is read by these rules, and what does not fit them goes.
pub async fn choose(app: &App, old: Channel, rules: Rules) -> Result<()> {
    if rules == old.rules {
        return Ok(());
    }
    let new = Channel { rules, ..old };
    app.store.set_rules(new.id, &new.rules).await?;
    let _one_at_a_time = app.reading.lock().await;
    // Between a house and none, every event finds its place anew. That takes a reading, which
    // may fail or wait for a model, so until then they stay (`schedule::settle`).
    let now = app.store.channel(new.id).await?;
    if now.is_some_and(|c| !c.unsorted) {
        app.store.sort_out(&new, None).await?;
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct Answer {
    /// `ort`: all of it is on here. `unterwegs`: each event has its place. `weg`: a wrong link.
    art: String,
    /// Asked on the page *Jobs*, so back there.
    #[serde(default)]
    jobs: bool,
}

/// What a link is whose first reading looked like many places (ADR 0063).
pub async fn answer(
    State(app): State<App>,
    curator: Curator,
    Path((id, channel)): Path<(String, i64)>,
    Form(f): Form<Answer>,
) -> Result<Redirect> {
    let c = app.store.channel(channel).await?;
    let c = c.filter(|c| c.venue_id == id).ok_or(AppError::NotFound)?;
    let there = |other: String| match f.jobs {
        true => Redirect::to("/jobs#braucht"),
        false => Redirect::to(&other),
    };
    // Somebody else was faster.
    if c.doubt.is_none() {
        return Ok(there(format!("/ort/{id}")));
    }
    match f.art.as_str() {
        "ort" => app.store.trust(channel).await?,
        "unterwegs" => {
            let rules = Rules {
                roams: true,
                ..c.rules
            };
            app.store.set_rules(channel, &rules).await?;
        }
        "weg" => {
            app.store.drop_doubtful(channel).await?;
            // It may have been here before, from a tour or a circle.
            let mut others = app.store.channels().await?.into_iter();
            if others.any(|o| o.venue_id == id) || !app.store.houses(&id).await?.is_empty() {
                return Ok(there(format!("/ort/{id}")));
            }
            app.store.delete_venue(&id).await?;
            return Ok(there("/orte/neu".into()));
        }
        _ => return Err(AppError::Invalid("Was ist es denn?".into())),
    }
    let read = read_now(State(app), curator, Path(id)).await?;
    Ok(if f.jobs { there(String::new()) } else { read })
}

/// `neu`: the address was the wrong one, go on with another.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Next {
    neu: Option<u8>,
}

pub async fn delete(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
    Query(next): Query<Next>,
) -> Result<Redirect> {
    app.store.delete_venue(&id).await?;
    Ok(Redirect::to(match next.neu {
        Some(_) => "/orte/neu",
        None => "/orte",
    }))
}

// Adding a venue: a glance at the address, then it is there. Reading goes on behind the scenes.

/// Longer than this nobody waits for the name of a site; it comes later.
const GLANCE: Duration = Duration::from_secs(4);

#[derive(Template)]
#[template(path = "pages/link_new.html")]
struct NewPage {
    page: Page,
    url: String,
    problem: String,
    /// The suggestion this comes from.
    wish: Option<i64>,
    found: Option<Found>,
}

/// What we think a link is, as a form to confirm.
struct Found {
    /// "Ein Museum mit 2 Häusern. Stimmt das?"
    says: String,
    /// One of `KINDS`, or empty: then the person has to choose.
    kind: &'static str,
    name: String,
    /// What the page calls itself, and what we left out of it.
    left_out: Option<(String, String)>,
    city: String,
    houses: String,
    mark: bool,
    rules: Rules,
    /// It came back with a problem: show all fields.
    open: bool,
    /// It is a profile of somebody, which we link to but do not read.
    profile: bool,
    /// It is probably the wrong link: adding it takes a second thought.
    doubt: bool,
    /// There may be one event to enter instead.
    event: bool,
    /// The start page of the website, where the programme may be.
    home: Option<String>,
    /// We saw no dates there.
    dateless: bool,
    /// Then the choice to read exhibitions only is in sight.
    museum: bool,
}

/// The words of the form, and what they mean.
const KINDS: [(&str, &str); 4] = [
    ("ort", "Ein Ort"),
    ("haeuser", "Mehrere Häuser"),
    ("unterwegs", "Wechselnde Orte"),
    ("person", "Künstler*in"),
];

impl Found {
    /// Is something chosen that people should see?
    fn unfolded(&self) -> bool {
        let rules = Rules {
            exhibitions: false,
            ..self.rules.clone()
        };
        self.open || rules.any()
    }

    fn of(seen: Seen, address: &str) -> Found {
        let url = parse_address(address).ok();
        let address_is_profile = url.as_ref().is_some_and(recognise::is_profile);
        let event = matches!(seen.doubt, Some(Doubt::Event(_) | Doubt::Other));
        let home = url.filter(|_| event);
        let home = home.and_then(|u| u.join("/").ok()).map(String::from);
        let doubt = seen.doubt.as_ref().map(labels::doubt);
        let (kind, says) = match seen.what {
            Some(What::Place) if seen.museum => ("ort", "Ein Museum. Stimmt das?".into()),
            Some(What::Place) => ("ort", "Ein Ort mit Programm. Stimmt das?".into()),
            Some(What::Houses) => {
                let what = if seen.museum { "Museum" } else { "Ort" };
                let n = seen.houses.len();
                (
                    "haeuser",
                    format!("Ein {what} mit {n} Häusern. Stimmt das?"),
                )
            }
            Some(What::OnTheRoad) => (
                "unterwegs",
                "Veranstaltet Events an wechselnden Orten. Stimmt das?".into(),
            ),
            Some(What::Artist) => ("person", "Künstler*in oder Band. Stimmt das?".into()),
            None if address_is_profile => ("person", "Ein Profil. Von wem ist es?".into()),
            None => (
                "",
                "Was ist das? Die Website sagt es nicht eindeutig.".into(),
            ),
        };
        // Nobody is called "tickets", a place neither.
        let bare = match kind {
            "person" | "" => recognise::bare_name(&seen.name),
            _ => None,
        };
        let (name, left_out) = match bare {
            Some((name, rest)) => (name, Some((seen.name, rest))),
            None => (seen.name, None),
        };
        let host = parse_address(address).map(|u| (site_name(&u), recognise::is_profile(&u)));
        let (host, profile) = host.unwrap_or_default();
        let museum = seen.museum || classify::is_museum(&name);
        Found {
            museum,
            doubt: doubt.is_some(),
            says: doubt.map_or(says, str::to_owned),
            event,
            home,
            dateless: seen.dateless && kind != "person",
            kind,
            // Somebody's profile is not called like the platform.
            name: match name.is_empty() && !profile && kind != "person" {
                true => host,
                false => name,
            },
            left_out,
            // Not where the person lives: a wrong city is worse than none, and we look it up.
            city: String::new(),
            houses: houses::lines(&seen.houses),
            mark: true,
            rules: Rules {
                exhibitions: museum,
                ..Rules::default()
            },
            open: false,
            profile,
        }
    }
}

impl NewPage {
    fn new(person: &Person, url: String) -> NewPage {
        NewPage {
            page: Page::new("Link hinzufügen", "szene", person).back("/orte", "Orte"),
            url,
            problem: String::new(),
            wish: None,
            found: None,
        }
    }
}

/// What phones hand over when somebody shares a page with the app. Some put the address
/// into the text.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Shared {
    url: String,
    text: String,
    title: String,
    vorschlag: Option<i64>,
}

impl Shared {
    fn address(&self) -> String {
        [&self.url, &self.text, &self.title]
            .into_iter()
            .flat_map(|t| t.split_whitespace())
            .find(|w| w.starts_with("https://") || w.starts_with("http://"))
            // Typed by hand: "hof12.de".
            .unwrap_or(self.url.trim())
            .to_owned()
    }
}

pub async fn new(
    State(app): State<App>,
    Me(me): Me,
    Query(shared): Query<Shared>,
) -> Result<Response> {
    if me.role < Role::Curator {
        let form = super::suggest::form(&app, me, shared.address()).await?;
        return Ok(form.into_response());
    }
    let address = shared.address();
    let person = Person::load(&app, me).await?;
    let mut page = NewPage::new(&person, address.clone());
    page.wish = shared.vorschlag;
    if !address.is_empty() {
        if let Some(id) = known(&app, &address).await?.filter(|_| page.wish.is_none()) {
            return Ok(Redirect::to(&format!("/ort/{id}")).into_response());
        }
        match recognise::look(&app, &address).await {
            Ok(mut seen) => {
                // Known from somebody's tour: under another name it would be there twice.
                let site = parse_address(&address)?;
                let all = app.store.venues().await?;
                let mut here = with_site(&all, &site);
                if let (Some(v), None) = (here.next(), here.next()) {
                    seen.name = v.name.clone();
                }
                page.found = Some(Found::of(seen, &address));
            }
            Err(e) => page.problem = e.to_string(),
        }
    }
    Ok(html(&page)?.into_response())
}

/// The venue whose programme we read at this address already.
async fn known(app: &App, address: &str) -> Result<Option<String>> {
    let Ok(address) = parse_address(address) else {
        return Ok(None);
    };
    let mut channels = app.store.channels().await?.into_iter();
    let own = channels.find(|c| c.is_own() && c.url == address.as_str());
    Ok(own.map(|c| c.venue_id))
}

/// Venues whose website this is, however it was written down.
fn with_site<'a>(all: &'a [Venue], address: &'a url::Url) -> impl Iterator<Item = &'a Venue> {
    let same = |v: &&Venue| {
        let url = v.url.as_deref().and_then(|u| parse_address(u).ok());
        url.as_ref() == Some(address)
    };
    all.iter().filter(same)
}

/// "https://www.hof12.de/x" → "hof12.de"
fn site_name(address: &url::Url) -> String {
    let host = address.host_str().unwrap_or_default();
    host.trim_start_matches("www.").to_owned()
}

#[derive(Deserialize)]
pub struct CreateForm {
    url: String,
    /// One of `KINDS`. Empty: a venue.
    #[serde(default)]
    art: String,
    /// The houses of the venue, one per line.
    #[serde(default)]
    haeuser: String,
    /// Empty: whatever the website says.
    #[serde(default)]
    name: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    mark: Option<String>,
    #[serde(default)]
    vorschlag: Option<i64>,
    /// We doubted that it fits, and they are sure.
    #[serde(default)]
    trotzdem: Option<String>,
    /// Its programme is wanted, whoever follows it.
    #[serde(default)]
    nur_lesen: Option<String>,
    #[serde(default)]
    only_with: String,
    #[serde(default)]
    cities: String,
    #[serde(default)]
    hint: String,
    #[serde(default)]
    roams: Option<String>,
    #[serde(default)]
    pictures: Option<String>,
    #[serde(default)]
    exhibitions: Option<String>,
    /// The form had the choice above, so its absence is a no. Without it the name decides.
    #[serde(default)]
    gewaehlt: Option<String>,
}

pub async fn create(
    State(app): State<App>,
    Curator(me): Curator,
    Form(f): Form<CreateForm>,
) -> Result<Response> {
    let roams = f.roams.or((f.art == "unterwegs").then(String::new));
    let houses = match f.art == "haeuser" {
        true => houses::parse(&f.haeuser),
        false => Vec::new(),
    };
    let mut rules = RulesForm {
        only_with: f.only_with,
        cities: f.cities,
        hint: f.hint,
        roams,
        pictures: f.pictures,
        exhibitions: f.exhibitions,
    }
    .rules();
    let done = if me.settings.started {
        None
    } else {
        Some("/start?schritt=2")
    };
    if f.art == "person" {
        let url = parse_address(&f.url)?;
        let id = artists::add(&app, &me, &f.name, url.as_str()).await?;
        let to = done.unwrap_or(&format!("/kuenstler/{id}")).to_owned();
        return Ok(Redirect::to(&to).into_response());
    }
    // Not every form comes from a look at the link: one tap on a suggestion ends here, too.
    if let Ok(url) = parse_address(&f.url) {
        let odd = recognise::by_address(&url).is_some() && f.trotzdem.is_none();
        if odd || recognise::is_profile(&url) {
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            q.append_pair("url", url.as_str());
            if let Some(w) = f.vorschlag {
                q.append_pair("vorschlag", &w.to_string());
            }
            return Ok(Redirect::to(&format!("/orte/neu?{}", q.finish())).into_response());
        }
    }
    let person_id = me.id;
    let to = |id: &str| Redirect::to(done.unwrap_or(&format!("/ort/{id}"))).into_response();
    let typed = f.name.trim();

    // Added before: that is where the events are.
    if let Ok(address) = parse_address(&f.url) {
        for c in app.store.channels().await? {
            if !c.is_own() || c.url != address.as_str() {
                continue;
            }
            let known = app.store.venue(&c.venue_id).await?;
            if known.is_some_and(|v| typed.is_empty() || v.name == typed) {
                app.store
                    .set_follow(person_id, "venue", &c.venue_id, true)
                    .await?;
                if let Some(w) = f.vorschlag {
                    app.store.fulfil_suggestion(w, &c.venue_id).await?;
                }
                return Ok(to(&c.venue_id));
            }
        }
    }
    let glance = tokio::time::timeout(GLANCE, app.reader.glance(&f.url)).await;
    let (address, site) = match (parse_address(&f.url), glance) {
        (Ok(address), Ok(Ok(site))) => (address, site),
        (Ok(address), Err(_too_slow)) => (address, None),
        // A slip or a closed door: say so before there is a venue nobody can read.
        (Err(e), _) | (_, Ok(Err(e))) => {
            let person = Person::load(&app, me).await?;
            let known = KINDS.iter().find(|(k, _)| *k == f.art);
            return Ok(html(&NewPage {
                problem: e.to_string(),
                wish: f.vorschlag,
                found: Some(Found {
                    says: String::new(),
                    kind: known.map_or("ort", |k| k.0),
                    name: f.name,
                    left_out: None,
                    city: f.city,
                    houses: f.haeuser,
                    mark: f.mark.is_some(),
                    museum: rules.exhibitions,
                    rules,
                    open: true,
                    profile: false,
                    doubt: false,
                    event: false,
                    home: None,
                    dateless: false,
                }),
                ..NewPage::new(&person, f.url)
            })?
            .into_response());
        }
    };
    let given = Some(typed.to_owned()).filter(|n| !n.is_empty());
    let name = given
        .or(site.filter(|s| s.chars().count() <= 60))
        .unwrap_or_else(|| site_name(&address));
    // Others in the network may have told us about it.
    let told = with_site(&app.store.venues().await?, &address)
        .find(|v| typed.is_empty() || v.name == name)
        .cloned();
    let id = match told {
        Some(v) => v.id,
        None => {
            let base = slug(&name);
            let mut id = base.clone();
            let mut n = 2;
            while app.store.venue(&id).await?.is_some_and(|v| v.name != name) {
                id = format!("{base}-{n}");
                n += 1;
            }
            id
        }
    };
    if app.store.venue(&id).await?.is_none() {
        let v = Venue {
            id: id.clone(),
            name,
            city: f.city.trim().into(),
            url: Some(address.to_string()),
            ..Venue::default()
        };
        app.store.save_venue(&v).await?;
    }
    let channel = app
        .store
        .add_channel(&id, address.as_str(), "web", 72)
        .await?;
    // It may have been taken away before.
    app.store.revive_channel(channel).await?;
    if f.gewaehlt.is_none() {
        let new = app.store.channel(channel).await?;
        rules.exhibitions |= new.is_some_and(|c| c.rules.exhibitions) && !rules.roams;
    }
    if rules.any() || f.gewaehlt.is_some() {
        app.store.set_rules(channel, &rules).await?;
    }
    // Before it is read, so that its events find their house at once.
    if let Some(whole) = app.store.venue(&id).await?.filter(|_| !rules.roams) {
        for (name, street, city) in houses {
            houses::add(&app, &whole, &name, &street, &city).await?;
        }
    }
    let claim = app.progress.claim(channel);
    if f.nur_lesen.is_none() {
        app.store.set_follow(person_id, "venue", &id, true).await?;
    }
    if let Some(w) = f.vorschlag {
        app.store.fulfil_suggestion(w, &id).await?;
    }
    // Several houses, but which? The website may say so.
    let which = f.art == "haeuser" && app.store.houses(&id).await?.is_empty();
    if let (Some(claim), Some(c)) = (claim, app.store.channel(channel).await?) {
        let mark = f.mark.is_some();
        tokio::spawn(async move {
            if let Err(e) = move_in(&app, &c, claim, mark).await {
                tracing::error!("adding {}: {e:?}", c.venue_id);
            }
        });
    }
    tracing::info!("venue {id} added at {}", Utc::now());
    Ok(match which {
        true => Redirect::to(&format!("/ort/{id}/haeuser?suchen=1")).into_response(),
        false => to(&id),
    })
}

/// Everything about a new venue that takes time: its looks, its events, where it is.
async fn move_in(app: &App, c: &Channel, claim: Claim, mark: bool) -> Result<()> {
    let id = &c.venue_id;
    let venue = app.store.venue(id).await?.ok_or(AppError::NotFound)?;
    if let Ok(mut style) = style::read(&app.reader, &c.url).await {
        // It may have been here before, with a mark somebody chose.
        if !mark || venue.mark.is_some() {
            style = style.unmarked();
        }
        if venue.paper.is_some() {
            style.paper = None;
        }
        dress(app, id, &style).await?;
    }
    let read = schedule::read(app, c, &claim).await?;
    let place = match &read {
        Ok(t) => t.place.clone().unwrap_or_default(),
        Err(_) => String::new(),
    };
    settle_in(app, c, &place).await?;
    if let Some(t) = read.ok().filter(|t| !t.held) {
        claim.done(t.found, t.new);
    }
    Ok(())
}

/// Fills in name, address and position where nobody has said anything yet. The person may
/// have edited or removed the venue while it was read, so look at it afresh.
async fn settle_in(app: &App, c: &Channel, place: &str) -> Result<()> {
    let Some(mut v) = app.store.venue(&c.venue_id).await? else {
        return Ok(());
    };
    // "Hof 12, Luisenstr. 12, Wuppertal, 42103": the name first, then the rest.
    let (first, rest) = place.split_once(',').unwrap_or((place, ""));
    let (first, rest) = (first.trim(), rest.trim());
    let host = parse_address(&c.url).map(|u| site_name(&u));
    let nameless = host.is_ok_and(|h| h == v.name);
    let (named, addressed) = (
        nameless && !first.is_empty(),
        v.address.is_empty() && !rest.is_empty(),
    );
    if named {
        v.name = first.to_owned();
    }
    if addressed {
        v.address = rest.to_owned();
    }
    if named || addressed {
        app.store.save_venue(&v).await?;
    }
    whereabouts::find(app, &c.venue_id).await?;
    Ok(())
}
