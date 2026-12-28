//! An index node (ADR 0017): the place instances call, so that none of them needs an open port.
//!
//! Instances POST records they signed and GET those of others. The index cannot change them,
//! because receivers check the author's signature. It can only leave things out, and it decides
//! whom it lets in: new instances wait until whoever runs the index opens the door.

mod event;
mod outlets;
mod store;
#[cfg(test)]
mod tests_outlets;

pub use store::{Author, Store, Totals};

use askama::Template;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use chrono::{Duration, Utc};
use happenings_network::{self as net, Area, Body, Card, Delivery, Receipt, FORMAT};
use happenings_outlet::Outlet;
use happenings_poster::{Format, Poster};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Mutex;

pub const MAX_DELIVERY: usize = 500;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_PAYLOAD: usize = 16 * 1024;
/// A whole programme in one record.
pub const MAX_ANSWER: usize = 200 * 1024;
const MAX_WAITING: i64 = 200;

#[derive(Clone)]
pub struct Settings {
    pub name: String,
    /// New instances are let in without asking.
    pub open: bool,
    pub token: Option<String>,
    /// Address people reach the index under, for links in previews.
    pub url: String,
    pub tz: chrono_tz::Tz,
    /// Records one instance may keep here.
    pub quota: i64,
    /// Modules that bring events into other networks (ADR 0049).
    pub outlets: Vec<Arc<dyn Outlet>>,
    /// Whom a venue asks that does not want its calendar: a mail or web address.
    pub contact: Option<String>,
}

struct Inner {
    store: Store,
    settings: Settings,
    /// Counting takes seconds with a million events, so visitors share one count.
    overview: Mutex<Option<(Instant, Totals, Vec<Author>)>>,
    pictures: Mutex<HashMap<(Poster, Format), axum::body::Bytes>>,
}

const RECOUNT: std::time::Duration = std::time::Duration::from_secs(300);

impl Inner {
    async fn overview(&self) -> Result<(Totals, Vec<Author>)> {
        let mut known = self.overview.lock().await;
        if let Some((when, totals, open)) = known.as_ref() {
            if when.elapsed() < RECOUNT {
                return Ok((*totals, open.clone()));
            }
        }
        let (totals, open) = (
            self.store.totals().await?,
            self.store.authors("open").await?,
        );
        *known = Some((Instant::now(), totals, open.clone()));
        Ok((totals, open))
    }
}

type App = Arc<Inner>;

struct Error(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(e: E) -> Self {
        Error(e.into())
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        tracing::error!("{:#}", self.0);
        StatusCode::INTERNAL_SERVER_ERROR.into_response()
    }
}

type Result<T> = std::result::Result<T, Error>;

/// Everything but `/static`, which the binary adds. From now on it tells the
/// networks it has outlets for.
pub fn router(store: Store, settings: Settings) -> Router {
    let app = inner(store, settings);
    if !app.settings.outlets.is_empty() {
        outlets::start(app.clone());
    }
    routes(app)
}

fn inner(store: Store, settings: Settings) -> App {
    Arc::new(Inner {
        store,
        settings,
        overview: Mutex::default(),
        pictures: Mutex::default(),
    })
}

fn routes(app: App) -> Router {
    let router = Router::new()
        .route("/", get(home))
        .route("/i/{key}", get(author))
        .route("/i/{key}/.well-known/happenings", get(card))
        .route("/i/{key}/records", get(records))
        .route("/i/{key}/e/{file}", get(event::show))
        .route("/k/{handle}", get(outlets::calendar).post(outlets::close))
        .route("/favicon.ico", get(event::favicon))
        .route("/net/v1/deliver", post(deliver))
        .route("/net/v1/instances", get(instances))
        .route("/net/v1/venues", get(venues))
        .route("/net/v1/offers", get(offers))
        .route("/net/v1/wishes/{key}", get(wishes))
        .route("/net/v1/answers/{key}", get(answers))
        .route("/net/v1/details", get(details))
        .route("/login", post(login))
        .route("/tuer/{key}", post(door))
        .route("/healthz", get(health))
        .layer(DefaultBodyLimit::max(MAX_BYTES))
        .with_state(app.clone());
    // Behind the layers of the index: every outlet has limits of its own.
    app.settings
        .outlets
        .iter()
        .fold(router, |r, o| r.merge(o.routes(app.clone())))
}

