//! "Szene": whom one can follow, and the links it all comes from. The places are in `venues`.

use super::venues::{state, Row};
use super::{html, Page};
use crate::auth::{Curator, Me};
use crate::error::Result;
use crate::present::{Person, Presenter, World};
use crate::{labels, App};
use askama::Template;
use axum::extract::State;
use axum::response::Html;
use happenings_store::Role;
use std::collections::{HashMap, HashSet};

/// Artists with a date whom the person does not follow, at most.
const SOON: usize = 40;

/// Venues, artists and series there are, and for curators links and suggestions.
pub async fn counts(app: &App, person: &Person) -> Result<HashMap<&'static str, usize>> {
    let channels = app.store.channels().await?;
    let roams = |id: &str| channels.iter().any(|c| c.venue_id == id && c.rules.roams);
    let venues = app.store.venues().await?;
    let mine = |v: &&happenings_store::Venue| {
        v.profile_id.is_none() || v.profile_id == Some(person.profile.id)
    };
    // A museum counts as its houses.
    let wholes: HashSet<&String> = venues.iter().filter_map(|v| v.part_of.as_ref()).collect();
    let series = venues.iter().filter(|v| roams(&v.id)).count();
    let all = venues.iter().filter(mine);
    let places = all.filter(|v| !wholes.contains(&v.id) && !roams(&v.id));
    let mut out = HashMap::from([
        ("orte", places.count()),
        ("kuenstler", person.follows.artists.len()),
        ("reihen", series),
    ]);
    if person.profile.role >= Role::Curator {
        let own = channels.iter().filter(|c| c.is_own()).count();
        out.insert("links", own + app.store.touring().await?.len());
        out.insert("vorschlaege", app.store.suggestions(None).await?.len());
    }
    Ok(out)
}

/// Somebody on stage or in an exhibition, in a list.
struct Act {
    id: i64,
    name: String,
    /// "Sa 2.1. Hof 12", or empty.
    next: String,
    follows: bool,
}

#[derive(Template)]
#[template(path = "pages/artists.html")]
struct ArtistsPage {
    page: Page,
    followed: Vec<Act>,
    soon: Vec<Act>,
}

pub async fn artists(State(app): State<App>, Me(me): Me) -> Result<Html<String>> {
    let world = World::load(&app, Some(me.id)).await?;
    let person = Person::load(&app, me).await?;
    let mut next: HashMap<i64, String> = HashMap::new();
    let mut soon: Vec<Act> = Vec::new();
    let reach = person.profile.settings.radius_km;
    for e in world.events.iter().filter(|e| !e.cancelled()) {
        let venue = world.place(e);
        let when = match e.is_run() {
            true => "Gerade".to_owned(),
            false => labels::date(e.start_date, app.config.tz),
        };
        let line = match venue {
            Some(v) => format!("{when}, {}", v.name),
            None => when,
        };
        let near = person.km(venue).is_none_or(|km| km <= reach);
        for a in &e.artists {
            if next.contains_key(&a.id) {
                continue;
            }
            next.insert(a.id, line.clone());
            if near && soon.len() < SOON && !person.follows.artists.contains(&a.id) {
                soon.push(Act {
                    id: a.id,
                    name: a.name.clone(),
                    next: line.clone(),
                    follows: false,
                });
            }
        }
    }
    let followed = super::artists::followed(&app, &person.follows).await?;
    let followed = followed.into_iter().map(|(id, name)| Act {
        next: next.remove(&id).unwrap_or_default(),
        follows: true,
        id,
        name,
    });
    html(&ArtistsPage {
        page: Page::scene(&app, "Künstler*innen", "kuenstler", &person).await?,
        followed: followed.collect(),
        soon,
    })
}

#[derive(Template)]
#[template(path = "pages/series.html")]
struct SeriesPage {
    page: Page,
    rows: Vec<Row>,
    curator: bool,
}

pub async fn series(State(app): State<App>, Me(me): Me) -> Result<Html<String>> {
    let world = World::load(&app, Some(me.id)).await?;
    let person = Person::load(&app, me).await?;
    let channels = app.store.channels().await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: None,
    };
    let roams = |id: &str| channels.iter().any(|c| c.venue_id == id && c.rules.roams);
    let mut rows: Vec<Row> = world
        .venues
        .values()
        .filter(|v| roams(&v.id))
        .map(|v| Row::of(&app, &show, &channels, v))
        .collect();
    rows.sort_by(|a, b| {
        let key = |r: &Row| (!r.follows, r.venue.name.to_lowercase());
        key(a).cmp(&key(b))
    });
    html(&SeriesPage {
        page: Page::scene(&app, "Reihen", "reihen", &person).await?,
        rows,
        curator: person.profile.role >= Role::Curator,
    })
}

