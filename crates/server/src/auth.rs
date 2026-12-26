//! Who is asking? (ADR 0014)
//!
//! There are no accounts. Every person has a profile, and a cookie with the profile's secret.
//! The owner gets it with the admin token, test people get it with their personal link.
//! Without an admin token the instance is private by network, and everyone is the owner.

use crate::error::{AppError, Result};
use crate::App;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::{header, request::Parts, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use happenings_store::Profile;
use sha2::{Digest, Sha256};

const COOKIE: &str = "happenings";

/// The person behind a request.
pub struct Me(pub Profile);

/// The person, if they run this instance.
pub struct Owner(pub Profile);

impl FromRequestParts<App> for Me {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        if let Some(secret) = cookie(&parts.headers) {
            if let Some(p) = app.store.profile_by_secret(&secret).await? {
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

impl FromRequestParts<App> for Owner {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        let Me(p) = Me::from_request_parts(parts, app).await?;
        if p.is_owner {
            Ok(Owner(p))
        } else {
            Err(AppError::Forbidden)
        }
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

/// Calendar apps fetch feeds without cookies. Their address carries a key that opens
/// nothing but the feeds.
pub fn feed_key(p: &Profile) -> String {
    let digest = Sha256::digest(format!("feed:{}", p.secret));
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// Installed apps start with this in their address, because some systems give them no
/// cookies (ADR 0020). It opens the profile, like the personal link.
pub fn app_key(p: &Profile) -> String {
    let digest = Sha256::digest(format!("app:{}", p.secret));
    digest.iter().map(|b| format!("{b:02x}")).collect()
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
        ("content-security-policy", "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "same-origin"),
    ] {
        response.headers_mut().insert(name, HeaderValue::from_static(value));
    }
    response
}
