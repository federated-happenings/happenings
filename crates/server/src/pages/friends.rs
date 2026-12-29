//! Friends: two people who see where the other goes (ADR 0050, 0062). Both decide for
//! themselves, and nothing is shown before both did.

use super::{html, Page};
use crate::auth::{self, Me};
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::{labels, App};
use askama::Template;
use axum::extract::{Path, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use happenings_store::{Circle, EventRow, Friend, Profile};
use qrcodegen::{QrCode, QrCodeEcc};
use serde::Deserialize;
use std::time::Duration;

#[derive(Template)]
#[template(path = "pages/friends.html")]
struct FriendsPage {
    page: Page,
    /// They wait for an answer.
    asking: Vec<Friend>,
    friends: Vec<Friend>,
    /// Those who were told no.
    refused: Vec<Friend>,
    circles: Vec<Circle>,
    /// Under which name others find them.
    name: String,
    findable: bool,
    counted: bool,
    link: String,
    /// The link as a QR code: its size and the path of its dark squares.
    code: Option<(i32, String)>,
}

fn qr(link: &str) -> Option<(i32, String)> {
    let code = QrCode::encode_text(link, QrCodeEcc::Medium).ok()?;
    let size = code.size();
    let dark = (0..size)
        .flat_map(|y| (0..size).map(move |x| (x, y)))
        .filter(|(x, y)| code.get_module(*x, *y));
    Some((
        size,
        dark.map(|(x, y)| format!("M{x} {y}h1v1h-1z")).collect(),
    ))
}

pub async fn show(State(app): State<App>, Me(me): Me) -> Result<Html<String>> {
    let all = app.store.friends(me.id).await?;
    let (asking, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(Friend::asks);
    let (refused, friends) = rest.into_iter().partition(|f| f.i_show == Some(false));
    let link = format!(
        "{}/freunde/{}",
        app.config.public_url,
        auth::friend_key(&me)
    );
    let circles = app.store.circles(me.id).await?;
    let person = Person::load(&app, me).await?;
    html(&FriendsPage {
        circles,
        page: Page::settings(&app, "Leute und Kreise", "freunde", &person).await?,
        asking,
        friends,
        refused,
        name: person.profile.name.clone(),
        findable: person.profile.settings.findable,
        counted: person.profile.settings.counted != Some(false),
        code: qr(&link),
        link,
    })
}

#[derive(Deserialize)]
pub struct ChangeForm {
    id: i64,
    /// `teilen`: ask or accept, `nein`: refuse or end, `zurueck`: take a request back.
    was: String,
}

pub async fn change(
    State(app): State<App>,
    Me(me): Me,
    Form(f): Form<ChangeForm>,
) -> Result<Redirect> {
    let known = app.store.friends(me.id).await?.iter().any(|k| k.id == f.id);
    if !known {
        // Nobody is met by trying numbers: that would tell their names.
        return Err(AppError::NotFound);
    }
    match f.was.as_str() {
        "teilen" => befriend(&app, &me, f.id).await?,
        "nein" => app.store.show_to(me.id, f.id, false).await?,
        "zurueck" => app.store.take_back(me.id, f.id).await?,
        _ => return Err(AppError::Invalid("Das kenne ich nicht.".into())),
    }
    Ok(Redirect::to("/freunde"))
}

async fn befriend(app: &App, me: &Profile, friend: i64) -> Result<()> {
    let hour = Duration::from_secs(3600);
    if !app.limits.allow(&format!("friend {}", me.id), 60, hour) {
        return Err(super::join::too_often());
    }
    Ok(app.store.befriend(me.id, friend).await?)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct FindableForm {
    findbar: Option<String>,
}

pub async fn findable(
    State(app): State<App>,
    Me(mut me): Me,
    Form(f): Form<FindableForm>,
) -> Result<Redirect> {
    me.settings.findable = f.findbar.is_some();
    app.store.save_settings(me.id, &me.settings).await?;
    Ok(Redirect::to("/freunde#finden"))
}

#[derive(Deserialize)]
pub struct FindForm {
    wen: String,
}

/// By the whole name, and only those who want to be found. There is no list to look through.
pub async fn find(State(app): State<App>, Me(me): Me, Form(f): Form<FindForm>) -> Result<Redirect> {
    let hour = Duration::from_secs(3600);
    if !app.limits.allow(&format!("find {}", me.id), 20, hour) {
        return Err(super::join::too_often());
    }
    let plain = |s: &str| s.trim().to_lowercase();
    let wanted = plain(&f.wen);
    let all = app.store.profiles().await?.into_iter();
    let mut found =
        all.filter(|p| p.settings.findable && p.id != me.id && plain(&p.name) == wanted);
    match (found.next(), found.next()) {
        (Some(one), None) => {
            let to = format!("/freunde/{}", auth::friend_key(&one));
            Ok(Redirect::to(&to))
        }
        (Some(_), Some(_)) => Err(AppError::Invalid(
            "So heißen hier mehrere. Lass dir den Link schicken.".into(),
        )),
        _ => Err(AppError::Invalid(
            "Unter diesem Namen lässt sich hier niemand finden. Lass dir den Link schicken.".into(),
        )),
    }
}

async fn whose(app: &App, key: &str) -> Result<Profile> {
    let all = app.store.profiles().await?;
    all.into_iter()
        .find(|p| auth::friend_key(p) == key)
        .ok_or(AppError::NotFound)
}

#[derive(Template)]
#[template(path = "pages/friend.html")]
struct MeetPage {
    page: Page,
    name: String,
    key: String,
}

/// Somebody opened a friend's link.
pub async fn meet(State(app): State<App>, Me(me): Me, Path(key): Path<String>) -> Result<Response> {
    let other = whose(&app, &key).await?;
    let all = app.store.friends(me.id).await?;
    let known = all.iter().find(|f| f.id == other.id);
    if other.id == me.id || known.is_some_and(|f| f.i_show == Some(true)) {
        return Ok(Redirect::to("/freunde").into_response());
    }
    let person = Person::load(&app, me).await?;
    let page = MeetPage {
        page: Page::new(other.name.clone(), "", &person).back("/freunde", "Leute und Kreise"),
        name: other.name,
        key,
    };
    Ok(html(&page)?.into_response())
}

pub async fn ask(State(app): State<App>, Me(me): Me, Path(key): Path<String>) -> Result<Redirect> {
    let other = whose(&app, &key).await?;
    if other.id != me.id {
        befriend(&app, &me, other.id).await?;
    }
    Ok(Redirect::to("/freunde"))
}

/// What a yes to an event tells others.
pub struct Watched {
    /// Who sees it with a name. May be empty.
    pub who: String,
    /// It counts for how many go.
    pub counted: bool,
    /// They keep this event to themselves, so none of that happens.
    pub kept: bool,
}

/// `None`: nobody would learn anything.
pub async fn watched(app: &App, me: &Profile, e: &EventRow) -> Result<Option<Watched>> {
    if e.cancelled() || e.ends() < chrono::Utc::now() {
        return Ok(None);
    }
    let circle = |name: &str| format!("Kreis „{name}“");
    let names: Vec<String> = match (e.private(), &e.circle) {
        (true, Some(name)) => vec![circle(name)],
        (true, None) => Vec::new(),
        (false, _) => {
            let friends = app.store.friends(me.id).await?.into_iter();
            let circles = app.store.circles(me.id).await?.into_iter();
            let friends = friends.filter(Friend::together).map(|f| f.name);
            let circles = circles.filter(|c| c.i_show).map(|c| circle(&c.name));
            friends.chain(circles).collect()
        }
    };
    let counted = !e.private() && me.settings.counted != Some(false) && several(app).await?;
    if names.is_empty() && !counted {
        return Ok(None);
    }
    let kept = app.store.discreet(me.id).await?.contains(&e.id);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    Ok(Some(Watched {
        who: labels::together(&names),
        counted,
        kept,
    }))
}

/// Is anybody else here who could be counted?
pub async fn several(app: &App) -> Result<bool> {
    Ok(app.store.profiles().await?.len() > 1)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct CountForm {
    zaehlen: Option<String>,
    /// Pressed on the wall.
    wand: Option<String>,
}

/// Whether their yes counts for how many go (ADR 0061).
pub async fn count(
    State(app): State<App>,
    Me(mut me): Me,
    Form(f): Form<CountForm>,
) -> Result<Redirect> {
    me.settings.counted = Some(f.zaehlen.is_some());
    app.store.save_settings(me.id, &me.settings).await?;
    let to = match f.wand {
        Some(_) => "/",
        None => "/freunde#mitzaehlen",
    };
    Ok(Redirect::to(to))
}

#[derive(Deserialize)]
pub struct KeepForm {
    on: u8,
}

/// Goes there and tells nobody.
pub async fn keep(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    Form(f): Form<KeepForm>,
) -> Result<Redirect> {
    let known = app.store.event_for(id, me.id).await?;
    known.ok_or(AppError::NotFound)?;
    app.store.set_discreet(me.id, id, f.on == 1).await?;
    Ok(Redirect::to(&format!("/event/{id}#freunde")))
}
