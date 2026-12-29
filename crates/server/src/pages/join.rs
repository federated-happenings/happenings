//! The door: signing in, joining, links by mail, and who runs this place (ADR 0021).

use super::{html, Page};
use crate::auth::{self, has_way_in, Key, Me};
use crate::community::{mail_address, Community, Signup};
use crate::door::{Knock, Origin};
use crate::error::{AppError, Result};
use crate::passkey::Place;
use crate::{network, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use chrono::Utc;
use happenings_store::Ticket;
use serde::Deserialize;
use std::time::Duration;

const MINUTES: i64 = 15;
const HOUR: Duration = Duration::from_secs(3600);

#[derive(Template)]
#[template(path = "pages/login.html")]
struct LoginPage {
    page: Page,
    name: String,
    /// What was wrong with the key.
    problem: &'static str,
    passkeys: bool,
    mail: bool,
    open: bool,
    about: bool,
}

async fn login_page(app: &App, problem: &'static str) -> Result<Html<String>> {
    let c = Community::load(app).await?;
    let (passkeys, addresses) = app.store.ways_in().await?;
    html(&LoginPage {
        page: Page::bare("Anmelden"),
        name: network::name(app).await?,
        problem,
        passkeys: passkeys && Place::of(&app.config.public_url).is_some(),
        mail: addresses && app.mailer.is_some(),
        open: c.door(app) == Signup::Open,
        about: c.door(app) != Signup::Closed,
    })
}

pub async fn login(State(app): State<App>) -> Result<Html<String>> {
    login_page(&app, "").await
}

#[derive(Deserialize)]
pub struct LoginForm {
    token: String,
}

pub async fn do_login(
    State(app): State<App>,
    Origin(from): Origin,
    headers: HeaderMap,
    Form(f): Form<LoginForm>,
) -> Result<Response> {
    let token = app.config.admin_token.as_deref();
    let right = || token.is_none_or(|t| auth::same_token(t, f.token.trim()));
    match app.door.knock(&from, right) {
        Knock::Right => {}
        Knock::Wrong => {
            tracing::warn!("somebody tried a wrong admin key");
            let page = login_page(&app, "Das ist nicht der richtige Zugangsschlüssel.").await?;
            return Ok(page.into_response());
        }
        Knock::Wait => {
            let page = login_page(&app, "Das waren zu viele falsche Schlüssel. Warte eine Viertelstunde und versuch es dann noch einmal.").await?;
            return Ok((StatusCode::TOO_MANY_REQUESTS, page).into_response());
        }
    }
    let owner = auth::owner(&app).await?;
    let cookie = auth::sign_in(&app, owner.id, &headers).await?;
    Ok((cookie, Redirect::to("/")).into_response())
}

/// The personal link of somebody without an account. It ends when they get a way in of
/// their own. The device gets a session, so it stays signed in after that.
pub async fn enter(
    State(app): State<App>,
    me: Result<Me>,
    Path(secret): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    let p = app
        .store
        .profile_by_secret(&secret)
        .await?
        .filter(|p| !p.is_owner)
        .ok_or(AppError::NotFound)?;
    if has_way_in(&app, &p).await? {
        return Err(AppError::Login);
    }
    if me.is_ok_and(|Me(m)| m.id == p.id) {
        return Ok(Redirect::to("/").into_response());
    }
    let cookie = auth::sign_in(&app, p.id, &headers).await?;
    Ok((cookie, Redirect::to("/")).into_response())
}

/// Another way in outlives this device, so an admin has to have signed in just now. Whoever has
/// none yet cannot do that.
pub async fn may_add_way_in(app: &App, p: &happenings_store::Profile, key: &Key) -> Result<()> {
    if p.role == happenings_store::Role::Admin && has_way_in(app, p).await? {
        auth::fresh(app, key).await?;
    }
    Ok(())
}

// Something to tell, with one thing to do next.

#[derive(Template)]
#[template(path = "pages/note.html")]
struct NotePage {
    page: Page,
    text: String,
    /// Address, label.
    next: Option<(String, String)>,
}

fn note(title: &str, text: impl Into<String>, next: Option<(&str, &str)>) -> Result<Response> {
    Ok(html(&NotePage {
        page: Page::bare(title),
        text: text.into(),
        next: next.map(|(a, b)| (a.into(), b.into())),
    })?
    .into_response())
}

// Links by mail

/// Writes the mail in the background: how long it takes must not tell whether we know somebody.
pub async fn send_ticket(
    app: &App,
    kind: &'static str,
    email: &str,
    profile: Option<i64>,
    name: &str,
) -> Result<()> {
    let token = auth::token()?;
    let ticket = Ticket {
        kind: kind.into(),
        email: email.into(),
        profile_id: profile,
        name: name.into(),
        expires_at: Utc::now() + chrono::Duration::minutes(MINUTES),
    };
    app.store.add_ticket(&auth::digest(&token), &ticket).await?;
    let place = network::name(app).await?;
    let link = format!("{}/mail/{token}", app.config.public_url);
    let (subject, what) = match kind {
        "login" => (
            format!("Anmelden bei {place}"),
            "Mit diesem Link meldest du dich an:",
        ),
        "join" => (
            format!("Willkommen bei {place}"),
            "Mit diesem Link schließt du deinen Beitritt ab:",
        ),
        _ => (
            format!("Adresse bestätigen für {place}"),
            "Mit diesem Link bestätigst du deine Adresse:",
        ),
    };
    let text = format!(
        "{what}\n\n{link}\n\nEr gilt {MINUTES} Minuten und nur einmal. Wenn du das nicht warst, tu nichts, dann passiert auch nichts.\n"
    );
    let (app, to) = (app.clone(), email.to_owned());
    tokio::spawn(async move {
        if let Some(m) = &app.mailer {
            if let Err(e) = m.write(&to, &subject, text).await {
                tracing::error!("mail for signing in: {e}");
            }
        }
    });
    Ok(())
}

fn look_into_mailbox(email: &str) -> Result<Response> {
    note(
        "Schau in dein Postfach",
        format!("Wenn alles stimmt, ist eine Mail an {email} unterwegs. Der Link darin gilt {MINUTES} Minuten."),
        Some(("/login", "Zurück zum Anmelden")),
    )
}

fn no_address() -> AppError {
    AppError::Invalid("Das sieht nicht wie eine E-Mail-Adresse aus.".into())
}

pub fn too_often() -> AppError {
    AppError::Invalid(
        "Das waren gerade sehr viele Versuche. Probier es in einer Stunde noch einmal.".into(),
    )
}

#[derive(Deserialize)]
pub struct MailForm {
    email: String,
}

pub async fn mail_login(State(app): State<App>, Form(f): Form<MailForm>) -> Result<Response> {
    let email = mail_address(&f.email).ok_or_else(no_address)?;
    if let Some(p) = app.store.profile_by_email(&email).await? {
        // Too many: say the same, send nothing.
        if app.limits.allow(&format!("login {email}"), 4, HOUR) {
            send_ticket(&app, "login", &email, Some(p.id), "").await?;
        }
    }
    look_into_mailbox(&email)
}

#[derive(Template)]
#[template(path = "pages/ticket.html")]
struct TicketPage {
    page: Page,
    text: String,
    button: &'static str,
}

fn gone() -> Result<Response> {
    note(
        "Dieser Link gilt nicht mehr",
        "Er war schon benutzt oder zu alt. Hol dir einen neuen.",
        Some(("/login", "Zum Anmelden")),
    )
}

/// Only asks. Mail programs open links to check them, and that must not use them up.
pub async fn ticket(State(app): State<App>, Path(token): Path<String>) -> Result<Response> {
    let Some(t) = app.store.ticket(&auth::digest(&token)).await? else {
        return gone();
    };
    let place = network::name(&app).await?;
    let (title, text, button) = match t.kind.as_str() {
        "login" => (
            "Anmelden",
            format!("Du meldest dich als {} bei {place} an.", t.email),
            "Anmelden",
        ),
        "join" => (
            "Willkommen",
            format!("Du trittst {place} als {} bei.", t.name),
            "Beitreten",
        ),
        _ => {
            let all = app.store.profiles().await?;
            let who = all.iter().find(|p| Some(p.id) == t.profile_id);
            let who = who.map(|p| p.name.clone()).unwrap_or_default();
            (
                "Adresse bestätigen",
                format!("{} gehört dann zum Konto „{who}“ bei {place}.", t.email),
                "Bestätigen",
            )
        }
    };
    Ok(html(&TicketPage {
        page: Page::bare(title),
        text,
        button,
    })?
    .into_response())
}

pub async fn use_ticket(
    State(app): State<App>,
    Path(token): Path<String>,
    Key(key): Key,
    headers: HeaderMap,
) -> Result<Response> {
    let Some(t) = app.store.take_ticket(&auth::digest(&token)).await? else {
        return gone();
    };
    let (profile, to) = match (t.kind.as_str(), t.profile_id) {
        ("login", Some(id)) => (id, "/"),
        ("join", _) => match app.store.profile_by_email(&t.email).await? {
            Some(p) => (p.id, "/"),
            None => {
                // The door may have been closed since the mail.
                if Community::load(&app).await?.door(&app) != Signup::Open {
                    return Err(closed());
                }
                let p = app.store.create_profile(&t.name, false).await?;
                app.store.set_email(p.id, Some(&t.email)).await?;
                (p.id, "/start")
            }
        },
        ("email", Some(id)) => {
            let linked = auth::by_link(&app, &key).await?;
            if !app.store.set_email(id, Some(&t.email)).await? {
                return Err(AppError::Invalid(
                    "Diese Adresse gehört schon zu einem anderen Konto.".into(),
                ));
            }
            let said = note(
                "Adresse bestätigt",
                format!("Mit {} kannst du dich jetzt anmelden.", t.email),
                Some(("/konto", "Zum Konto")),
            )?;
            // This device came in by the link that has just ended.
            if linked.is_some_and(|p| p.id == id) {
                let cookie = auth::exchange(&app, id, &headers).await?;
                return Ok((cookie, said).into_response());
            }
            return Ok(said);
        }
        _ => return gone(),
    };
    let cookie = auth::sign_in(&app, profile, &headers).await?;
    Ok((cookie, Redirect::to(to)).into_response())
}

// Joining

#[derive(Template)]
#[template(path = "pages/join.html")]
struct JoinPage {
    page: Page,
    name: String,
    code: String,
    mail: bool,
    must_mail: bool,
    rules: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Code {
    code: String,
}

fn closed() -> AppError {
    AppError::Invalid("Hier kommst du nur mit einer gültigen Einladung herein. Frag die Leute, die diese Instanz betreuen.".into())
}

pub async fn join(
    State(app): State<App>,
    me: Result<Me>,
    Query(q): Query<Code>,
) -> Result<Response> {
    if let Ok(Me(p)) = me {
        return note(
            "Du bist schon da",
            format!("Auf diesem Gerät ist {} angemeldet.", p.name),
            Some(("/", "Zur Wand")),
        );
    }
    let c = Community::load(&app).await?;
    let invited = c.door(&app) != Signup::Closed && app.store.invite(&q.code).await?.is_some();
    if !invited && (c.door(&app) != Signup::Open || !q.code.is_empty()) {
        return Err(closed());
    }
    Ok(html(&JoinPage {
        page: Page::bare("Beitreten"),
        name: network::name(&app).await?,
        code: q.code,
        mail: app.mailer.is_some(),
        must_mail: !invited,
        rules: c.rules,
    })?
    .into_response())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct JoinForm {
    code: String,
    name: String,
    email: String,
    agreed: Option<String>,
}

pub fn person_name(s: &str) -> Result<String> {
    let name: String = s
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect();
    if name.is_empty() {
        return Err(AppError::Invalid(
            "Ein Name fehlt noch. Er muss nicht dein echter sein.".into(),
        ));
    }
    Ok(name)
}

pub async fn do_join(
    State(app): State<App>,
    headers: HeaderMap,
    Form(f): Form<JoinForm>,
) -> Result<Response> {
    let c = Community::load(&app).await?;
    let name = person_name(&f.name)?;
    if !c.rules.trim().is_empty() && f.agreed.is_none() {
        return Err(AppError::Invalid(
            "Dafür musst du mit den Regeln einverstanden sein.".into(),
        ));
    }
    let email = match f.email.trim() {
        "" => None,
        e => Some(mail_address(e).ok_or_else(no_address)?),
    }
    .filter(|_| app.mailer.is_some());

    if !f.code.is_empty() {
        if c.door(&app) == Signup::Closed {
            return Err(closed());
        }
        let role = app.store.take_invite(&f.code).await?.ok_or_else(closed)?;
        let p = app.store.create_profile(&name, false).await?;
        app.store.set_role(p.id, role).await?;
        if let Some(e) = email {
            // Says nothing if the address is taken: the link in the mail does.
            if app.limits.allow(&format!("confirm {e}"), 3, HOUR) {
                send_ticket(&app, "email", &e, Some(p.id), "").await?;
            }
        }
        let cookie = auth::sign_in(&app, p.id, &headers).await?;
        return Ok((cookie, Redirect::to("/konto?neu=1")).into_response());
    }

    if c.door(&app) != Signup::Open {
        return Err(closed());
    }
    let email = email.ok_or_else(no_address)?;
    if !app.limits.allow("join", 60, HOUR) {
        return Err(too_often());
    }
    if app.limits.allow(&format!("join {email}"), 3, HOUR) {
        match app.store.profile_by_email(&email).await? {
            // They forgot that they are here already. Only their mailbox learns that.
            Some(p) => send_ticket(&app, "login", &email, Some(p.id), "").await?,
            None => send_ticket(&app, "join", &email, None, &name).await?,
        }
    }
    look_into_mailbox(&email)
}

// Who runs this, by which rules, with which data

#[derive(Template)]
#[template(path = "pages/about.html")]
struct AboutPage {
    page: Page,
    name: String,
    c: Community,
    mail: bool,
    model: bool,
    shares: bool,
    geocoder: String,
    /// Where encrypted copies of the database go.
    cloud: Option<String>,
}

pub async fn about(State(app): State<App>) -> Result<Html<String>> {
    let c = Community::load(&app).await?;
    html(&AboutPage {
        page: Page::bare("Über diese Instanz"),
        name: network::name(&app).await?,
        c,
        mail: app.mailer.is_some(),
        model: app.model().is_some(),
        shares: network::sharing(&app).await?,
        geocoder: url::Url::parse(&app.config.geocoder_url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default(),
        cloud: crate::elsewhere::status(&app).await?.cloud.map(|c| c.host),
    })
}
