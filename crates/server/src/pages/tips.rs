//! Venues somebody could like, going by those they follow (ADR 0033).
//!
//! Three kinds of them: venues that are here already, because an artist plays there or somebody
//! else added them; venues others read, from the index; and houses on the map, of which we do
//! not know the programme yet. The first two are compared by what is on there.

use super::venues::Row;
use crate::auth::Me;
use crate::error::Result;
use crate::present::{emblem, mark, Person, Presenter, World};
use crate::scout::{self, Found, On, REACH_KM};
use crate::taste::{self, Genres};
use crate::{labels, App};
use axum::extract::State;
use axum::response::Redirect;
use axum::Form;
use chrono::Utc;
use happenings_core::affinity::{Evening, Taste, Tie, WORTH_A_LOOK};
use happenings_core::genre::Heard;
use happenings_core::geo::{distance_km, Point};
use happenings_core::look::{self, Face};
use happenings_core::scoring::Cause;
use happenings_core::{matching, Answer, SchemaType};
use happenings_store::{Channel, EventRow, Venue};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

/// Shown at once, and in all.
const FIRST: usize = 6;
const MOST: usize = 18;
/// Houses of one sort. Ten museums say no more than two.
const PER_SORT: usize = 3;
/// A house on the map needs a followed venue of which at least so much is like it.
const ALIKE: f64 = 0.3;
/// So many venues are offered to be read.
const UNREAD: usize = 6;
/// A similar programme says about as much as one artist in common, and only at its best.
const SIMILAR: f64 = 24.0;
/// The oldest are forgotten.
pub const MOST_REFUSED: usize = 500;

pub struct Tip {
    pub name: String,
    /// Our own venue. `None`: it has to be added first.
    pub known: Option<String>,
    /// Its page here, or its website.
    pub href: String,
    pub url: String,
    /// It is here, and only its programme is missing.
    pub here: bool,
    pub city: String,
    pub style: String,
    pub face: &'static str,
    pub motif: String,
    /// The logo of a venue of ours, instead of the name.
    pub mark: Option<String>,
    pub word: usize,
    pub why: String,
    /// "Fr 8.1. Yuki Arai", the evening that speaks for it.
    pub next: String,
    /// City, distance and who says so.
    pub place: String,
}

#[derive(Default)]
pub struct Tips {
    pub first: Vec<Tip>,
    pub more: Vec<Tip>,
    /// How many this person has sent away.
    pub refused: usize,
    /// Some of them come from the map, which wants to be named.
    pub mapped: bool,
}

/// Venues we know from single evenings, where reading the whole programme is worth it for this
/// person: the more there suits them, the sooner. Nothing is read by itself, because a website
/// may cost questions to a model (ADR 0052).
pub fn unread(app: &App, show: &Presenter<'_>, channels: &[Channel]) -> Vec<Tip> {
    let (world, person) = (show.world, show.person);
    let settings = &person.profile.settings;
    let read: HashSet<&str> = channels
        .iter()
        .filter(|c| is_read(c))
        .map(venue_of)
        .collect();
    let open = |v: &&Venue| {
        v.url.is_some()
            && v.profile_id.is_none()
            && v.part_of.is_none()
            && !read.contains(v.id.as_str())
            && !settings.not_these.contains(&key(&v.name))
    };
    // Those that suit them, the soonest first, and how many there are at all.
    let mut there: HashMap<&str, (Vec<&EventRow>, usize)> = HashMap::new();
    let known: HashMap<&str, &Venue> = world.venues.values().filter(open).map(by_id).collect();
    for e in world.events.iter().filter(|e| !e.cancelled()) {
        let Some(v) = known.get(e.venue_id.as_str()) else {
            continue;
        };
        let place = world.place(e);
        if !person.in_reach(e, place) || person.answer(e.id) == Answer::No || person.hides(e) {
            continue;
        }
        let near = |c: &Cause| matches!(c, Cause::Near(_) | Cause::Far);
        let suits = person.answer(e.id) != Answer::Open
            || person
                .reasons(e, place)
                .iter()
                .any(|r| r.points > 0.0 && !near(&r.cause));
        let (suiting, all) = there.entry(&v.id).or_default();
        *all += 1;
        if suits {
            suiting.push(e);
        }
    }
    let follows = |id: &str| person.follows.venues.contains(id);
    there.retain(|id, (suiting, _)| !suiting.is_empty() || follows(id));
    let mut best: Vec<_> = there.into_iter().collect();
    best.sort_by(|(a, (x, n)), (b, (y, m))| {
        let more = y.len().cmp(&x.len());
        more.then(follows(b).cmp(&follows(a)))
            .then(m.cmp(n))
            .then(a.cmp(b))
    });
    let tip = |(id, (suiting, _)): (&str, (Vec<&EventRow>, usize))| {
        let v = known[id];
        let row = Row::of(app, show, channels, v);
        let next = suiting.first().map(|e| {
            let p = show.poster(e);
            format!("{} {}", p.date, p.first(2))
        });
        let place = [v.city.as_str(), &row.distance];
        let place: Vec<&str> = place.into_iter().filter(|p| !p.is_empty()).collect();
        Tip {
            name: v.name.clone(),
            known: None,
            href: format!("/ort/{}", v.id),
            url: v.url.clone().unwrap_or_default(),
            here: true,
            city: v.city.clone(),
            style: row.style,
            face: row.face,
            motif: row.motif,
            mark: row.mark,
            word: row.word,
            why: match suiting.len() {
                0 => "Du folgst diesem Ort.".into(),
                1 => "1 Event passt zu dir.".into(),
                n => format!("{n} Events passen zu dir."),
            },
            next: next.unwrap_or_default(),
            place: place.join(", "),
        }
    };
    best.into_iter().take(UNREAD).map(tip).collect()
}

