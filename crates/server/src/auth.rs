//! Who is asking? (ADR 0014)
//!
//! Every person has a profile. Whoever signs in gets a cookie with a random token for this
//! device; the database only knows its digest (ADR 0021). Personal links do the same; older ones
//! put the profile's secret into the cookie. Without an admin token the instance is private by network,
//! and everyone is the owner.

use crate::error::{AppError, Result};
use crate::App;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::{header, request::Parts, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use happenings_store::{Profile, Role};
use ring::rand::SecureRandom;
use sha2::{Digest, Sha256};

const COOKIE: &str = "happenings";

/// The person behind a request.
pub struct Me(pub Profile);

/// The person, if they look after venues here.
pub struct Curator(pub Profile);

/// How long after signing in the most far-reaching settings can be changed.
pub const FRESH_MINUTES: i64 = 10;

/// Whether this device signed in just now. A device left open somewhere has not.
pub async fn is_fresh(app: &App, key: &Key) -> Result<bool> {
    // Without an admin token everyone is the owner anyway.
    if app.config.admin_token.is_none() {
        return Ok(true);
    }
    let since = app.store.session_since(&digest(&key.0)).await?;
    let age = since.map(|s| chrono::Utc::now() - s);
    Ok(age.is_some_and(|a| a <= chrono::Duration::minutes(FRESH_MINUTES)))
}

pub async fn fresh(app: &App, key: &Key) -> Result<()> {
    match is_fresh(app, key).await? {
        true => Ok(()),
        false => Err(AppError::SignInAgain),
    }
}

/// The person, if they run this instance.
pub struct Admin(pub Profile);

/// What the cookie says, for pages that need to know this device.
pub struct Key(pub String);

impl FromRequestParts<App> for Key {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &App) -> Result<Self, Self::Rejection> {
        Ok(Key(cookie(&parts.headers).unwrap_or_default()))
    }
}

impl FromRequestParts<App> for Me {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        if let Some(key) = cookie(&parts.headers) {
            let known = match app.store.profile_by_session(&digest(&key)).await? {
                None => by_link(app, &key).await?,
                p => p,
            };
            if let Some(p) = known {
                let stale = p
                    .seen_at
                    .is_none_or(|t| chrono::Utc::now() - t > chrono::Duration::minutes(10));
                if stale {
                    app.store.touch_profile(p.id).await?;
                }
                return Ok(Me(p));
            }
        }
        if app.config.admin_token.is_none() {
            return Ok(Me(owner(app).await?));
        }
        Err(AppError::Login)
    }
}

/// Whose personal link this is. It ends when its person has a way in of their own.
pub async fn by_link(app: &App, secret: &str) -> Result<Option<Profile>> {
    let Some(p) = app.store.profile_by_secret(secret).await? else {
        return Ok(None);
    };
    let counts = p.is_owner || !has_way_in(app, &p).await?;
    Ok(counts.then_some(p))
}

/// Can this person sign in on a new device by themselves?
pub async fn has_way_in(app: &App, p: &Profile) -> Result<bool> {
    Ok(p.is_owner || p.email.is_some() || !app.store.passkeys(p.id).await?.is_empty())
}

async fn at_least(role: Role, parts: &mut Parts, app: &App) -> Result<Profile> {
    let Me(p) = Me::from_request_parts(parts, app).await?;
    if p.role >= role {
        Ok(p)
    } else {
        Err(AppError::Forbidden)
    }
}

impl FromRequestParts<App> for Curator {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        at_least(Role::Curator, parts, app).await.map(Curator)
    }
}

impl FromRequestParts<App> for Admin {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        at_least(Role::Admin, parts, app).await.map(Admin)
    }
}

pub fn random<const N: usize>() -> anyhow::Result<[u8; N]> {
    let mut bytes = [0; N];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("no random numbers"))?;
    Ok(bytes)
}

/// Something nobody guesses, for cookies and links.
pub fn token() -> anyhow::Result<String> {
    Ok(hex(&random::<32>()?))
}

