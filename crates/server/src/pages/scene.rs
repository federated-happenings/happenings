//! "Szene": whom one can follow, and the links it all comes from. The places are in `venues`.

use super::links::{leave, site};
use super::venues::state;
use super::{html, Page};
use crate::auth::{Curator, Me};
use crate::error::Result;
use crate::present::{Person, World};
use crate::{labels, tour, App};
use askama::Template;
use axum::extract::State;
use axum::response::Html;
use happenings_store::Role;
use std::collections::HashMap;

/// Artists with a date whom the person does not follow, at most.
const SOON: usize = 40;

/// Venues, artists and series there are, and for curators links and suggestions.
pub async fn counts(app: &App, person: &Person) -> Result<HashMap<&'static str, usize>> {
    let (places, series, own) = app.store.how_many().await?;
    let mut out = HashMap::from([
        ("orte", places as usize),
        ("kuenstler", person.follows.artists.len()),
        ("reihen", series as usize + person.follows.series.len()),
    ]);
    if person.profile.role >= Role::Curator {
        let touring = app.store.touring().await?;
        let tours: usize = touring.iter().map(|a| tour::pages(a).len()).sum();
        out.insert("links", own as usize + tours);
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

/// A page we read.
struct Link {
    /// The sign before it, see `labels::sign`.
    icon: &'static str,
    /// Without https://.
    site: String,
    state: String,
    trouble: bool,
    /// Nothing is on there, and we know why.
    quiet: bool,
    /// Where its events go: address, name, colours. Empty: to changing places.
    signs: Vec<(String, String, String)>,
    /// Events whose house nobody knows, and where to say it.
    unhoused: Option<String>,
    read: String,
    reading: bool,
    /// Where to take it away.
    leave: String,
}

#[derive(Template)]
#[template(path = "pages/links.html")]
struct LinksPage {
    page: Page,
    links: Vec<Link>,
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
            .filter(|v| v.part_of.as_ref() == Some(&venue.id) && !v.floor)
            .collect();
        houses.sort_by(|a, b| a.name.cmp(&b.name));
        let open = |e: &&happenings_store::EventRow| e.venue_id == venue.id && e.houses.is_empty();
        let unhoused = !houses.is_empty() && world.events.iter().any(|e| open(&e));
        if houses.is_empty() {
            houses.push(venue);
        }
        let (mut said, trouble) = match &c.doubt {
            Some(_) => ("Wartet auf deine Antwort".into(), true),
            None => standing(c.last_error.as_ref(), c.last_success),
        };
        let silence = c.silence().filter(|_| !trouble);
        let reading = !state(&app, std::slice::from_ref(c), &venue.id, true).is_empty() && !trouble;
        if reading {
            said = "Wird gerade gelesen".into();
        } else if let Some(q) = &silence {
            said = format!("{}. „{}“", labels::quiet(q), q.quote);
        } else if let Some(how) = c.extractor.as_deref().filter(|_| !trouble) {
            said = format!("{said}, {}", labels::extractor(how));
        }
        links.push(Link {
            icon: if c.rules.roams { "reihen" } else { "ort" },
            site: site(&c.url),
            state: said,
            trouble,
            quiet: silence.is_some(),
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
            leave: leave(&format!("/ort/{}", venue.id), &c.url),
        });
    }
    for a in app.store.touring().await? {
        for url in tour::pages(&a) {
            let tour = app.store.tour(a.id, &url).await?;
            let (state, trouble) = standing(tour.last_error.as_ref(), tour.last_success);
            links.push(Link {
                icon: "konto",
                site: site(&url),
                state,
                trouble,
                quiet: false,
                signs: vec![(
                    format!("/kuenstler/{}", a.id),
                    a.name.clone(),
                    String::new(),
                )],
                unhoused: None,
                read: format!("/kuenstler/{}/lesen", a.id),
                reading: false,
                leave: leave(&format!("/kuenstler/{}", a.id), &url),
            });
        }
    }
    // What needs somebody comes first.
    links.sort_by_key(|l| {
        (
            !l.trouble,
            l.unhoused.is_none(),
            !l.quiet,
            l.site.to_lowercase(),
        )
    });
    html(&LinksPage {
        page: Page::scene(&app, "Links", "links", &person).await?,
        links,
    })
}
