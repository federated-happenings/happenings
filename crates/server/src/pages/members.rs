//! For admins: who is here, who may join, who answers for the instance (ADR 0021).

use super::{html, join, Page};
use crate::auth::Admin;
use crate::community::{Community, Signup};
use crate::error::{AppError, Result};
use crate::present::Person;
use crate::{labels, App};
use askama::Template;
use axum::extract::{Path, State};
use axum::response::{Html, Redirect};
use axum::Form;
use happenings_store::Role;
use serde::Deserialize;

struct Row {
    id: i64,
    name: String,
    role: Role,
    seen: String,
    you: bool,
    owner: bool,
    /// Only while they have no way in of their own.
    link: Option<String>,
}

struct InviteRow {
    code: String,
    link: String,
    what: String,
}

#[derive(Template)]
#[template(path = "pages/members.html")]
struct MembersPage {
    page: Page,
    people: Vec<Row>,
    roles: Vec<(&'static str, &'static str)>,
    c: Community,
    door: Signup,
    missing: Vec<&'static str>,
    invites: Vec<InviteRow>,
}

impl MembersPage {
    fn signup(&self) -> &'static str {
        match self.c.signup {
            Signup::Closed => "closed",
            Signup::Invite => "invite",
            Signup::Open => "open",
        }
    }

    fn joining(&self) -> bool {
        self.door != Signup::Closed
    }
}

pub async fn show(State(app): State<App>, Admin(me): Admin) -> Result<Html<String>> {
    let c = Community::load(&app).await?;
    let with_passkey = app.store.passkey_people().await?;
    let base = &app.config.public_url;
    let mut people: Vec<Row> = app
        .store
        .profiles()
        .await?
        .into_iter()
        .map(|p| Row {
            you: p.id == me.id,
            owner: p.is_owner,
            link: (!p.is_owner && p.email.is_none() && !with_passkey.contains(&p.id))
                .then(|| format!("{base}/p/{}", p.secret)),
            seen: p.seen_at.map_or("noch nie hier".into(), |t| {
                format!("zuletzt {}", labels::ago(t))
            }),
            id: p.id,
            role: p.role,
            name: p.name,
        })
        .collect();
    people.sort_by_key(|p| std::cmp::Reverse(p.role));
    let invites = app
        .store
        .invites()
        .await?
        .into_iter()
        .map(|i| InviteRow {
            link: format!("{base}/beitreten?code={}", i.code),
            what: format!(
                "Für {} als {}, bis {}",
                labels::count(i.uses_left as usize, "Person", "Personen"),
                labels::role(i.role),
                i.expires_at
                    .with_timezone(&app.config.tz)
                    .format("%-d.%-m.")
            ),
            code: i.code,
        })
        .collect();
    let person = Person::load(&app, me).await?;
    html(&MembersPage {
        page: Page::settings("Mitglieder", "betreiben", &person).back("/betreiben", "Betreiben"),
        people,
        roles: Role::ALL.map(|r| (r.as_str(), labels::role(r))).into(),
        door: c.door(&app),
        missing: c.missing(&app),
        c,
        invites,
    })
}

/// Somebody with a personal link, without an account.
#[derive(Deserialize)]
pub struct PersonForm {
    name: String,
}

pub async fn add(State(app): State<App>, _: Admin, Form(f): Form<PersonForm>) -> Result<Redirect> {
    app.store
        .create_profile(&join::person_name(&f.name)?, false)
        .await?;
    Ok(Redirect::to("/mitglieder#menschen"))
}

pub async fn remove(State(app): State<App>, _: Admin, Path(id): Path<i64>) -> Result<Redirect> {
    app.store.delete_profile(id).await?;
    Ok(Redirect::to("/mitglieder#menschen"))
}

#[derive(Deserialize)]
pub struct RoleForm {
    role: String,
}

pub async fn set_role(
    State(app): State<App>,
    _: Admin,
    Path(id): Path<i64>,
    Form(f): Form<RoleForm>,
) -> Result<Redirect> {
    app.store.set_role(id, Role::from(f.role)).await?;
    Ok(Redirect::to("/mitglieder#menschen"))
}

#[derive(Deserialize)]
pub struct InviteForm {
    role: String,
    uses: i64,
}

pub async fn invite(
    State(app): State<App>,
    _: Admin,
    Form(f): Form<InviteForm>,
) -> Result<Redirect> {
    if Community::load(&app).await?.door(&app) == Signup::Closed {
        return Err(AppError::Invalid(
            "Beitreten ist gerade aus. Erlaube es zuerst mit Einladung.".into(),
        ));
    }
    app.store
        .add_invite(Role::from(f.role), f.uses.clamp(1, 200), 14)
        .await?;
    Ok(Redirect::to("/mitglieder#einladen"))
}

pub async fn withdraw(
    State(app): State<App>,
    _: Admin,
    Path(code): Path<String>,
) -> Result<Redirect> {
    app.store.remove_invite(&code).await?;
    Ok(Redirect::to("/mitglieder#einladen"))
}

#[derive(Deserialize)]
pub struct DoorForm {
    signup: Signup,
    operator: String,
    contact: String,
    rules: String,
}

pub async fn door(State(app): State<App>, _: Admin, Form(f): Form<DoorForm>) -> Result<Redirect> {
    let short = |s: String, n: usize| -> String { s.trim().chars().take(n).collect() };
    let c = Community {
        signup: f.signup,
        operator: short(f.operator, 500),
        contact: short(f.contact, 200),
        rules: short(f.rules, 5000),
    };
    if let Some(m) = c.missing(&app).first() {
        return Err(AppError::Invalid((*m).into()));
    }
    c.save(&app).await?;
    Ok(Redirect::to("/mitglieder#beitreten"))
}
