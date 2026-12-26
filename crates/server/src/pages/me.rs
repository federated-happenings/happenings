//! The person: what they said yes to, their settings and first start.

use super::mutes::{self, Hidden};
use super::{feeds, html, Page};
use crate::auth::Me;
use crate::community::{self, Community};
use crate::error::{AppError, Result};
use crate::present::{Person, Presenter, World};
use crate::{geocode, labels, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::{Html, Redirect};
use axum::Form;
use happenings_core::{geo, Answer};
use happenings_store::{EventRow, Profile, Role, Settings, Venue};
use serde::Deserialize;

struct Slip {
    event: i64,
    title: String,
    time: String,
    venue: String,
    maybe: bool,
    cancelled: bool,
    ticket: Option<bool>,
    /// Between this and the one before: walk and overlap.
    walk: Option<String>,
    clash: Option<String>,
}

#[derive(Template)]
#[template(path = "pages/going.html")]
struct GoingPage {
    page: Page,
    days: Vec<(String, Vec<Slip>)>,
    feed: String,
    invite_to: String,
    mail: bool,
}

pub async fn going(State(app): State<App>, Me(me): Me) -> Result<Html<String>> {
    let tz = app.config.tz;
    let feed = feeds::address(&app, &me, "me");
    let world = World::load(&app, Some(me.id)).await?;
    let person = Person::load(&app, me).await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz,
        host: None,
    };
    let mut days: Vec<(String, Vec<Slip>)> = Vec::new();
    let mut before: Option<&EventRow> = None;
    let mine = world
        .events
        .iter()
        .filter(|e| matches!(person.answer(e.id), Answer::Yes | Answer::Maybe));
    for e in mine {
        let p = show.poster(e);
        if days.last().is_none_or(|(d, _)| *d != p.date) {
            days.push((p.date.clone(), Vec::new()));
            before = None;
        }
        let gap = before.filter(|b| !b.all_day && !e.all_day && !b.is_run() && !e.is_run());
        let slip = Slip {
            event: e.id,
            walk: gap.and_then(|b| walk(world.venue(&b.venue_id)?, world.venue(&e.venue_id)?)),
            clash: gap.and_then(|b| overlap((b.end_date? - e.start_date).num_minutes())),
            title: p.head(),
            venue: p.place(),
            time: p.time,
            ticket: person.ticket(e).filter(|bought| *bought || !p.cancelled),
            maybe: p.answer == "maybe",
            cancelled: p.cancelled,
        };
        if let Some((_, slips)) = days.last_mut() {
            slips.push(slip);
        }
        before = Some(e);
    }
    html(&GoingPage {
        page: Page::new("Dabei", "dabei", &person),
        days,
        feed,
        invite_to: person.profile.settings.invite_to.clone(),
        mail: app.mailer.is_some(),
    })
}

fn walk(a: &Venue, b: &Venue) -> Option<String> {
    let km = geo::distance_km(a.point()?, b.point()?);
    (0.05..6.0).contains(&km).then(|| {
        labels::count(
            geo::walking_minutes(km) as usize,
            "Minute zu Fuß",
            "Minuten zu Fuß",
        )
    })
}

fn overlap(minutes: i64) -> Option<String> {
    match minutes {
        ..=0 => None,
        1..=59 => Some(format!("überschneidet sich um {minutes} Minuten")),
        _ if minutes % 60 == 0 => Some(format!("überschneidet sich um {} Std.", minutes / 60)),
        _ => Some(format!(
            "überschneidet sich um {} Std. {} Min.",
            minutes / 60,
            minutes % 60
        )),
    }
}

#[derive(Template)]
#[template(path = "pages/settings.html")]
struct SettingsPage {
    page: Page,
    /// Which one is open; empty shows the list.
    section: String,
    s: Settings,
    saved: bool,
    place_unknown: bool,
    mail: bool,
    feed: String,
    artists: Vec<(i64, String)>,
    hidden: Vec<Hidden>,
    following: String,
    name: String,
    about: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Saved {
    gespeichert: Option<u8>,
}

pub async fn settings(State(app): State<App>, Me(me): Me) -> Result<Html<String>> {
    show(&app, me, "", false).await
}

pub async fn section(
    State(app): State<App>,
    Me(me): Me,
    Path(key): Path<String>,
    Query(q): Query<Saved>,
) -> Result<Html<String>> {
    show(&app, me, &key, q.gespeichert.is_some()).await
}

async fn show(app: &App, me: Profile, key: &str, saved: bool) -> Result<Html<String>> {
    let feed = feeds::address(app, &me, "me");
    let person = Person::load(app, me).await?;
    let mut page = Page::settings("Einstellungen", key, &person);
    if key.is_empty() {
        page.back = None;
    } else {
        // Account and running the instance have their own addresses.
        page.title = page
            .sections
            .iter()
            .find(|s| s.current && s.href.starts_with("/einstellungen/"))
            .ok_or(AppError::NotFound)?
            .label
            .into();
    }
    let mut artists = Vec::new();
    for id in &person.follows.artists {
        artists.extend(app.store.artist(*id).await?.map(|a| (a.id, a.name)));
    }
    artists.sort_by(|a, b| a.1.cmp(&b.1));
    let world = World::load(app, Some(person.profile.id)).await?;
    let s = person.profile.settings.clone();
    html(&SettingsPage {
        page,
        section: key.to_owned(),
        hidden: mutes::hidden(&world, &person),
        saved,
        place_unknown: !s.place.is_empty() && s.lat.is_none(),
        mail: app.mailer.is_some(),
        name: person.profile.name.clone(),
        about: Community::load(app).await?.door(app) != community::Signup::Closed,
        following: labels::count(artists.len(), "Künstler*in", "Künstler*innen"),
        s,
        feed,
        artists,
    })
}

/// Every section sends only its own fields.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SettingsForm {
    section: String,
    place: String,
    radius_km: Option<f64>,
    theme: String,
    text: String,
    quiet: Option<String>,
    invite_to: String,
    suggest: Option<String>,
    weekly_cap: Option<i64>,
}

