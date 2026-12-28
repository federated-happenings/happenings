//! Brings events into the Fediverse (ADR 0049): every calendar of an index becomes an account
//! that people follow from Mastodon, Gancio, Mobilizon or GoToSocial. A module of its own: it
//! gets news through [`Outlet`] and keeps its key, followers and deliveries in its own file.

mod documents;
mod sign;
mod store;

pub use documents::MIME;
pub use sign::Key;

use anyhow::Context;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, OriginalUri, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::Router;
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use documents::{dated, document, Account};
use futures::StreamExt;
use happenings_outlet::{Answer, News, Notice, Outlet, Shelf};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sign::Request;
use std::collections::HashMap;
use std::sync::Arc;
use store::{Parcel, Store};
use tokio::sync::{Notify, OnceCell, Semaphore};
use url::Url;

pub const NETWORK: &str = "activitypub";

/// How often we look whether something waits to be tried again.
const PAUSE: std::time::Duration = std::time::Duration::from_secs(15);
const BATCH: i64 = 200;
/// Servers we deliver to at the same time.
const AT_ONCE: usize = 8;
/// Accounts we look up at the same time. Everybody can make us do that.
const LOOKUPS: usize = 16;
const MAX_MESSAGE: usize = 256 * 1024;
const MAX_ACTOR: usize = 512 * 1024;
/// Events a new follower gets to see at once, and in the outbox, which Gancio reads.
const FIRST: usize = 10;
/// Time for a server to take in that we said yes.
const SETTLE: Duration = Duration::seconds(30);

pub struct Settings {
    /// Address of the index, without a slash at the end.
    pub base: String,
    pub tz: Tz,
    /// Has to keep away from the local network by itself.
    pub http: reqwest::Client,
    /// For trying things out: other servers may be anywhere and without HTTPS.
    pub private: bool,
}

struct Inner {
    store: Store,
    settings: Settings,
    key: OnceCell<Key>,
    lookups: Semaphore,
    /// Something should be delivered now.
    hurry: Notify,
}

/// The module for the Fediverse.
#[derive(Clone)]
pub struct ActivityPub(Arc<Inner>);

impl ActivityPub {
    /// `path`: its own file.
    pub async fn open(path: &std::path::Path, settings: Settings) -> anyhow::Result<Self> {
        Ok(Self::with(Store::open(path).await?, settings))
    }

    /// Forgets everything at the end, for tests.
    pub async fn in_memory(settings: Settings) -> anyhow::Result<Self> {
        Ok(Self::with(Store::in_memory().await?, settings))
    }

    fn with(store: Store, settings: Settings) -> Self {
        ActivityPub(Arc::new(Inner {
            store,
            settings,
            key: OnceCell::new(),
            lookups: Semaphore::new(LOOKUPS),
            hurry: Notify::new(),
        }))
    }

    /// Hands over everything that is due.
    pub async fn deliver(&self, now: DateTime<Utc>) -> anyhow::Result<()> {
        // Ends, because what cannot be handed over is not due any more.
        loop {
            let due = self.0.store.due(now, BATCH).await?;
            if due.is_empty() {
                return Ok(());
            }
            carry(&self.0, due, now).await?;
        }
    }

    pub async fn followers(&self, calendar: &str) -> anyhow::Result<i64> {
        Ok(self.0.store.followers(calendar).await?)
    }
}