/// A page we read.
struct Link {
    /// The sign before it, see `labels::sign`.
    icon: &'static str,
    /// Without https://.
    site: String,
    state: String,
    trouble: bool,
    /// Where its events go: address, name, colours. Empty: to changing places.
    signs: Vec<(String, String, String)>,
    /// Events whose house nobody knows, and where to say it.
    unhoused: Option<String>,
    read: String,
    reading: bool,
}

#[derive(Template)]
#[template(path = "pages/links.html")]
struct LinksPage {
    page: Page,
    links: Vec<Link>,
}

fn site(url: &str) -> String {
    let s = url.split_once("://").map_or(url, |(_, rest)| rest);
    s.trim_start_matches("www.").trim_end_matches('/').into()
}

fn standing(
    error: Option<&String>,
    success: Option<chrono::DateTime<chrono::Utc>>,
) -> (String, bool) {
    match (error, success) {
        (Some(e), _) => (format!("Klemmt: {e}"), true),
        (None, Some(t)) => (format!("Gelesen {}", labels::ago(t)), false),
        (None, None) => ("Wird gleich gelesen".into(), false),
    }
}

pub async fn links(State(app): State<App>, Curator(me): Curator) -> Result<Html<String>> {
    let world = World::load(&app, Some(me.id)).await?;
    let person = Person::load(&app, me).await?;
    let channels = app.store.channels().await?;
    let quiet = person.profile.settings.quiet;
    let mut links = Vec::new();
    for c in channels.iter().filter(|c| c.is_own()) {
        let Some(venue) = world.venue(&c.venue_id) else {
            continue;
        };
        let mut houses: Vec<_> = world
            .venues
            .values()
            .filter(|v| v.part_of.as_ref() == Some(&venue.id))
            .collect();
        houses.sort_by(|a, b| a.name.cmp(&b.name));
        let open = |e: &&happenings_store::EventRow| e.venue_id == venue.id && e.houses.is_empty();
        let unhoused = !houses.is_empty() && world.events.iter().any(|e| open(&e));
        if houses.is_empty() {
            houses.push(venue);
        }
        let (mut said, trouble) = standing(c.last_error.as_ref(), c.last_success);
        let reading = !state(&app, std::slice::from_ref(c), &venue.id).is_empty() && !trouble;
        if reading {
            said = "Wird gerade gelesen".into();
        } else if let Some(how) = c.extractor.as_deref().filter(|_| !trouble) {
            said = format!("{said}, {}", labels::extractor(how));
        }
        links.push(Link {
            icon: if c.rules.roams { "reihen" } else { "ort" },
            site: site(&c.url),
            state: said,
            trouble,
            signs: houses
                .into_iter()
                .map(|v| {
                    let style = super::venues::colours(v, quiet);
                    (format!("/ort/{}", v.id), v.name.clone(), style)
                })
                .collect(),
            unhoused: unhoused.then(|| format!("/ort/{}/haeuser", venue.id)),
            read: format!("/ort/{}/lesen", venue.id),
            reading,
        });
    }
    for a in app.store.touring().await? {
        let tour = app.store.tour(a.id).await?.unwrap_or_default();
        let (state, trouble) = standing(tour.last_error.as_ref(), tour.last_success);
        links.push(Link {
            icon: "konto",
            site: site(a.url.as_deref().unwrap_or_default()),
            state,
            trouble,
            signs: vec![(format!("/kuenstler/{}", a.id), a.name, String::new())],
            unhoused: None,
            read: format!("/kuenstler/{}/lesen", a.id),
            reading: false,
        });
    }
    // What needs somebody comes first.
    links.sort_by_key(|l| (!l.trouble, l.unhoused.is_none(), l.site.to_lowercase()));
    html(&LinksPage {
        page: Page::scene(&app, "Links", "links", &person).await?,
        links,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn addresses_are_short() {
        assert_eq!(super::site("https://www.hof12.de/"), "hof12.de");
        assert_eq!(
            super::site("https://hof12.de/programm"),
            "hof12.de/programm"
        );
    }
}