/// What the database may know about a token.
pub fn digest(token: &str) -> String {
    hex(&Sha256::digest(token))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Signs a person in on this device. Returns the cookie.
pub async fn sign_in(
    app: &App,
    profile: i64,
    headers: &HeaderMap,
) -> Result<[(header::HeaderName, String); 1]> {
    open_device(app, profile, headers, chrono::Utc::now()).await
}

/// Signs an installed app in with what the browser gave it. That proves nothing new, so it
/// counts from when the browser signed in.
pub async fn sign_in_app(
    app: &App,
    profile: i64,
    headers: &HeaderMap,
    app_key: &str,
) -> Result<[(header::HeaderName, String); 1]> {
    let since = app.store.session_since(&digest(app_key)).await?;
    open_device(app, profile, headers, since.unwrap_or_default()).await
}

/// Gives a device a session for the personal link in its cookie. Nobody knows when it got that,
/// so it never counts as signed in just now.
pub async fn exchange(
    app: &App,
    profile: i64,
    headers: &HeaderMap,
) -> Result<[(header::HeaderName, String); 1]> {
    open_device(app, profile, headers, chrono::DateTime::UNIX_EPOCH).await
}

async fn open_device(
    app: &App,
    profile: i64,
    headers: &HeaderMap,
    since: chrono::DateTime<chrono::Utc>,
) -> Result<[(header::HeaderName, String); 1]> {
    let key = token()?;
    app.store
        .open_session(
            profile,
            &digest(&key),
            &digest(&app_key(&key)),
            &device(headers),
            since,
        )
        .await?;
    if let Some(old) = cookie(headers) {
        let (old, new) = (digest(&old), digest(&key));
        app.store.push_changes_hands(&old, &new, profile).await?;
    }
    Ok(set_cookie(app, &key))
}

/// "Firefox auf Linux", so people recognise their devices.
pub fn device(headers: &HeaderMap) -> String {
    let agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let find = |all: &[(&str, &'static str)]| {
        all.iter()
            .find(|(k, _)| agent.contains(k))
            .map(|(_, name)| *name)
    };
    let on = find(&[
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Android", "Android"),
        ("Macintosh", "Mac"),
        ("Windows", "Windows"),
        ("Linux", "Linux"),
    ]);
    let with = find(&[
        ("Firefox", "Firefox"),
        ("FxiOS", "Firefox"),
        ("Edg", "Edge"),
        ("CriOS", "Chrome"),
        ("Chrome", "Chrome"),
        ("Safari", "Safari"),
    ]);
    match (with, on) {
        (Some(w), Some(o)) => format!("{w} auf {o}"),
        (Some(x), None) | (None, Some(x)) => x.into(),
        _ => "Unbekanntes Gerät".into(),
    }
}

/// The owner's profile, created on first use with the defaults from the environment.
pub async fn owner(app: &App) -> Result<Profile> {
    if let Some(p) = app.store.owner().await? {
        return Ok(p);
    }
    let mut p = app.store.create_profile("Ich", true).await?;
    let (c, s) = (&app.config, &mut p.settings);
    if let Some((lat, lon)) = c.home {
        (s.lat, s.lon) = (Some(lat), Some(lon));
    }
    s.radius_km = c.radius_km.unwrap_or(s.radius_km);
    s.invite_to = c.invite_to.clone().unwrap_or_default();
    app.store.save_settings(p.id, &p.settings).await?;
    Ok(p)
}

fn cookie(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_owned())
}

pub fn set_cookie(app: &App, secret: &str) -> [(header::HeaderName, String); 1] {
    let secure = if app.config.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let year = 60 * 60 * 24 * 365;
    [(
        header::SET_COOKIE,
        format!("{COOKIE}={secret}; Path=/; HttpOnly; SameSite=Lax; Max-Age={year}{secure}"),
    )]
}

pub fn same_token(a: &str, b: &str) -> bool {
    // Comparing digests takes the same time wherever the first difference is.
    Sha256::digest(a) == Sha256::digest(b)
}

pub fn no_cookie() -> [(header::HeaderName, String); 1] {
    [(
        header::SET_COOKIE,
        format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0"),
    )]
}

/// Calendar apps fetch feeds without cookies. Their address carries a key that opens
/// nothing but the feeds.
pub fn feed_key(p: &Profile) -> String {
    hex(&Sha256::digest(format!("feed:{}", p.secret))[..16])
}

/// The link with which somebody lets others ask to be friends. It opens nothing: whoever has it
/// learns the name and may ask.
pub fn friend_key(p: &Profile) -> String {
    hex(&Sha256::digest(format!("friend:{}", p.secret))[..12])
}

/// Installed apps start with this in their address, because some systems give them no
/// cookies (ADR 0020). It is made from the cookie, but the cookie cannot be made from it.
pub fn app_key(cookie: &str) -> String {
    digest(&format!("app:{cookie}"))
}

/// Security headers for all pages, and a check that forms come from our own pages.
pub async fn guard(State(app): State<App>, request: Request, next: Next) -> Response {
    if request.method() == Method::POST {
        let h = request.headers();
        let text = |n| h.get(n).and_then(|v: &HeaderValue| v.to_str().ok());
        let origin = text(header::ORIGIN);
        let own = origin.is_none_or(|o| {
            let host = o.split_once("://").map(|(_, h)| h);
            host == text(header::HOST) || o == app.config.public_url
        });
        if !own {
            return (StatusCode::FORBIDDEN, "wrong origin").into_response();
        }
    }
    let mut response = next.run(request).await;
    for (name, value) in [
        ("content-security-policy", "default-src 'self'; frame-src https://w.soundcloud.com https://open.spotify.com; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "same-origin"),
    ] {
        response.headers_mut().insert(name, HeaderValue::from_static(value));
    }
    response
}
