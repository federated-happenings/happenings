//! Everybody's own account: name, ways in, devices, taking everything along, leaving.

use super::{html, join, Page};
use crate::auth::{self, Key, Me};
use crate::community::mail_address;
use crate::error::{AppError, Result};
use crate::labels;
use crate::passkey::{self, Place, Said};
use crate::present::Person;
use crate::App;
use askama::Template;
use axum::extract::{Multipart, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::{Form, Json};
use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD as B64};
use happenings_core::repeats::key;
use happenings_core::Answer;
use happenings_store::{City, Settings, Taken, Venue};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;

const MAX_PASSKEYS: usize = 20;

struct Thing {
    id: String,
    name: String,
    when: String,
    here: bool,
}

#[derive(Template)]
#[template(path = "pages/account.html")]
struct AccountPage {
    page: Page,
    name: String,
    email: Option<String>,
    role: &'static str,
    owner: bool,
    /// Everybody is the owner because there is no token.
    no_door: bool,
    mail: bool,
    passkeys: Vec<Thing>,
    /// Can this address have passkeys at all?
    can_passkey: bool,
    devices: Vec<Thing>,
    way_in: bool,
    new: bool,
    saved: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Seen {
    neu: Option<u8>,
    gespeichert: Option<u8>,
}

pub async fn show(
    State(app): State<App>,
    Me(me): Me,
    Key(key): Key,
    Query(q): Query<Seen>,
) -> Result<Html<String>> {
    let way_in = auth::has_way_in(&app, &me).await?;
    let here = auth::digest(&key);
    let passkeys = app.store.passkeys(me.id).await?;
    let devices = app.store.sessions(me.id).await?;
    let person = Person::load(&app, me).await?;
    let me = &person.profile;
    html(&AccountPage {
        page: Page::settings(&app, "Konto", "konto", &person).await?,
        name: me.name.clone(),
        email: me.email.clone(),
        role: labels::role(me.role),
        owner: me.is_owner,
        no_door: app.config.admin_token.is_none(),
        mail: app.mailer.is_some(),
        passkeys: passkeys
            .into_iter()
            .map(|p| Thing {
                when: p.used_at.map_or("noch nie benutzt".into(), |t| {
                    format!("zuletzt benutzt {}", labels::ago(t))
                }),
                here: false,
                id: p.id,
                name: p.name,
            })
            .collect(),
        can_passkey: Place::of(&app.config.public_url).is_some(),
        devices: devices
            .into_iter()
            .map(|d| Thing {
                when: format!("zuletzt {}", labels::ago(d.seen_at)),
                here: d.digest == here,
                name: d.device,
                // The digest opens nothing.
                id: d.digest,
            })
            .collect(),
        way_in,
        new: q.neu.is_some() && !way_in,
        saved: q.gespeichert.is_some(),
    })
}

fn saved(anchor: &str) -> Redirect {
    Redirect::to(&format!("/konto?gespeichert=1#{anchor}"))
}

#[derive(Deserialize)]
pub struct NameForm {
    name: String,
}

pub async fn rename(
    State(app): State<App>,
    Me(me): Me,
    Form(f): Form<NameForm>,
) -> Result<Redirect> {
    app.store
        .rename_profile(me.id, &join::person_name(&f.name)?)
        .await?;
    Ok(saved(""))
}

#[derive(Deserialize)]
pub struct EmailForm {
    email: String,
}

pub async fn email(
    State(app): State<App>,
    Me(me): Me,
    key: Key,
    Form(f): Form<EmailForm>,
) -> Result<Redirect> {
    join::may_add_way_in(&app, &me, &key).await?;
    if app.mailer.is_none() {
        return Err(AppError::NotFound);
    }
    let email = mail_address(&f.email)
        .ok_or_else(|| AppError::Invalid("Das sieht nicht wie eine E-Mail-Adresse aus.".into()))?;
    let hour = std::time::Duration::from_secs(3600);
    if !app.limits.allow(&format!("confirm {email}"), 3, hour)
        || !app.limits.allow(&format!("confirm by {}", me.id), 6, hour)
    {
        return Err(join::too_often());
    }
    join::send_ticket(&app, "email", &email, Some(me.id), "").await?;
    Ok(Redirect::to("/konto/post"))
}

#[derive(Template)]
#[template(path = "pages/note.html")]
struct SentPage {
    page: Page,
    text: String,
    next: Option<(String, String)>,
}

pub async fn sent(_: Me) -> Result<Html<String>> {
    html(&SentPage {
        page: Page::bare("Schau in dein Postfach"),
        text: "Öffne den Link in der Mail, dann gehört die Adresse zu deinem Konto. Er gilt 15 Minuten.".into(),
        next: Some(("/konto".into(), "Zurück zum Konto".into())),
    })
}

// Passkeys. The script in the page talks to these.

/// What the script gets when something is wrong: words to show.
fn no(e: impl std::fmt::Display) -> Response {
    let body = Json(json!({"problem": e.to_string()}));
    (StatusCode::UNPROCESSABLE_ENTITY, body).into_response()
}

fn place(app: &App) -> Result<Place> {
    Place::of(&app.config.public_url).ok_or_else(|| {
        AppError::Invalid("Passkeys brauchen eine Adresse mit https und einem Namen.".into())
    })
}

pub async fn ask_login(State(app): State<App>) -> Result<Json<serde_json::Value>> {
    let host = place(&app)?.host;
    Ok(Json(
        json!({"challenge": app.questions.ask("login")?, "rpId": host}),
    ))
}

pub async fn ask_new(State(app): State<App>, Me(me): Me) -> Result<Json<serde_json::Value>> {
    let host = place(&app)?.host;
    let known: Vec<String> = app
        .store
        .passkeys(me.id)
        .await?
        .into_iter()
        .map(|p| p.id)
        .collect();
    Ok(Json(json!({
        "challenge": app.questions.ask(&format!("add {}", me.id))?,
        "rpId": host,
        "place": crate::network::name(&app).await?,
        // Nothing personal: devices show this handle to every page that asks for a passkey here.
        "user": B64.encode(format!("person-{}", me.id)),
        "name": me.name,
        "known": known,
    })))
}

pub async fn add_passkey(
    State(app): State<App>,
    Me(me): Me,
    key: Key,
    headers: HeaderMap,
    Json(said): Json<Said>,
) -> Result<Response> {
    match join::may_add_way_in(&app, &me, &key).await {
        Err(AppError::SignInAgain) => {
            return Ok(no("Melde dich kurz ab und wieder an, dann geht es."))
        }
        other => other?,
    }
    let at = place(&app)?;
    if app.store.passkeys(me.id).await?.len() >= MAX_PASSKEYS {
        return Ok(no(
            "Das sind schon sehr viele Passkeys. Entferne zuerst einen.",
        ));
    }
    let fresh = match passkey::made(&said, &at, &app.questions, &format!("add {}", me.id)) {
        Ok(f) => f,
        Err(e) => return Ok(no(e)),
    };
    let name = auth::device(&headers);
    let added = app
        .store
        .add_passkey(me.id, &said.id, &fresh.key, fresh.counter, &name)
        .await?;
    if !added {
        return Ok(no("Dieser Passkey ist schon eingerichtet."));
    }
    let next = Json(json!({"to": "/konto?gespeichert=1#anmelden"}));
    // This device came in by a personal link, and that has just ended.
    if key.0 == me.secret {
        let cookie = auth::exchange(&app, me.id, &headers).await?;
        return Ok((cookie, next).into_response());
    }
    Ok(next.into_response())
}

pub async fn use_passkey(
    State(app): State<App>,
    headers: HeaderMap,
    Json(said): Json<Said>,
) -> Result<Response> {
    let at = place(&app)?;
    let Some(known) = app.store.passkey(&said.id).await? else {
        return Ok(no(
            "Diesen Passkey kennt diese Instanz nicht oder nicht mehr.",
        ));
    };
    let counter = u32::try_from(known.counter).unwrap_or(0);
    let (q, key) = (&app.questions, &known.public_key);
    match passkey::used(&said, &at, q, "login", key, counter) {
        Ok(n) => app.store.use_passkey(&known.id, n).await?,
        Err(e) => return Ok(no(e)),
    }
    let cookie = auth::sign_in(&app, known.profile_id, &headers).await?;
    Ok((cookie, Json(json!({"to": "/"}))).into_response())
}

#[derive(Deserialize)]
pub struct IdForm {
    id: String,
}

pub async fn remove_passkey(
    State(app): State<App>,
    Me(me): Me,
    Form(f): Form<IdForm>,
) -> Result<Redirect> {
    let last = app.store.passkeys(me.id).await?.len() == 1;
    if last && !me.is_owner && me.email.is_none() {
        return Err(AppError::Invalid(
            "Das ist dein einziger Weg herein. Richte zuerst einen anderen ein.".into(),
        ));
    }
    app.store.remove_passkey(me.id, &f.id).await?;
    Ok(saved("anmelden"))
}

// Devices

pub async fn close_device(
    State(app): State<App>,
    Me(me): Me,
    Form(f): Form<IdForm>,
) -> Result<Redirect> {
    app.store.close_session(me.id, &f.id).await?;
    Ok(saved("geraete"))
}

pub async fn sign_out(State(app): State<App>, Me(me): Me, Key(key): Key) -> Result<Response> {
    app.store.close_session(me.id, &auth::digest(&key)).await?;
    Ok((auth::no_cookie(), Redirect::to("/login")).into_response())
}

pub async fn sign_out_everywhere(State(app): State<App>, Me(me): Me) -> Result<Response> {
    if !auth::has_way_in(&app, &me).await? {
        return Err(AppError::Invalid(
            "Dann kämst du selbst nicht mehr herein. Richte zuerst einen Passkey oder eine Adresse ein.".into(),
        ));
    }
    app.store.close_all_sessions(me.id).await?;
    Ok((auth::no_cookie(), Redirect::to("/login")).into_response())
}

// Taking everything along

#[derive(Serialize, Deserialize)]
struct Luggage {
    format: String,
    version: u32,
    name: String,
    settings: Settings,
    venues: Vec<TakenVenue>,
    artists: Vec<String>,
    answers: Vec<Taken>,
    weights: HashMap<String, f64>,
    #[serde(default)]
    hidden: Vec<TakenWords>,
    #[serde(default)]
    series: Vec<TakenWords>,
}

#[derive(Serialize, Deserialize)]
/// Something hidden, or a series they follow.
struct TakenWords {
    words: String,
    /// `None`: everywhere.
    venue: Option<TakenVenue>,
}

#[derive(Serialize, Deserialize, Clone)]
struct TakenVenue {
    name: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    url: Option<String>,
}

impl From<&Venue> for TakenVenue {
    fn from(v: &Venue) -> Self {
        TakenVenue {
            name: v.name.clone(),
            city: v.city.clone(),
            url: v.url.clone(),
        }
    }
}

const FORMAT: &str = "happenings-profile";

pub async fn export(State(app): State<App>, Me(me): Me) -> Result<Response> {
    let follows = app.store.follows(me.id).await?;
    let mut artists = Vec::new();
    for id in &follows.artists {
        artists.extend(app.store.artist(*id).await?.map(|a| a.name));
    }
    artists.sort();
    let venues = app.store.venues_for(Some(me.id)).await?;
    let at = |id: String| venues.iter().find(|v| v.id == id).map(TakenVenue::from);
    let hidden = app.store.mutes(me.id).await?.into_iter();
    let hidden = hidden.map(|m| TakenWords {
        venue: m.venue_id.and_then(at),
        words: m.words,
    });
    let series = follows.series.iter().map(|s| TakenWords {
        venue: at(s.venue_id.clone()),
        words: s.words.clone(),
    });
    let luggage = Luggage {
        hidden: hidden.collect(),
        series: series.collect(),
        format: FORMAT.into(),
        version: 1,
        venues: venues
            .iter()
            .filter(|v| follows.venues.contains(&v.id))
            .map(TakenVenue::from)
            .collect(),
        artists,
        answers: app.store.answers_to_take(me.id).await?,
        weights: app.store.weights(me.id).await?.into_iter().collect(),
        name: me.name,
        settings: me.settings,
    };
    Ok((
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"happenings-profil.json\"",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        serde_json::to_string_pretty(&luggage)?,
    )
        .into_response())
}

#[derive(Template)]
#[template(path = "pages/moved.html")]
struct MovedPage {
    page: Page,
    venues: String,
    artists: String,
    answers: String,
    unknown: Vec<TakenVenue>,
}

/// The same place under another number: by its website, else by name and city.
fn same_venue<'a>(all: &'a [Venue], t: &TakenVenue) -> Option<&'a Venue> {
    let site = |u: &str| {
        let u = url::Url::parse(u).ok()?;
        let host = u.host_str()?.trim_start_matches("www.").to_owned();
        Some((host, u.path().trim_end_matches('/').to_owned()))
    };
    let wanted = t.url.as_deref().and_then(site);
    let by_site = all
        .iter()
        .find(|v| wanted.is_some() && v.url.as_deref().and_then(site) == wanted);
    by_site.or_else(|| {
        all.iter().find(|v| {
            v.name.to_lowercase() == t.name.to_lowercase()
                && v.city.to_lowercase() == t.city.to_lowercase()
        })
    })
}