impl Outlet for ActivityPub {
    fn network(&self) -> &'static str {
        NETWORK
    }

    fn digest(&self, n: &Notice) -> String {
        let event = account(&self.0, &n.calendar).event(n, self.0.settings.tz);
        let digest = Sha256::digest(event.to_string());
        digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
    }

    fn heard<'a>(&'a self, calendar: &'a str) -> Answer<'a, bool> {
        Box::pin(async move { Ok(self.0.store.followers(calendar).await? > 0) })
    }

    fn tell<'a>(&'a self, news: News<'a>, now: DateTime<Utc>) -> Answer<'a, ()> {
        Box::pin(async move {
            let app = &self.0;
            let (calendar, message) = match news {
                News::New(n) => (n.calendar.as_str(), say(app, "Create", n, now)),
                News::Changed(n) => (n.calendar.as_str(), say(app, "Update", n, now)),
                News::Withdrawn { calendar, page } => {
                    (calendar, account(app, calendar).delete(page, now))
                }
                News::Closed { calendar } => (calendar, account(app, calendar).farewell(now)),
            };
            let body = [document(message).to_string()];
            for inbox in app.store.inboxes(calendar).await? {
                app.store.send(calendar, &inbox, &body, now).await?;
            }
            if matches!(news, News::Closed { .. }) {
                app.store.let_go(calendar).await?;
            }
            app.hurry.notify_one();
            Ok(())
        })
    }

    fn routes(&self, shelf: Arc<dyn Shelf>) -> Router {
        Router::new()
            .route("/.well-known/webfinger", get(webfinger))
            .route("/ap/{handle}", get(actor))
            .route("/ap/{handle}/inbox", post(inbox))
            .route("/ap/{handle}/outbox", get(outbox))
            .route("/ap/{handle}/followers", get(followers))
            .route("/ap-inbox", post(shared_inbox))
            .layer(DefaultBodyLimit::max(MAX_MESSAGE))
            .with_state(Desk {
                app: Arc::clone(&self.0),
                shelf,
            })
    }

    fn wants(&self, headers: &HeaderMap) -> bool {
        let accept = headers.get(header::ACCEPT).and_then(|a| a.to_str().ok());
        accept.is_some_and(documents::wanted)
    }

    fn show(&self, n: &Notice) -> Option<Response> {
        let event = account(&self.0, &n.calendar).event(n, self.0.settings.tz);
        Some(answer(dated(event, n)))
    }

    fn address(&self, calendar: &str) -> String {
        format!("@{calendar}@{}", host(&self.0))
    }

    fn start(&self) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                if let Err(e) = me.deliver(Utc::now()).await {
                    tracing::error!("fediverse: {e:#}");
                }
                let _ = tokio::time::timeout(PAUSE, me.0.hurry.notified()).await;
            }
        });
    }
}

/// What requests need: us and the index.
#[derive(Clone)]
struct Desk {
    app: Arc<Inner>,
    shelf: Arc<dyn Shelf>,
}

struct Error(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(e: E) -> Self {
        Error(e.into())
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        tracing::error!("fediverse: {:#}", self.0);
        StatusCode::INTERNAL_SERVER_ERROR.into_response()
    }
}

type Result<T> = std::result::Result<T, Error>;

fn account<'a>(app: &'a Inner, handle: &'a str) -> Account<'a> {
    Account {
        base: &app.settings.base,
        handle,
    }
}

/// Name of the index in the Fediverse: the part behind the second @.
fn host(app: &Inner) -> String {
    let base = &app.settings.base;
    base.split_once("://").map_or(base.as_str(), |u| u.1).into()
}

fn say(app: &Inner, verb: &str, n: &Notice, at: DateTime<Utc>) -> Value {
    let account = account(app, &n.calendar);
    account.say(verb, dated(account.event(n, app.settings.tz), n), at)
}

async fn key(app: &Inner) -> anyhow::Result<&Key> {
    app.key
        .get_or_try_init(|| async {
            let pem = match app.store.key().await? {
                Some(pem) => pem,
                None => {
                    let new = tokio::task::spawn_blocking(Key::generate).await??;
                    app.store.keep_key(&new).await?;
                    app.store.key().await?.context("key is gone")?
                }
            };
            Ok(Key::from_pem(&pem)?)
        })
        .await
}

// Delivering

async fn carry(app: &Inner, due: Vec<Parcel>, now: DateTime<Utc>) -> anyhow::Result<()> {
    let key = key(app).await?;
    let mut by_inbox: HashMap<String, Vec<Parcel>> = HashMap::new();
    for p in due {
        by_inbox.entry(p.inbox.clone()).or_default().push(p);
    }
    let done: Vec<anyhow::Result<()>> = futures::stream::iter(by_inbox.into_values())
        .map(|parcels| hand_over(app, key, parcels, now))
        .buffer_unordered(AT_ONCE)
        .collect()
        .await;
    done.into_iter().collect()
}

/// One server's parcels, one after the other. If one fails, the rest waits with it.
async fn hand_over(
    app: &Inner,
    key: &Key,
    parcels: Vec<Parcel>,
    now: DateTime<Utc>,
) -> anyhow::Result<()> {
    for p in parcels {
        match hand(app, key, &p).await {
            Ok(s) if s.is_success() => app.store.arrived(p.id).await?,
            Ok(StatusCode::GONE) => {
                tracing::info!("fediverse: {} is gone", p.inbox);
                return Ok(app.store.abandon(&p.inbox).await?);
            }
            // They have read it and do not want it. Asking again would not change that.
            Ok(s) if refused(s) => {
                tracing::warn!("fediverse: {} says {s}", p.inbox);
                app.store.arrived(p.id).await?;
            }
            answer => {
                let why = answer.map_or_else(|e| format!("{e:#}"), |s| s.to_string());
                tracing::warn!("fediverse: {} later: {why}", p.inbox);
                return Ok(app.store.postpone(p.id, now).await?);
            }
        }
    }
    Ok(())
}

