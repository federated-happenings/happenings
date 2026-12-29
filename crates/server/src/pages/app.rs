//! The installed app: manifest, service worker, offline page (ADR 0020).

use super::{html, Page};
use crate::auth::{self, Key, Me};
use crate::error::{AppError, Result};
use crate::App;
use askama::Template;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use serde_json::{json, Value};

/// Tells phones and desktops how the app looks and what it can do. For somebody signed in the
/// start address carries a key: iPhones give an app on the home screen no cookies of the
/// browser, and nobody wants to sign in twice.
pub async fn manifest(me: Result<Me>, Key(key): Key) -> Response {
    let start = match &me {
        Ok(_) if !key.is_empty() => format!("/app/{}", auth::app_key(&key)),
        _ => "/".into(),
    };
    let icon = |name: &str, size: u32, purpose: &str| {
        json!({
            "src": format!("/static/icons/{name}-{size}.png"),
            "sizes": format!("{size}x{size}"),
            "type": "image/png",
            "purpose": purpose
        })
    };
    let mut icons: Vec<Value> = [48, 96, 128, 192, 256, 384, 512, 1024]
        .iter()
        .map(|n| icon("any", *n, "any"))
        .collect();
    icons.extend(
        [192, 512, 1024]
            .iter()
            .map(|n| icon("maskable", *n, "maskable")),
    );
    icons.push(icon("mono", 512, "monochrome"));
    let go = |name: &str, url: &str, picture: &str| {
        json!({"name": name, "url": url, "icons": [
            {"src": format!("/static/icons/go-{picture}.png"), "sizes": "96x96", "type": "image/png"}
        ]})
    };
    let mut m = json!({
        "id": "/",
        "name": "happenings",
        "short_name": "happenings",
        "description": "Was um dich herum los ist, auf einer Wand.",
        "lang": "de",
        "dir": "ltr",
        "start_url": start,
        "scope": "/",
        "display": "standalone",
        "display_override": ["window-controls-overlay", "standalone", "minimal-ui"],
        "background_color": "#f4f2ed",
        "theme_color": "#f4f2ed",
        "categories": ["entertainment", "events", "music"],
        "launch_handler": {"client_mode": ["navigate-existing", "auto"]},
        "icons": icons,
        "shortcuts": [
            go("Wochenende", "/?wann=wochenende", "weekend"),
            go("Entdecken", "/entdecken", "discover"),
            go("Dabei", "/dabei", "going"),
            go("Suche", "/suche", "search")
        ],
        "screenshots": [
            {"src": "/static/icons/screen-wall.png", "sizes": "780x1560", "type": "image/png", "form_factor": "narrow", "label": "Die Wand"},
            {"src": "/static/icons/screen-venue.png", "sizes": "780x1560", "type": "image/png", "form_factor": "narrow", "label": "Ein Ort in seinen Farben"},
            {"src": "/static/icons/screen-wide.png", "sizes": "1440x900", "type": "image/png", "form_factor": "wide", "label": "Die Wand am großen Bildschirm"}
        ]
    });
    if me.is_ok() {
        // Share a website with the app to add it as a venue, a flyer or a message to add an
        // event. The service worker takes it (sw.js), because the picture stays on the phone
        // until the person sends the form.
        m["share_target"] = json!({
            "action": "/neu/geteilt",
            "method": "POST",
            "enctype": "multipart/form-data",
            "params": {"title": "title", "text": "text", "url": "url",
                "files": [{"name": "bild", "accept": ["image/*"]}]}
        });
    }
    (
        [
            (header::CONTENT_TYPE, "application/manifest+json"),
            (header::CACHE_CONTROL, "private, no-cache"),
        ],
        Json(m).0.to_string(),
    )
        .into_response()
}

/// Where an installed app starts. The first time it signs in as a device of its own.
pub async fn enter(
    State(app): State<App>,
    me: Result<Me>,
    Path(key): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    if let Some(p) = app.store.profile_by_app(&auth::digest(&key)).await? {
        if me.is_ok_and(|Me(m)| m.id == p.id) {
            return Ok(Redirect::to("/").into_response());
        }
        let cookie = auth::sign_in_app(&app, p.id, &headers, &key).await?;
        return Ok((cookie, Redirect::to("/")).into_response());
    }
    // Somebody whose cookie is still a personal link.
    let all = app.store.profiles().await?;
    let linked = all
        .iter()
        .find(|p| auth::same_token(&auth::app_key(&p.secret), &key));
    let linked = match linked {
        Some(p) => auth::by_link(&app, &p.secret).await?,
        None => None,
    };
    match linked {
        Some(p) => {
            let cookie = auth::exchange(&app, p.id, &headers).await?;
            Ok((cookie, Redirect::to("/")).into_response())
        }
        // Still signed in although this key is gone.
        None if me.is_ok() => Ok(Redirect::to("/").into_response()),
        // Removed, or the instance was set up anew: the login explains itself.
        None => Err(AppError::Login),
    }
}

/// Has to live at the root to be responsible for all pages.
pub async fn worker() -> Response {
    let script = include_str!("../../static/sw.js").replace("@VERSION@", env!("CARGO_PKG_VERSION"));
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        script,
    )
        .into_response()
}

#[derive(Template)]
#[template(path = "pages/offline.html")]
struct OfflinePage {
    page: Page,
}

pub async fn offline() -> Result<Html<String>> {
    html(&OfflinePage {
        page: Page::bare("Ohne Netz"),
    })
}