async fn apply(app: &App, me: &mut Profile, f: SettingsForm) -> Result<()> {
    let s = &mut me.settings;
    match f.section.as_str() {
        "ort" => {
            let place = f.place.trim().chars().take(120).collect::<String>();
            if place != s.place || s.lat.is_none() {
                let point = geocode::find(app, &place).await;
                // Coordinates from the environment stay until the first place is found.
                if point.is_some() || !s.place.is_empty() {
                    (s.lat, s.lon) = (point.map(|p| p.lat), point.map(|p| p.lon));
                }
                s.place = place;
            }
            s.radius_km = f.radius_km.unwrap_or(s.radius_km).clamp(1.0, 200.0);
        }
        "ansicht" => {
            let pick = |v: String, all: &[&str], old: &str| {
                if all.contains(&v.as_str()) {
                    v
                } else {
                    old.to_owned()
                }
            };
            s.theme = pick(f.theme, &["auto", "tag", "nacht"], &s.theme);
            s.text = pick(f.text, &["s", "m", "l"], &s.text);
            s.quiet = f.quiet.is_some();
        }
        "kalender" => {
            let mail = f.invite_to.trim().to_owned();
            if !mail.is_empty()
                && !(mail.contains('@') && mail.len() < 200 && !mail.contains(char::is_whitespace))
            {
                return Err(AppError::Invalid(
                    "Die Kalender-Adresse sieht nicht wie eine E-Mail-Adresse aus.".into(),
                ));
            }
            s.invite_to = mail;
            s.suggest = f.suggest.is_some();
            s.weekly_cap = f.weekly_cap.unwrap_or(s.weekly_cap).clamp(0, 50);
            let door = Community::load(app).await?.door(app);
            if !me.settings.invite_to.is_empty() && community::invite_to(door, me).is_none() {
                return Err(AppError::Invalid(
                    "Bestätige die Adresse zuerst unter Einstellungen, Konto. So kann hier niemand anderen Leuten Einladungen schicken.".into(),
                ));
            }
        }
        _ => {}
    }
    Ok(())
}

pub async fn save_settings(
    State(app): State<App>,
    Me(mut me): Me,
    Path(section): Path<String>,
    Form(mut f): Form<SettingsForm>,
) -> Result<Redirect> {
    if !["ort", "ansicht", "kalender"].contains(&section.as_str()) {
        return Err(AppError::NotFound);
    }
    f.section.clone_from(&section);
    apply(&app, &mut me, f).await?;
    app.store.save_settings(me.id, &me.settings).await?;
    Ok(Redirect::to(&format!(
        "/einstellungen/{section}?gespeichert=1"
    )))
}

#[derive(Template)]
#[template(path = "pages/start.html")]
struct StartPage {
    page: Page,
    step: u8,
    s: Settings,
    place_unknown: bool,
    /// Venue, followed, distance, how reading goes.
    venues: Vec<(Venue, bool, String, &'static str)>,
    following: usize,
    mail: bool,
    curator: bool,
    feed: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Step {
    schritt: u8,
}

pub async fn start(
    State(app): State<App>,
    Me(me): Me,
    Query(q): Query<Step>,
) -> Result<Html<String>> {
    let feed = feeds::address(&app, &me, "me");
    let person = Person::load(&app, me).await?;
    let channels = app.store.channels().await?;
    let mut venues: Vec<_> = app
        .store
        .venues()
        .await?
        .into_iter()
        .map(|v| {
            let km = person.km(Some(&v));
            (
                km.unwrap_or(f64::MAX),
                v,
                km.map(labels::distance).unwrap_or_default(),
            )
        })
        .collect();
    venues.sort_by(|a, b| a.0.total_cmp(&b.0));
    let s = person.profile.settings.clone();
    html(&StartPage {
        page: Page {
            bare: true,
            ..Page::new("Los geht’s", "", &person)
        },
        step: q.schritt.clamp(1, 3),
        place_unknown: !s.place.is_empty() && s.lat.is_none(),
        venues: venues
            .into_iter()
            .take(30)
            .map(|(_, v, d)| {
                let on = person.follows.venues.contains(&v.id);
                let state = super::venues::state(&app, &channels, &v.id);
                (v, on, d, state)
            })
            .collect(),
        following: person.follows.venues.len(),
        mail: app.mailer.is_some(),
        curator: person.profile.role >= Role::Curator,
        s,
        feed,
    })
}

pub async fn save_start(
    State(app): State<App>,
    Me(mut me): Me,
    Form(f): Form<SettingsForm>,
) -> Result<Redirect> {
    let last = f.section == "kalender";
    apply(&app, &mut me, f).await?;
    me.settings.started |= last;
    app.store.save_settings(me.id, &me.settings).await?;
    Ok(Redirect::to(if last { "/" } else { "/start?schritt=2" }))
}