fn refused(s: StatusCode) -> bool {
    use StatusCode as S;
    s.is_client_error() && ![S::UNAUTHORIZED, S::REQUEST_TIMEOUT, S::TOO_MANY_REQUESTS].contains(&s)
}

/// An address of another server that we are willing to call.
fn public(app: &Inner, address: &str) -> Option<Url> {
    let url = Url::parse(address).ok()?;
    let private = app.settings.private;
    let named = matches!(url.host(), Some(url::Host::Domain(d)) if d.contains('.'));
    let plain = url.username().is_empty() && url.password().is_none();
    ((private && url.has_host()) || (url.scheme() == "https" && named && url.port().is_none()))
        .then_some(url)
        .filter(|_| plain)
}

/// As it stands in the Host header.
fn host_of(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.into(),
    }
}

fn signed(
    app: &Inner,
    key: &Key,
    handle: &str,
    url: Url,
    body: Option<String>,
) -> anyhow::Result<reqwest::RequestBuilder> {
    let http = &app.settings.http;
    let target = &url[url::Position::BeforePath..url::Position::AfterQuery];
    let headers = key.sign(
        &account(app, handle).key_id(),
        &host_of(&url),
        target,
        body.as_deref().map(str::as_bytes),
        Utc::now(),
    )?;
    let mut request = match body {
        Some(b) => http.post(url).header("content-type", MIME).body(b),
        None => http.get(url),
    };
    request = request.header("accept", MIME);
    for (name, value) in headers {
        request = request.header(name, value);
    }
    Ok(request)
}

async fn hand(app: &Inner, key: &Key, p: &Parcel) -> anyhow::Result<StatusCode> {
    let url = public(app, &p.inbox).context("address")?;
    let request = signed(app, key, &p.handle, url, Some(p.body.clone()))?;
    Ok(request.send().await?.status())
}

// What others ask

fn answer(v: Value) -> Response {
    (
        [
            (header::CONTENT_TYPE, MIME),
            (header::VARY, "Accept"),
            (header::CACHE_CONTROL, "public, max-age=180"),
        ],
        document(v).to_string(),
    )
        .into_response()
}

fn missing() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

#[derive(Deserialize)]
struct Who {
    resource: String,
}