/// Somebody reads its whole programme, we or a peer. Tours and people bring single evenings.
fn is_read(c: &Channel) -> bool {
    c.is_own() || c.kind == happenings_store::PEER
}

fn venue_of(c: &Channel) -> &str {
    &c.venue_id
}

fn by_id(v: &Venue) -> (&str, &Venue) {
    (&v.id, v)
}

/// How a name is remembered once it was refused.
fn key(name: &str) -> String {
    name.trim().to_lowercase().chars().take(80).collect()
}

fn on(e: &EventRow, genres: &Genres) -> On {
    On {
        title: e.title.clone(),
        start: e.start_date,
        end: e.ends(),
        kind: e.kind(),
        artists: e.artists.iter().map(|a| a.name.clone()).collect(),
        genres: genres.of_event(e),
    }
}

fn evenings(programme: &[On]) -> Vec<Evening> {
    programme.iter().map(On::evening).collect()
}

/// With what was on there before. Of the past only the genres count: who has played there does
/// not play there now.
fn known_for(programme: &[On], heard: Option<&Vec<Heard>>) -> Vec<Evening> {
    let Some(heard) = heard else {
        return evenings(programme);
    };
    let coming = programme.iter().map(|o| Evening {
        genres: Vec::new(),
        ..o.evening()
    });
    let genres = heard.iter().map(|h| Evening {
        genres: h.genres.clone(),
        ..Evening::default()
    });
    coming.chain(genres).collect()
}

fn host(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    let host = url.host_str()?;
    Some(host.trim_start_matches("www.").to_owned())
}

/// Is this one of our venues? Cities have many museums under one address, and clubs of the
/// same name are in many cities.
fn same(v: &Venue, f: &Found) -> bool {
    let named = Venue {
        osm_id: f.osm_id.clone(),
        wikidata_id: f.wikidata_id.clone(),
        ..Venue::default()
    };
    if v.is_same_as(&named) {
        return true;
    }
    let km = v.point().zip(f.point()).map(|(a, b)| distance_km(a, b));
    // Before the names, which take longer, and there may be thousands.
    if km.is_some_and(|km| km >= 1.0) {
        return false;
    }
    let hosts = v.url.as_deref().and_then(host).zip(host(&f.url));
    let alike = matching::similarity(&v.name, &f.name);
    alike >= 0.85
        || hosts.is_some_and(|(a, b)| a == b)
        || (alike >= 0.6 && km.is_some_and(|km| km < 0.15))
}

/// The same house from two sources, as [`same`].
fn twice(a: &Found, b: &Found) -> bool {
    let venue = Venue {
        name: a.name.clone(),
        lat: a.lat,
        lon: a.lon,
        url: Some(a.url.clone()),
        osm_id: a.osm_id.clone(),
        wikidata_id: a.wikidata_id.clone(),
        ..Venue::default()
    };
    same(&venue, b)
}

/// The evening that speaks for a venue: one of whom the sentence is about, or the next one.
fn speaks<'a>(programme: &'a [On], tie: &Tie) -> Option<&'a On> {
    let named = |o: &&On| match tie {
        Tie::Follows(names) | Tie::Shares(names, _) => o.artists.contains(&names[0]),
        Tie::Genres(names) => o.genres.iter().any(|g| names.contains(g)),
        Tie::Kind(k) => o.kind == *k,
        Tie::Alike(_) => true,
    };
    let mut all: Vec<&On> = programme.iter().collect();
    all.sort_by_key(|o| o.start);
    all.iter().copied().find(named).or(all.first().copied())
}

