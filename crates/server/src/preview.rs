//! What the page of an exhibition offers for links to it: a few sentences and a picture
//! (ADR 0035), or else what stands below its title (ADR 0037). Asks no model, so there is something to see and to read without one.

use crate::reader::{ReadError, PAUSE};
use crate::{picture, App};
use chrono::{Duration, Utc};
use happenings_core::web_url;
use happenings_extract_llm::{details, Page};
use happenings_store::{EventRow, Found, Picture, Preview};
use std::time::Duration as Wait;
use url::Url;

const IDLE: Wait = Wait::from_secs(15);
/// A picture the website has taken away is gone here, too, after so many days.
const AGAIN_DAYS: i64 = 14;
const RETRY_DAYS: i64 = 3;
/// Sharp on a phone, and not a copy anybody could print.
const LONGEST_SIDE: u32 = 1000;

/// Are pictures shown here at all? Whoever runs the instance decides.
pub async fn pictures(app: &App) -> happenings_store::Result<bool> {
    Ok(app.store.instance("pictures").await?.as_deref() != Some("0"))
}

pub async fn set_pictures(app: &App, on: bool) -> happenings_store::Result<()> {
    let value = if on { "1" } else { "0" };
    app.store.set_instance("pictures", value).await?;
    app.store.forget_pictures().await
}

/// Looks at the next page, if there is one. Returns how long to rest.
pub async fn next(app: &App) -> anyhow::Result<Wait> {
    let now = Utc::now();
    let Some(id) = app.store.due_preview(now).await? else {
        return Ok(IDLE);
    };
    let Some(event) = app.store.event(id).await? else {
        return Ok(PAUSE);
    };
    let url = event.url.clone().unwrap_or_default();
    let (found, days) = match look(app, &event, &url).await {
        Ok(found) => (Some(found), AGAIN_DAYS),
        // Not wanted any more: nothing of it stays.
        Err(ReadError::Robots | ReadError::Reserved) => (Some(Found::default()), AGAIN_DAYS),
        Err(e) => {
            tracing::debug!("{url}: {e}");
            (None, RETRY_DAYS)
        }
    };
    let again = now + Duration::days(days);
    app.store
        .save_preview(id, &url, found.as_ref(), again)
        .await?;
    // Off since we began to look? Then this one goes as well.
    if !pictures(app).await? && found.is_some_and(|f| f.picture.is_some()) {
        app.store.forget_pictures().await?;
    }
    Ok(PAUSE)
}

async fn look(app: &App, event: &EventRow, url: &str) -> Result<Found, ReadError> {
    let address = web_url(url).and_then(|u| Url::parse(&u).ok());
    let address = address.ok_or(ReadError::Address)?;
    let (url, html) = app.reader.allowed_page(address).await?;
    let page = Page::of(url, &html);
    // The start page of a house speaks of the house.
    if page.url.path() == "/" || !details::about(&event.title, &page) {
        return Ok(Found::default());
    }
    let mut found = Found {
        text: page.intro(&event.title).unwrap_or_default(),
        picture: None,
    };
    if !pictures(app).await.unwrap_or(false) {
        return Ok(found);
    }
    // What is offered for links comes first (ADR 0037).
    for from in page.preview().into_iter().chain(page.leads(&event.title)) {
        found.picture = match app.reader.allowed_bytes(from.clone()).await {
            Ok(bytes) => small(bytes, from).await,
            Err(e) => {
                tracing::debug!("{from}: {e}");
                None
            }
        };
        if found.picture.is_some() {
            break;
        }
    }
    Ok(found)
}

async fn small(bytes: Vec<u8>, from: &Url) -> Option<Picture> {
    let made = tokio::task::spawn_blocking(move || picture::shrink(&bytes, LONGEST_SIDE));
    let (jpeg, width, height) = made.await.ok()??;
    let paper = picture::leading(&jpeg)?;
    (width.min(height) >= picture::SMALLEST_SIDE).then(|| Picture {
        jpeg,
        from: from.to_string(),
        width,
        height,
        paper,
    })
}

/// A picture on a page of ours, always with its source.
pub struct Art {
    pub src: String,
    pub width: i64,
    pub height: i64,
    pub alt: String,
    /// The website it comes from, and the page.
    pub host: String,
    pub page: String,
}

impl Art {
    pub fn of(event: &EventRow, preview: Option<&Preview>) -> Option<Art> {
        let p = preview.filter(|p| !p.picture_from.is_empty())?;
        let page = web_url(&p.url)?;
        let host = Url::parse(&page).ok()?.host_str()?.to_owned();
        Some(Art {
            // The time makes a new address when the picture changes.
            src: format!(
                "/event/{}/vorschau.jpg?v={}",
                event.id,
                p.changed_at.timestamp()
            ),
            width: p.width,
            height: p.height,
            alt: format!("Bild zur Ausstellung {}", event.title),
            host: host.trim_start_matches("www.").to_owned(),
            page,
        })
    }
}