async fn webfinger(State(d): State<Desk>, Query(q): Query<Who>) -> Result<Response> {
    let host = host(&d.app);
    let base = format!("{}/ap/", d.app.settings.base);
    let handle = match q.resource.strip_prefix("acct:") {
        Some(who) => who
            .trim_start_matches('@')
            .rsplit_once('@')
            .filter(|(_, h)| h.eq_ignore_ascii_case(&host))
            .map(|(name, _)| name.to_lowercase()),
        None => q.resource.strip_prefix(&base).map(str::to_owned),
    };
    let Some(handle) = handle else {
        return Ok(missing());
    };
    let Some(c) = d.shelf.calendar(NETWORK, &handle).await? else {
        return Ok(missing());
    };
    let headers = [
        (header::CONTENT_TYPE, "application/jrd+json"),
        (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
    ];
    let about = account(&d.app, &handle).webfinger(&host, &c.page);
    Ok((headers, about.to_string()).into_response())
}

/// An account for servers. People are led to the calendar's page.
async fn actor(
    State(d): State<Desk>,
    Path(handle): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    let Some(c) = d.shelf.calendar(NETWORK, &handle).await? else {
        return Ok(missing());
    };
    let accept = headers.get(header::ACCEPT).and_then(|a| a.to_str().ok());
    if !accept.is_some_and(documents::wanted) {
        return Ok(([(header::VARY, "Accept")], Redirect::to(&c.page)).into_response());
    }
    let key = key(&d.app).await?;
    Ok(answer(account(&d.app, &handle).actor(&c, key.public_pem())))
}

/// Messages about what is coming up, as if just told.
async fn programme(d: &Desk, handle: &str) -> Result<Vec<Value>> {
    let all = d.shelf.programme(NETWORK, handle, FIRST).await?;
    Ok(all
        .iter()
        .map(|n| say(&d.app, "Create", n, n.first))
        .collect())
}

async fn outbox(State(d): State<Desk>, Path(handle): Path<String>) -> Result<Response> {
    if d.shelf.calendar(NETWORK, &handle).await?.is_none() {
        return Ok(missing());
    }
    let id = format!("{}/outbox", account(&d.app, &handle).id());
    let items = programme(&d, &handle).await?;
    Ok(answer(json!({
        "id": id,
        "type": "OrderedCollection",
        "totalItems": items.len(),
        // Inside, because Gancio and others then need not ask twice.
        "first": {
            "id": format!("{id}#first"),
            "type": "OrderedCollectionPage",
            "partOf": id,
            "orderedItems": items,
        },
    })))
}

/// Only how many. Who follows whom is nobody's business.
async fn followers(State(d): State<Desk>, Path(handle): Path<String>) -> Result<Response> {
    if d.shelf.calendar(NETWORK, &handle).await?.is_none() {
        return Ok(missing());
    }
    Ok(answer(json!({
        "id": account(&d.app, &handle).followers(),
        "type": "OrderedCollection",
        "totalItems": d.app.store.followers(&handle).await?,
    })))
}

/// What is in the inbox, as far as we care.
enum Ask {
    Follow {
        handle: String,
    },
    Unfollow {
        handle: String,
    },
    /// An account says it is gone.
    Farewell,
}

fn understand(app: &Inner, message: &Value, actor: &str, to: Option<&str>) -> Option<Ask> {
    let id = |v: &Value| v.as_str().or(v["id"].as_str()).map(str::to_owned);
    let base = format!("{}/ap/", app.settings.base);
    let ours = |v: &Value| id(v)?.strip_prefix(&base).map(str::to_owned);
    let object = &message["object"];
    match message["type"].as_str()? {
        "Follow" => Some(Ask::Follow {
            handle: ours(object)?,
        }),
        // Some send only the id of what they take back. Then the inbox tells who is meant.
        "Undo" if object.is_string() => Some(Ask::Unfollow { handle: to?.into() }),
        "Undo" if object["type"] == "Follow" => Some(Ask::Unfollow {
            handle: ours(&object["object"])?,
        }),
        "Delete" if id(object)? == actor => Some(Ask::Farewell),
        // Answers, likes and shares. Nobody reads them here, and the profile says so.
        _ => None,
    }
}

async fn inbox(
    State(d): State<Desk>,
    Path(handle): Path<String>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    receive(&d, Some(&handle), &uri, &headers, &body).await
}

async fn shared_inbox(
    State(d): State<Desk>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    receive(&d, None, &uri, &headers, &body).await
}

/// Any status, with a type that Gancio takes for an answer.
fn status(s: StatusCode) -> Response {
    (s, [(header::CONTENT_TYPE, MIME)], "{}").into_response()
}

async fn receive(
    d: &Desk,
    to: Option<&str>,
    uri: &axum::http::Uri,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response> {
    let app = &d.app;
    let Ok(message) = serde_json::from_slice::<Value>(body) else {
        return Ok(status(StatusCode::BAD_REQUEST));
    };
    let actor = &message["actor"];
    let Some(actor) = actor.as_str().or(actor["id"].as_str()) else {
        return Ok(status(StatusCode::BAD_REQUEST));
    };
    let Some(ask) = understand(app, &message, actor, to) else {
        return Ok(status(StatusCode::ACCEPTED));
    };
    let Some(address) = public(app, actor) else {
        return Ok(status(StatusCode::BAD_REQUEST));
    };
    // Every deleted account of the whole Fediverse is reported to everybody.
    if matches!(ask, Ask::Farewell) && !app.store.follows(actor).await? {
        return Ok(status(StatusCode::ACCEPTED));
    }
    let handle = match &ask {
        Ask::Follow { handle } => handle.clone(),
        Ask::Unfollow { handle } => handle.clone(),
        Ask::Farewell => String::new(),
    };
    if matches!(ask, Ask::Follow { .. }) && d.shelf.calendar(NETWORK, &handle).await?.is_none() {
        return Ok(status(StatusCode::NOT_FOUND));
    }

    let mut plain: HashMap<String, String> = HashMap::new();
    for (name, value) in headers {
        if let Ok(v) = value.to_str() {
            plain.insert(name.as_str().into(), v.into());
        }
    }
    // A proxy may have changed it, and what was meant for others is not for us.
    plain.insert("host".into(), host(app));
    let request = Request {
        target: uri.path_and_query().map_or("/", |p| p.as_str()),
        headers: &plain,
        body,
    };
    let now = Utc::now();
    if !matches!(ask, Ask::Farewell) {
        if let Err(e) = request.plausible(now) {
            tracing::debug!("fediverse: {actor}: {e}");
            return Ok(status(StatusCode::UNAUTHORIZED));
        }
    }
    let Ok(_seat) = app.lookups.try_acquire() else {
        return Ok(status(StatusCode::SERVICE_UNAVAILABLE));
    };
    let them = look_up(app, &handle, address.clone()).await;
    if matches!(ask, Ask::Farewell) {
        // Their key is gone with them. That the account is, we can see for ourselves.
        if matches!(them, Ok(None)) {
            app.store.forget(actor).await?;
        }
        return Ok(status(StatusCode::ACCEPTED));
    }
    let them = match them {
        Ok(Some(v)) => v,
        Ok(None) => return Ok(status(StatusCode::UNAUTHORIZED)),
        Err(e) => {
            tracing::warn!("fediverse: cannot look up {actor}: {e:#}");
            return Ok(status(StatusCode::UNAUTHORIZED));
        }
    };
    let pem = key_of(&them, actor, request.key_id().as_deref());
    let right = pem.is_some_and(|pem| match request.verify(pem, now) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("fediverse: {actor}: {e}");
            false
        }
    });
    if !right {
        return Ok(status(StatusCode::UNAUTHORIZED));
    }

    match ask {
        Ask::Unfollow { handle } => app.store.unfollow(&handle, actor).await?,
        Ask::Follow { handle } => {
            let own = them["inbox"].as_str();
            let inbox = them["endpoints"]["sharedInbox"].as_str().or(own);
            // On the same server, so that nobody can have us write to somebody else.
            let inbox =
                inbox.filter(|i| public(app, i).is_some_and(|i| i.origin() == address.origin()));
            let Some(inbox) = inbox else {
                return Ok(status(StatusCode::BAD_REQUEST));
            };
            let Some(new) = app.store.follow(&handle, actor, inbox).await? else {
                return Ok(status(StatusCode::SERVICE_UNAVAILABLE));
            };
            let yes = account(app, &handle).accept(&message, now);
            app.store.send(&handle, inbox, &[text(yes)], now).await?;
            if new {
                // Whoever hears of events before the yes throws them away.
                let bodies: Vec<_> = programme(d, &handle).await?.into_iter().map(text).collect();
                app.store
                    .send(&handle, inbox, &bodies, now + SETTLE)
                    .await?;
            }
            app.hurry.notify_one();
        }
        Ask::Farewell => {}
    }
    Ok(status(StatusCode::ACCEPTED))
}