/// `but`: names of venues that are offered already.
pub async fn of(
    app: &App,
    world: &World,
    person: &Person,
    channels: &[Channel],
    but: &[Tip],
) -> Result<Tips> {
    let settings = &person.profile.settings;
    let mut tips = Tips {
        refused: settings.not_these.len(),
        ..Tips::default()
    };
    if person.follows.venues.is_empty() && person.follows.artists.is_empty() {
        return Ok(tips);
    }
    let genres = Genres::load(app).await?;
    let heard = taste::heard(app, None, Utc::now()).await?;
    let mut programmes: HashMap<&str, Vec<On>> = HashMap::new();
    let mut stars: Vec<&str> = Vec::new();
    for e in world.events.iter().filter(|e| !e.cancelled()) {
        let one = on(e, &genres);
        programmes.entry(&e.venue_id).or_default().push(one);
    }
    let artists = super::artists::followed(app, &person.follows).await?;
    stars.extend(artists.iter().map(|a| a.1.as_str()));
    let mut followed: Vec<(String, Vec<Evening>)> = world
        .venues
        .values()
        .filter(|v| person.follows.venues.contains(&v.id))
        .map(|v| {
            let programme = programmes.get(v.id.as_str());
            (
                v.name.clone(),
                known_for(
                    programme.map(Vec::as_slice).unwrap_or_default(),
                    heard.get(&v.id),
                ),
            )
        })
        .collect();
    followed.sort_by(|a, b| a.0.cmp(&b.0));
    let taste = Taste::new(stars, &followed);
    let alike = app.similar.alike();
    let compared = |id: &String| !alike.venues(id).is_empty();
    if taste.is_empty() && !person.follows.venues.iter().any(compared) {
        return Ok(tips);
    }

    let home = settings
        .lat
        .zip(settings.lon)
        .map(|(lat, lon)| Point { lat, lon });
    let km = |p: Option<Point>| home.zip(p).map(|(a, b)| distance_km(a, b));
    let reach = settings.radius_km.max(REACH_KM);
    let refused =
        |name: &str| settings.not_these.contains(&key(name)) || but.iter().any(|t| t.name == name);
    let read: HashSet<&str> = channels
        .iter()
        .filter(|c| is_read(c))
        .map(venue_of)
        .collect();
    let dress = |mut tip: Tip, paper: Option<&str>, ink: Option<&str>, face: Option<&str>| {
        let paper = paper.filter(|p| !settings.quiet && look::is_colour(p));
        tip.style = paper.map_or(String::new(), |p| {
            format!("--gp:{p};--gi:{}", look::readable_ink(p, ink))
        });
        let face = paper.and(face).and_then(|f| f.parse::<Face>().ok());
        tip.face = face.unwrap_or_default().as_str();
        tip.motif = emblem(&tip.name, paper, ink, settings.quiet);
        tip.word = look::fit(&tip.name).0;
        tip
    };
    let place = |city: &str, km: Option<f64>, by: &str| {
        let by = match by {
            "" => String::new(),
            by => format!("gelesen von {by}"),
        };
        let km = km.map(labels::distance).unwrap_or_default();
        let parts = [city, km.as_str(), by.as_str()];
        let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(", ")
    };
    // The followed venue with the most similar programme. Of those in the index nobody here has
    // read the texts.
    let like = |id: &str| {
        let theirs = alike.venues(id).iter();
        let mut theirs = theirs.filter(|(v, _)| person.follows.venues.contains(v));
        let (v, much) = theirs.next()?;
        Some((SIMILAR * much, Tie::Alike(world.venue(v)?.name.clone())))
    };
    // Points and words, if a programme has enough for this person.
    let fits = |programme: &[On],
                heard: Option<&Vec<Heard>>,
                more: Option<(f64, Tie)>,
                km: Option<f64>| {
        let mut ties = taste.ties(&known_for(programme, heard));
        ties.extend(more);
        ties.sort_by(|a, b| b.0.total_cmp(&a.0));
        let points: f64 = ties.iter().map(|t| t.0).sum();
        let tie = &ties.first()?.1;
        let next = speaks(programme, tie).map(|o| {
            let who = match o.artists.is_empty() {
                true => o.title.clone(),
                false => labels::people(&o.artists, 2),
            };
            format!("{} {who}", labels::date(o.start, app.config.tz))
        });
        (points >= WORTH_A_LOOK).then(|| {
            let far = 0.3 * km.unwrap_or(REACH_KM);
            (points - far, labels::tie(tie), next.unwrap_or_default())
        })
    };

    let mut all: Vec<(f64, Tip)> = Vec::new();
    for v in world.venues.values() {
        let km = km(v.point());
        let far = km.is_some_and(|km| km > reach);
        let other = v.profile_id.is_some() || person.follows.venues.contains(&v.id);
        let programme = programmes.get(v.id.as_str());
        let (false, Some(programme)) = (other || far || refused(&v.name), programme) else {
            continue;
        };
        let more = like(&v.id);
        let Some((points, why, next)) = fits(programme, heard.get(&v.id), more, km) else {
            continue;
        };
        // Of a venue on somebody's tour we know that evening only. Its website tells more.
        let read = v.part_of.is_some() || read.contains(v.id.as_str());
        let url = v.url.clone().filter(|_| !read);
        let tip = Tip {
            name: v.name.clone(),
            known: url.is_none().then(|| v.id.clone()),
            href: format!("/ort/{}", v.id),
            url: url.unwrap_or_default(),
            here: true,
            city: v.city.clone(),
            style: String::new(),
            face: "",
            motif: String::new(),
            mark: mark(v).filter(|_| !settings.quiet),
            word: 0,
            why,
            next,
            place: place(&v.city, km, ""),
        };
        let looks = (v.paper.as_deref(), v.ink.as_deref(), v.face.as_deref());
        all.push((points, dress(tip, looks.0, looks.1, looks.2)));
    }

    let found = scout::found(app).await?;
    // Found is only what is within reach, so of our own the others need no comparing.
    let around: Vec<&Venue> = world
        .venues
        .values()
        .filter(|v| km(v.point()).is_none_or(|km| km <= reach + 1.0))
        .collect();
    let mut taken: Vec<&Found> = Vec::new();
    let mut houses: Vec<(f64, &Found, Tip)> = Vec::new();
    // Whoever on the wall is most like a sort of house, and how much.
    let mut like: HashMap<&str, Option<(f64, String)>> = HashMap::new();
    for f in &found {
        let km = km(f.point());
        if km.is_some_and(|km| km > reach) || f.url.is_empty() || refused(&f.name) {
            continue;
        }
        if around.iter().any(|v| same(v, f)) || taken.iter().any(|t| twice(t, f)) {
            continue;
        }
        taken.push(f);
        let tip = |why: String, next: String| {
            let tip = Tip {
                name: f.name.clone(),
                known: None,
                href: f.url.clone(),
                url: f.url.clone(),
                here: false,
                city: f.city.clone(),
                style: String::new(),
                face: "",
                motif: String::new(),
                mark: None,
                word: 0,
                why,
                next,
                place: place(&f.city, km, &f.by),
            };
            dress(tip, f.paper.as_deref(), f.ink.as_deref(), f.face.as_deref())
        };
        if f.sort.is_empty() {
            if let Some((points, why, next)) = fits(&f.programme, None, None, km) {
                all.push((points, tip(why, next)));
            }
            continue;
        }
        let best = like.entry(&f.sort).or_insert_with(|| {
            let part = |programme: &[Evening]| {
                let known = programme.iter().filter(|e| e.kind != SchemaType::Event);
                let n = known.clone().count().max(1) as f64;
                let same = known.filter(|e| scout::kinds(&f.sort).contains(&e.kind));
                same.count() as f64 / n
            };
            let parts = followed.iter().map(|(name, p)| (part(p), name.clone()));
            parts
                .filter(|p| p.0 >= ALIKE)
                .max_by(|a, b| a.0.total_cmp(&b.0))
        });
        if let Some((part, name)) = best {
            // Never before a venue of which we know what is on.
            let points = 10.0 * *part - 0.3 * km.unwrap_or(REACH_KM);
            let why = labels::house(&f.sort, name);
            houses.push((points, f, tip(why, String::new())));
        }
    }
    let by_points = |a: f64, b: f64, x: &Tip, y: &Tip| b.total_cmp(&a).then(x.name.cmp(&y.name));
    all.sort_by(|a, b| by_points(a.0, b.0, &a.1, &b.1));
    houses.sort_by(|a, b| by_points(a.0, b.0, &a.2, &b.2));
    let mut list: Vec<Tip> = all.into_iter().map(|t| t.1).take(MOST).collect();
    let mut sorts: HashMap<&str, usize> = HashMap::new();
    for (_, f, tip) in houses {
        let n = sorts.entry(&f.sort).or_default();
        if list.len() < MOST && *n < PER_SORT {
            *n += 1;
            list.push(tip);
            tips.mapped = true;
        }
    }
    tips.more = list.split_off(list.len().min(FIRST));
    tips.first = list;
    Ok(tips)
}

#[derive(Deserialize)]
pub struct Refusal {
    /// Empty: show everything again.
    #[serde(default)]
    name: String,
}

pub async fn refuse(
    State(app): State<App>,
    Me(mut me): Me,
    Form(f): Form<Refusal>,
) -> Result<Redirect> {
    let names = &mut me.settings.not_these;
    let name = key(&f.name);
    if name.is_empty() {
        names.clear();
    } else if !names.contains(&name) {
        names.push(name);
        let many = names.len().saturating_sub(MOST_REFUSED);
        names.drain(..many);
    }
    app.store.save_settings(me.id, &me.settings).await?;
    Ok(Redirect::to("/orte#vorschlaege"))
}