pub async fn import(
    State(app): State<App>,
    Me(mut me): Me,
    mut form: Multipart,
) -> Result<Html<String>> {
    let wrong = || {
        AppError::Invalid("Das ist keine Datei von happenings. Du bekommst sie auf der anderen Instanz unter Konto, „Alles herunterladen“.".into())
    };
    let mut bytes = None;
    while let Some(field) = form.next_field().await.map_err(|_| wrong())? {
        if field.name() == Some("datei") {
            bytes = Some(field.bytes().await.map_err(|_| wrong())?);
        }
    }
    let l: Luggage = bytes
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(|l: &Luggage| l.format == FORMAT)
        .ok_or_else(wrong)?;

    // Settings, as careful as if they had been typed. The calendar address stays: here it
    // may have to be confirmed first.
    let (old, new) = (me.settings.clone(), l.settings);
    let pick = |v: String, all: &[&str], or: String| {
        if all.contains(&v.as_str()) {
            v
        } else {
            or
        }
    };
    me.settings = Settings {
        started: old.started || new.started,
        place: new.place.chars().take(120).collect(),
        lat: new.lat.filter(|v| v.abs() <= 90.0),
        lon: new.lon.filter(|v| v.abs() <= 180.0),
        radius_km: new.radius_km.clamp(1.0, 200.0),
        theme: pick(new.theme, &["auto", "tag", "nacht"], old.theme),
        text: pick(new.text, &["s", "m", "l"], old.text),
        quiet: new.quiet,
        invite_to: old.invite_to,
        suggest: new.suggest,
        weekly_cap: new.weekly_cap.clamp(0, 50),
        elsewhere: new
            .elsewhere
            .into_iter()
            .filter_map(City::checked)
            .take(City::MOST)
            .collect(),
        not_these: new
            .not_these
            .into_iter()
            .take(super::tips::MOST_REFUSED)
            .map(|n| n.chars().take(80).collect())
            .collect(),
        // Looked up again: the coordinates may be others.
        area: new.area,
        ..Settings::default()
    };
    app.store.save_settings(me.id, &me.settings).await?;

    let known = app.store.venues().await?;
    let (mut venues, mut unknown) = (0, Vec::new());
    for t in l.venues.into_iter().take(2000) {
        match same_venue(&known, &t) {
            Some(v) => {
                app.store.set_follow(me.id, "venue", &v.id, true).await?;
                venues += 1;
            }
            None => unknown.push(TakenVenue {
                url: t.url.filter(|u| u.starts_with("http")),
                ..t
            }),
        }
    }
    let mut artists = 0;
    for name in l.artists.iter().map(|n| n.trim()).take(2000) {
        let removed = app.store.is_removed(name).await?;
        if !name.is_empty() && name.chars().count() <= 120 && !removed {
            let id = app.store.artist_named(name).await?.to_string();
            app.store.set_follow(me.id, "artist", &id, true).await?;
            artists += 1;
        }
    }
    for m in l.hidden.iter().take(500) {
        let venue = m.venue.as_ref().map(|t| same_venue(&known, t));
        // A place that is not here has nothing to hide.
        if venue != Some(None) && (3..=120).contains(&m.words.trim().chars().count()) {
            let at = venue.flatten().map(|v| &*v.id);
            app.store.mute(me.id, at, m.words.trim()).await?;
        }
    }
    for s in l.series.iter().take(500) {
        let venue = s.venue.as_ref().and_then(|t| same_venue(&known, t));
        let words = s.words.trim();
        if let (Some(v), 3..=120) = (venue, key(words).chars().count()) {
            app.store.follow_series(me.id, &v.id, words, true).await?;
        }
    }
    for (key, value) in l.weights.into_iter().take(500) {
        // The numbers of people and series are others here.
        if key.starts_with("friend:") || key.starts_with("series:") {
            continue;
        }
        if key.len() <= 80 && [0.0, 1.0, 2.0].contains(&value) {
            app.store.set_weight(me.id, &key, value).await?;
        }
    }
    let since = chrono::Utc::now() - chrono::Duration::days(90);
    let name_of: HashMap<&str, &str> = known.iter().map(|v| (&*v.id, &*v.name)).collect();
    let fact = |title: &str, start: chrono::DateTime<chrono::Utc>, venue: &str| {
        (
            title.to_lowercase(),
            start.timestamp(),
            venue.to_lowercase(),
        )
    };
    let here: HashMap<_, _> = app
        .store
        .upcoming(since)
        .await?
        .into_iter()
        .map(|e| {
            let venue = name_of.get(&*e.venue_id).copied().unwrap_or_default();
            (fact(&e.title, e.start_date, venue), e.id)
        })
        .collect();
    let mut answers = 0;
    for a in l.answers.iter().take(20_000) {
        let event = here.get(&fact(&a.title, a.start_date, &a.venue));
        if let (Some(id), Ok(answer)) = (event, a.answer.parse::<Answer>()) {
            app.store.answer(me.id, *id, answer, "import").await?;
            if a.bought {
                app.store.set_purchase(me.id, *id, true).await?;
            }
            if a.liked.is_some() {
                app.store.set_seen(me.id, *id, Some(a.liked)).await?;
            }
            answers += 1;
        }
    }
    let person = Person::load(&app, me).await?;
    html(&MovedPage {
        page: Page::section("Angekommen", "konto", &person).back("/konto", "Konto"),
        venues: labels::count(venues, "Ort", "Orte"),
        artists: labels::count(artists, "Künstler*in", "Künstler*innen"),
        answers: labels::count(answers, "Antwort", "Antworten"),
        unknown,
    })
}

// Leaving

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct LeaveForm {
    sure: Option<String>,
}

pub async fn leave(
    State(app): State<App>,
    Me(me): Me,
    Form(f): Form<LeaveForm>,
) -> Result<Response> {
    if me.is_owner {
        return Err(AppError::Invalid(
            "Dieses Konto hält die Instanz offen und lässt sich nicht löschen.".into(),
        ));
    }
    if f.sure.is_none() {
        return Err(AppError::Invalid(
            "Setz den Haken, wenn du wirklich alles löschen willst.".into(),
        ));
    }
    app.store.delete_profile(me.id).await?;
    Ok((auth::no_cookie(), Redirect::to("/login")).into_response())
}