fn text(message: Value) -> String {
    document(message).to_string()
}

/// An account of another server. `None` if that server says there is none.
async fn look_up(app: &Inner, handle: &str, url: Url) -> anyhow::Result<Option<Value>> {
    let request = match handle {
        "" => {
            let http = &app.settings.http;
            http.get(url).header("accept", MIME)
        }
        // Signed, because some servers show their accounts to nobody else.
        _ => signed(app, key(app).await?, handle, url, None)?,
    };
    let mut response = request.send().await?;
    if [StatusCode::NOT_FOUND, StatusCode::GONE].contains(&response.status()) {
        return Ok(None);
    }
    response.error_for_status_ref()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        bytes.extend_from_slice(&chunk);
        anyhow::ensure!(bytes.len() <= MAX_ACTOR, "too large");
    }
    Ok(Some(serde_json::from_slice(&bytes)?))
}

/// The key that belongs to this very account and is the one they signed with.
fn key_of<'a>(them: &'a Value, actor: &str, key_id: Option<&str>) -> Option<&'a str> {
    if them["id"].as_str() != Some(actor) {
        return None;
    }
    let keys = match &them["publicKey"] {
        Value::Array(all) => all.as_slice(),
        one => std::slice::from_ref(one),
    };
    keys.iter()
        .find(|k| k["id"].as_str() == key_id && k["owner"].as_str() == Some(actor))?["publicKeyPem"]
        .as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_proper_addresses_are_called() {
        let settings = Settings {
            base: "https://index.example".into(),
            tz: chrono_tz::Europe::Berlin,
            http: reqwest::Client::new(),
            private: false,
        };
        let app = ActivityPub::in_memory(settings).await.unwrap().0;
        assert!(public(&app, "https://social.example/inbox").is_some());
        for no in [
            "http://social.example/inbox",
            "https://10.0.0.1/inbox",
            "https://[::1]/inbox",
            "https://localhost/inbox",
            "https://social.example:8443/inbox",
            "https://a:b@social.example/inbox",
            "file:///etc/passwd",
        ] {
            assert!(public(&app, no).is_none(), "{no}");
        }
    }
}
