//! The person: what they said yes to, their settings, first start and login.

use super::{feeds, html, Page};
use crate::auth::{self, Me};
use crate::error::{AppError, Result};
use crate::present::{Person, Presenter, World};
use crate::{geocode, labels, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use happenings_core::{geo, Answer};
use happenings_store::{EventRow, Settings, Venue};
use serde::Deserialize;

struct Slip {
    event: i64,
    title: String,
    time: String,
    venue: String,
    maybe: bool,
    cancelled: bool,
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
    let world = World::load(&app).await?;
    let person = Person::load(&app, me).await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz,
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
            title: p.title,
            time: p.time,
            venue: p.venue,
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
    s: Settings,
    saved: bool,
    place_unknown: bool,
    mail: bool,
    feed: String,
    artists: Vec<(i64, String)>,
    owner: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Saved {
    gespeichert: Option<u8>,
}

pub async fn settings(
    State(app): State<App>,
    Me(me): Me,
    Query(q): Query<Saved>,
) -> Result<Html<String>> {
    let feed = feeds::address(&app, &me, "me");
    let person = Person::load(&app, me).await?;
    let mut artists = Vec::new();
    for id in &person.follows.artists {
        artists.extend(app.store.artist(*id).await?.map(|a| (a.id, a.name)));
    }
    artists.sort_by(|a, b| a.1.cmp(&b.1));
    let s = person.profile.settings.clone();
    html(&SettingsPage {
        page: Page::new("Mehr", "mehr", &person),
        saved: q.gespeichert.is_some(),
        place_unknown: !s.place.is_empty() && s.lat.is_none(),
        mail: app.mailer.is_some(),
        owner: person.profile.is_owner,
        s,
        feed,
        artists,
    })
}

/// Every section of the page sends only its own fields.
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

async fn apply(app: &App, s: &mut Settings, f: SettingsForm) -> Result<()> {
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
        }
        _ => {}
    }
    Ok(())
}

pub async fn save_settings(
    State(app): State<App>,
    Me(mut me): Me,
    Form(f): Form<SettingsForm>,
) -> Result<Redirect> {
    let anchor = f.section.clone();
    apply(&app, &mut me.settings, f).await?;
    app.store.save_settings(me.id, &me.settings).await?;
    let anchor = if ["ort", "ansicht", "kalender"].contains(&anchor.as_str()) {
        anchor
    } else {
        String::new()
    };
    Ok(Redirect::to(&format!("/mehr?gespeichert=1#{anchor}")))
}

#[derive(Template)]
#[template(path = "pages/start.html")]
struct StartPage {
    page: Page,
    step: u8,
    s: Settings,
    place_unknown: bool,
    venues: Vec<(Venue, bool, String)>,
    following: usize,
    mail: bool,
    owner: bool,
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
                (v, on, d)
            })
            .collect(),
        following: person.follows.venues.len(),
        mail: app.mailer.is_some(),
        owner: person.profile.is_owner,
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
    apply(&app, &mut me.settings, f).await?;
    me.settings.started |= last;
    app.store.save_settings(me.id, &me.settings).await?;
    Ok(Redirect::to(if last { "/" } else { "/start?schritt=2" }))
}

#[derive(Template)]
#[template(path = "pages/login.html")]
struct LoginPage {
    page: Page,
    wrong: bool,
}

pub async fn login() -> Result<Html<String>> {
    html(&LoginPage {
        page: Page::bare("Anmelden"),
        wrong: false,
    })
}

#[derive(Deserialize)]
pub struct LoginForm {
    token: String,
}

pub async fn do_login(State(app): State<App>, Form(f): Form<LoginForm>) -> Result<Response> {
    let right = app
        .config
        .admin_token
        .as_deref()
        .is_none_or(|t| auth::same_token(t, f.token.trim()));
    if !right {
        // Slows guessing down without locking anyone out.
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        return Ok(html(&LoginPage {
            page: Page::bare("Anmelden"),
            wrong: true,
        })?
        .into_response());
    }
    let owner = auth::owner(&app).await?;
    Ok((auth::set_cookie(&app, &owner.secret), Redirect::to("/")).into_response())
}

/// The personal link of a test person.
pub async fn enter(State(app): State<App>, Path(secret): Path<String>) -> Result<Response> {
    let p = app
        .store
        .profile_by_secret(&secret)
        .await?
        .ok_or(AppError::NotFound)?;
    if p.is_owner {
        return Err(AppError::NotFound);
    }
    Ok((auth::set_cookie(&app, &p.secret), Redirect::to("/")).into_response())
}
