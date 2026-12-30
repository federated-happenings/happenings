//! Opens the website of venues nobody reads, once, for their colours and their logo (ADR 0052).
//!
//! Tours and organisers bring venues with a name and an evening. Their programme is only read if a
//! person wants that, but on the wall they should look like themselves. No model is asked.

use crate::pages::venues;
use crate::progress::Kind;
use crate::reader::{self, ReadError};
use crate::{profile, style, App};
use chrono::Utc;
use happenings_store::Venue;
use std::time::Duration;
use url::Url;

const IDLE: Duration = Duration::from_secs(60);
/// Between two websites. Nobody waits for this.
const REST: Duration = Duration::from_secs(5);
/// A website that did not answer has another chance after so many days.
const AGAIN_DAYS: i64 = 30;

/// One venue after the other. Returns how long to rest.
pub async fn next(app: &App) -> anyhow::Result<Duration> {
    let Some(venue) = app.store.undressed(Utc::now()).await? else {
        return Ok(IDLE);
    };
    // First, so that a page that breaks us is not the next one again.
    let again = Utc::now() + chrono::Duration::days(AGAIN_DAYS);
    app.store.look_again(&venue.id, Some(again)).await?;
    let Some(url) = venue.url.as_deref().and_then(own_site) else {
        app.store.look_again(&venue.id, None).await?;
        return Ok(Duration::ZERO);
    };
    let page = format!("/ort/{}", venue.id);
    let _at_work = app.bench.begin(Kind::Look, &venue.name, page);
    app.count(Kind::Look).await;
    let mut found = match style::read_politely(&app.reader, url.clone()).await {
        Ok(style) => style,
        Err(e) => {
            tracing::debug!("look of {}: {e}", venue.id);
            if matches!(e, ReadError::Robots | ReadError::Reserved) {
                app.store.look_again(&venue.id, None).await?;
            }
            return Ok(REST);
        }
    };
    // The logo of a town or an operator says nothing about one of its houses.
    if app.store.venues().await?.iter().any(|v| shares(v, &venue)) {
        found = found.unmarked();
    }
    // Meanwhile somebody may have chosen one, or removed the venue.
    let now = app.store.venue(&venue.id).await?;
    if now.is_some_and(|v| v.paper.is_none() && v.mark.is_none()) {
        let dressed = venues::dress(app, &venue.id, &found).await;
        dressed.map_err(|e| anyhow::anyhow!("{e:?}"))?;
        app.store.look_again(&venue.id, None).await?;
    }
    Ok(REST)
}

/// A page on a platform looks like the platform.
fn own_site(url: &str) -> Option<Url> {
    let url = reader::parse_address(url).ok()?;
    (!profile::is_at(&url, &profile::PLACES)).then_some(url)
}

fn shares(other: &Venue, venue: &Venue) -> bool {
    let host = |v: &Venue| {
        let url = own_site(v.url.as_deref()?)?;
        Some(profile::host(&url).to_owned())
    };
    other.id != venue.id && host(other).is_some_and(|h| Some(h) == host(venue))
}