/// Clears out once an hour.
pub fn start_tidying(store: Store) {
    tokio::spawn(async move {
        loop {
            if let Err(e) = store.tidy().await {
                tracing::error!("tidy: {e}");
            }
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        }
    });
}

async fn health(State(app): State<App>) -> Result<&'static str> {
    app.store.ping().await?;
    Ok("ok")
}

/// The one way in. Who delivers is not asked: signatures tell whose records they are.
async fn deliver(State(app): State<App>, Json(d): Json<Delivery>) -> Result<Response> {
    let refuse = |code: StatusCode, state: &str| {
        let receipt = Receipt {
            state: state.into(),
            taken: 0,
            refused: d.records.len(),
        };
        (code, Json(receipt)).into_response()
    };
    if d.format > FORMAT || d.records.len() > MAX_DELIVERY || !net::is_key(&d.author) {
        return Ok(refuse(StatusCode::BAD_REQUEST, "invalid"));
    }
    let soon = Utc::now() + Duration::minutes(5);
    // One author per delivery, and only what they signed counts.
    let good: Vec<_> = d
        .records
        .iter()
        .filter(|s| s.payload.len() <= MAX_ANSWER)
        .filter_map(|s| Some((s.open(&d.author).ok()?, s)))
        .filter(|(r, s)| s.payload.len() <= MAX_PAYLOAD || matches!(r.body, Body::Answer(_)))
        .filter(|(r, _)| r.at <= soon && r.id.len() <= 200)
        .collect();
    if good.is_empty() {
        return Ok(refuse(StatusCode::BAD_REQUEST, "invalid"));
    }
    let first = if app.settings.open { "open" } else { "waiting" };
    let state = match app.store.admit(&d.author, first, MAX_WAITING).await? {
        None => return Ok(refuse(StatusCode::TOO_MANY_REQUESTS, "full")),
        Some(s) if s == "blocked" => return Ok(refuse(StatusCode::FORBIDDEN, "blocked")),
        Some(s) => s,
    };
    // While waiting, only the name is kept: enough to decide, nothing to abuse.
    let keep: Vec<_> = if state == "waiting" {
        good.into_iter()
            .filter(|(r, _)| matches!(r.body, Body::Instance { .. }))
            .collect()
    } else if app.store.count(&d.author).await? + good.len() as i64 > app.settings.quota {
        good.into_iter()
            .filter(|(r, _)| matches!(r.body, Body::Gone))
            .collect()
    } else {
        good
    };
    let taken = app.store.put(&keep).await?;
    let receipt = Receipt {
        refused: d.records.len() - keep.len(),
        taken,
        state,
    };
    Ok(Json(receipt).into_response())
}

async fn card(State(app): State<App>, Path(key): Path<String>) -> Result<Response> {
    Ok(match app.store.author(&key).await? {
        Some(a) if a.state == "open" => Json(Card {
            format: FORMAT,
            name: a.name,
            records: format!("/i/{}/records", a.key),
            key: a.key,
            paged: true,
        })
        .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Ask {
    since: i64,
    near: Option<String>,
}

impl Ask {
    fn area(&self) -> Option<Area> {
        self.near.as_deref().and_then(|n| n.parse().ok())
    }
}

async fn records(
    State(app): State<App>,
    Path(key): Path<String>,
    Query(ask): Query<Ask>,
) -> Result<Response> {
    let open = app
        .store
        .author(&key)
        .await?
        .is_some_and(|a| a.state == "open");
    if !open {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    let page = app.store.page(&key, ask.since, ask.area()).await?;
    Ok(Json(page).into_response())
}

async fn instances(State(app): State<App>, Query(ask): Query<Ask>) -> Result<Response> {
    Ok(Json(app.store.neighbours(ask.area()).await?).into_response())
}

#[derive(Deserialize)]
struct Around {
    near: String,
    /// Key of whoever asks: they know their own venues.
    #[serde(default)]
    but: String,
}

/// Venues in an area and what is on there (ADR 0033). Which of them fit somebody is worked out
/// by whoever asks; nothing about that person comes here.
async fn venues(State(app): State<App>, Query(q): Query<Around>) -> Result<Response> {
    let Ok(area) = q.near.parse() else {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    };
    Ok(Json(app.store.venues(area, &q.but).await?).into_response())
}

// Instances that read for others (ADR 0022). Everything here is about public pages, so
// nobody has to prove who they are.

async fn offers(State(app): State<App>) -> Result<Response> {
    Ok(Json(app.store.offers().await?).into_response())
}

/// Wishes this instance may fulfil and nobody has.
async fn wishes(State(app): State<App>, Path(key): Path<String>) -> Result<Response> {
    if !net::is_key(&key) {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    Ok(Json(app.store.wishes(&key).await?).into_response())
}

/// Answers for this instance.
async fn answers(State(app): State<App>, Path(key): Path<String>) -> Result<Response> {
    if !net::is_key(&key) {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    Ok(Json(app.store.answers(&key).await?).into_response())
}

#[derive(Deserialize)]
struct About {
    url: String,
}

/// What is known about the event with this page (ADR 0025).
async fn details(State(app): State<App>, Query(q): Query<About>) -> Result<Response> {
    Ok(Json(app.store.details(&q.url).await?).into_response())
}

// The page for people

struct Row {
    key: String,
    name: String,
    fingerprint: String,
    events: i64,
}

impl From<Author> for Row {
    fn from(a: Author) -> Self {
        Row {
            fingerprint: net::fingerprint(&a.key),
            name: if a.name.is_empty() {
                "Ohne Namen".into()
            } else {
                a.name
            },
            key: a.key,
            events: a.events,
        }
    }
}

#[derive(Template)]
#[template(path = "index.html")]
struct Home {
    base: String,
    name: String,
    totals: Totals,
    open: Vec<Row>,
    waiting: Vec<Row>,
    blocked: Vec<Row>,
    operator: bool,
    has_token: bool,
    admits: bool,
}

#[derive(Template)]
#[template(path = "author.html")]
struct AuthorPage {
    index: String,
    row: Row,
    host: String,
    /// Path and name of its venues in other networks.
    calendars: Vec<(String, String)>,
}

fn pass(token: &str) -> String {
    let digest = Sha256::digest(format!("index:{token}"));
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn is_operator(app: &App, headers: &HeaderMap) -> bool {
    let Some(token) = &app.settings.token else {
        return false;
    };
    let wanted = format!("index={}", pass(token));
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .any(|c| c.trim() == wanted)
}

fn page(t: &impl Template) -> Result<Response> {
    Ok((
        [(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        )],
        Html(t.render()?),
    )
        .into_response())
}

async fn home(State(app): State<App>, headers: HeaderMap) -> Result<Response> {
    let operator = is_operator(&app, &headers);
    let rows = |list: Vec<Author>| list.into_iter().map(Row::from).collect::<Vec<_>>();
    let (waiting, blocked) = if operator {
        (
            rows(app.store.authors("waiting").await?),
            rows(app.store.authors("blocked").await?),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let (totals, open) = app.overview().await?;
    page(&Home {
        base: app.settings.url.clone(),
        name: app.settings.name.clone(),
        totals,
        open: rows(open),
        waiting,
        blocked,
        operator,
        has_token: app.settings.token.is_some(),
        admits: app.settings.open,
    })
}

async fn author(
    State(app): State<App>,
    Path(key): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    let Some(a) = app.store.author(&key).await?.filter(|a| a.state == "open") else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let calendars = outlets::names(&app, &key).await?;
    page(&AuthorPage {
        calendars,
        index: app.settings.name.clone(),
        row: a.into(),
        host: headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or_default()
            .to_owned(),
    })
}

#[derive(Deserialize)]
struct LoginForm {
    token: String,
}

async fn login(State(app): State<App>, headers: HeaderMap, Form(f): Form<LoginForm>) -> Response {
    let right = app
        .settings
        .token
        .as_deref()
        .is_some_and(|t| pass(t) == pass(f.token.trim()));
    if !right {
        // Guessing takes its time.
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        return Redirect::to("/#betreiben").into_response();
    }
    let secure = match headers.get("x-forwarded-proto") {
        Some(p) if p == "https" => "; Secure",
        _ => "",
    };
    let cookie = format!(
        "index={}; Path=/; HttpOnly; SameSite=Strict; Max-Age=2592000{secure}",
        pass(f.token.trim())
    );
    ([(header::SET_COOKIE, cookie)], Redirect::to("/#betreiben")).into_response()
}

#[derive(Deserialize)]
struct DoorForm {
    state: String,
}

async fn door(
    State(app): State<App>,
    Path(key): Path<String>,
    headers: HeaderMap,
    Form(f): Form<DoorForm>,
) -> Result<Response> {
    // The cookie is SameSite=Strict, so other pages cannot send this form.
    if !is_operator(&app, &headers) {
        return Ok(StatusCode::FORBIDDEN.into_response());
    }
    if matches!(f.state.as_str(), "open" | "waiting" | "blocked") {
        app.store.set_state(&key, &f.state).await?;
        *app.overview.lock().await = None;
    }
    Ok(Redirect::to("/#betreiben").into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body as Http;
    use axum::http::Request;
    use happenings_core::EventCandidate;
    use happenings_network::{Identity, Passed, Signed, Snapshot, Venue};
    use tower::ServiceExt;

    fn settings(open: bool) -> Settings {
        Settings {
            name: "Test".into(),
            open,
            token: Some("auf".into()),
            url: "https://index.example".into(),
            tz: chrono_tz::Europe::Berlin,
            quota: 1000,
            outlets: Vec::new(),
            contact: None,
        }
    }

    fn say(who: &Identity, id: &str, minutes: i64, body: Body) -> Signed {
        who.sign(id, Utc::now() - Duration::minutes(minutes), body)
    }

    fn venue(name: &str, lat: f64) -> Body {
        Body::Venue(Venue {
            name: name.into(),
            lat: Some(lat),
            lon: Some(7.1),
            ..Venue::default()
        })
    }

    fn event(venue: &str, title: &str) -> Body {
        let event = EventCandidate {
            performers: vec!["Lotte Fluss".into()],
            ..EventCandidate::new(title, Utc::now() + Duration::days(3))
        };
        Body::Event {
            venue: venue.into(),
            event: Box::new(event),
        }
    }

    async fn call(r: &Router, request: Request<Http>) -> (StatusCode, String) {
        let answer = r.clone().oneshot(request).await.unwrap();
        let status = answer.status();
        let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn send(r: &Router, who: &Identity, records: Vec<Signed>) -> (StatusCode, Receipt) {
        let body = serde_json::to_string(&Delivery {
            format: FORMAT,
            author: who.key(),
            records,
        })
        .unwrap();
        let request = Request::post("/net/v1/deliver")
            .header("content-type", "application/json")
            .body(Http::from(body))
            .unwrap();
        let (status, body) = call(r, request).await;
        (status, serde_json::from_str(&body).unwrap())
    }

    async fn read(r: &Router, path: &str) -> (StatusCode, String) {
        call(r, Request::get(path).body(Http::empty()).unwrap()).await
    }

    async fn titles(r: &Router, who: &Identity, query: &str) -> (Vec<String>, i64) {
        let (_, body) = read(r, &format!("/i/{}/records{query}", who.key())).await;
        let page: Snapshot = serde_json::from_str(&body).unwrap();
        let ids = page
            .records
            .iter()
            .map(|s| s.open(&who.key()).unwrap().id)
            .collect();
        (ids, page.cursor.unwrap())
    }

    #[tokio::test]
    async fn new_instances_wait_at_the_door() {
        let r = router(Store::in_memory().await.unwrap(), settings(false));
        let tal = Identity::from_seed(&"0a".repeat(32)).unwrap();
        let hello = || {
            let name = "Tal".into();
            vec![
                say(
                    &tal,
                    "instance",
                    1,
                    Body::Instance {
                        name,
                        networks: Vec::new(),
                    },
                ),
                say(&tal, "venue/a", 1, venue("Hof", 51.2)),
            ]
        };
        let (_, receipt) = send(&r, &tal, hello()).await;
        assert_eq!((receipt.state.as_str(), receipt.taken), ("waiting", 1));
        let card = format!("/i/{}/.well-known/happenings", tal.key());
        assert_eq!(read(&r, &card).await.0, StatusCode::NOT_FOUND);
        assert!(!read(&r, "/").await.1.contains("Tal"), "names wait, too");

        let door = |cookie: &str| {
            Request::post(format!("/tuer/{}", tal.key()))
                .header("cookie", cookie)
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Http::from("state=open"))
                .unwrap()
        };
        assert_eq!(call(&r, door("index=x")).await.0, StatusCode::FORBIDDEN);
        call(&r, door(&format!("index={}", pass("auf")))).await;
        assert_eq!(read(&r, &card).await.0, StatusCode::OK);
        assert_eq!(
            send(&r, &tal, hello()).await.1.taken,
            2,
            "now with its venue"
        );
    }

    #[tokio::test]
    async fn pages_carry_changes_only() {
        let r = router(Store::in_memory().await.unwrap(), settings(true));
        let tal = Identity::from_seed(&"0a".repeat(32)).unwrap();
        let berg = Identity::from_seed(&"0b".repeat(32)).unwrap();
        let first = vec![
            say(&tal, "venue/near", 9, venue("Hof", 51.2)),
            say(&tal, "venue/far", 9, venue("Kubus", 48.1)),
            say(&tal, "event/1", 9, event("venue/near", "Chor")),
            say(&tal, "event/2", 9, event("venue/far", "Weit weg")),
        ];
        let old = first[2].clone();
        assert_eq!(send(&r, &tal, first).await.1.taken, 4);
        let (all, _) = titles(&r, &tal, "").await;
        assert!(all.contains(&"event/2".to_owned()));
        let (near, cursor) = titles(&r, &tal, "?near=51.3,7.2,50").await;
        assert!(near.contains(&"event/1".into()) && !near.contains(&"event/2".into()));

        // A new version comes with its venue; nothing else is repeated.
        send(
            &r,
            &tal,
            vec![say(&tal, "event/1", 5, event("venue/near", "Chor II"))],
        )
        .await;
        let (next, cursor) = titles(&r, &tal, &format!("?since={cursor}")).await;
        assert_eq!(next, ["venue/near", "event/1"]);
        // Withdrawn, and an old version cannot bring it back.
        send(&r, &tal, vec![say(&tal, "event/1", 1, Body::Gone)]).await;
        assert_eq!(send(&r, &tal, vec![old]).await.1.taken, 0);
        assert_eq!(
            titles(&r, &tal, &format!("?since={cursor}")).await.0,
            ["event/1"]
        );

        // Nobody can speak for somebody else.
        let (status, _) = send(&r, &tal, vec![say(&berg, "event/9", 1, Body::Gone)]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let near = read(&r, "/net/v1/instances?near=51.3,7.2,50").await.1;
        assert!(near.contains(&tal.key()) && near.contains(r#""venues":1"#));
    }

    #[tokio::test]
    async fn venues_come_with_what_is_on_there() {
        let store = Store::in_memory().await.unwrap();
        let r = router(store.clone(), settings(true));
        let tal = Identity::from_seed(&"0a".repeat(32)).unwrap();
        let mut all = vec![
            say(&tal, "venue/a", 9, venue("Hof", 51.2)),
            say(&tal, "venue/far", 9, venue("Kubus", 48.1)),
            say(&tal, "event/far", 9, event("venue/far", "Weit weg")),
        ];
        all.extend((0..20).map(|i| {
            let id = format!("event/{i}");
            say(&tal, &id, 9, event("venue/a", "Chor"))
        }));
        send(&r, &tal, all).await;
        let ask = |but: String| format!("/net/v1/venues?near=51.3,7.2,50&but={but}");
        let told = |body: String| -> Vec<Passed> { serde_json::from_str(&body).unwrap() };
        let found = told(read(&r, &ask(String::new())).await.1);
        assert_eq!(found.len(), 13, "one venue, its next twelve events");
        let first = found[0].signed.open(&tal.key()).unwrap();
        assert!(matches!(first.body, Body::Venue(v) if v.name == "Hof"));
        assert!(told(read(&r, &ask(tal.key())).await.1).is_empty());
        let (status, _) = read(&r, "/net/v1/venues?near=hier").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        store.set_state(&tal.key(), "waiting").await.unwrap();
        assert!(told(read(&r, &ask(String::new())).await.1).is_empty());
    }

    #[tokio::test]
    async fn a_shared_link_shows_the_poster_to_everyone() {
        let store = Store::in_memory().await.unwrap();
        let r = router(store.clone(), settings(true));
        let tal = Identity::from_seed(&"0a".repeat(32)).unwrap();
        let mut hof = Venue {
            name: "Hof 12".into(),
            city: "Wuppertal".into(),
            ..Venue::default()
        };
        (hof.paper, hof.ink) = (Some("#ff9fc6".into()), Some("#7a0019".into()));
        let all = vec![
            say(&tal, "venue/a", 1, Body::Venue(hof)),
            say(&tal, "event/7", 1, event("venue/a", "Lotte <Fluss>")),
        ];
        send(&r, &tal, all).await;
        let path = format!("/i/{}/e/7", tal.key());
        let (status, html) = read(&r, &path).await;
        assert_eq!(status, StatusCode::OK);
        let image = format!("content=\"https://index.example{path}.png\"");
        assert!(
            html.contains(&image) && html.contains("--wall:#ff9fc6"),
            "{html}"
        );
        assert!(html.contains("Hof 12, Wuppertal") && !html.contains("<Fluss>"));
        assert!(read(&r, &format!("{path}.png")).await.1.contains("PNG"));
        assert!(read(&r, &format!("{path}.png?format=story"))
            .await
            .0
            .is_success());
        assert!(read(&r, &format!("{path}.ics"))
            .await
            .1
            .contains("SUMMARY:Lotte <Fluss>"));
        for no in ["8", "7.exe", "../venue/a"] {
            let path = format!("/i/{}/e/{no}", tal.key());
            assert_eq!(read(&r, &path).await.0, StatusCode::NOT_FOUND, "{no}");
        }
        // An event with a look of its own.
        let mut own = event("venue/a", "Lotte");
        if let Body::Event { event, .. } = &mut own {
            event.look = Some(happenings_core::look::Look {
                paper: "#102a72".into(),
                ink: "#ffe34d".into(),
                face: None,
            });
        }
        send(&r, &tal, vec![say(&tal, "event/8", 2, own)]).await;
        let html = read(&r, &format!("/i/{}/e/8", tal.key())).await.1;
        assert!(html.contains("--wall:#102a72"), "{html}");
        store.set_state(&tal.key(), "waiting").await.unwrap();
        assert_eq!(read(&r, &path).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn quota_and_blocking() {
        let store = Store::in_memory().await.unwrap();
        let few = Settings {
            quota: 2,
            ..settings(true)
        };
        let r = router(store.clone(), few);
        let tal = Identity::from_seed(&"0a".repeat(32)).unwrap();
        let three = (0..3)
            .map(|i| say(&tal, &format!("venue/{i}"), 1, venue("x", 1.0)))
            .collect();
        assert_eq!(send(&r, &tal, three).await.1.taken, 0);
        store.set_state(&tal.key(), "blocked").await.unwrap();
        let (status, _) = send(&r, &tal, vec![say(&tal, "venue/1", 0, Body::Gone)]).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
}
