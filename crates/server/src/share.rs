//! What is handed on when somebody shares an event (ADR 0020).
//!
//! Never this instance's own address: it is private, and others would only find a login. The
//! index has a page for everyone. If an event is not there, the venue's website is the link.

use crate::{publish, App};
use chrono_tz::Tz;
use happenings_core::billing::billing;
use happenings_poster::{words, Poster};
use happenings_store::{EventRow, Venue, PEER};

pub struct Share {
    pub url: Option<String>,
    /// Says what the link leads to.
    pub hint: &'static str,
    /// Name for the downloaded picture.
    pub file: String,
}

pub async fn link(app: &App, e: &EventRow, venue: &Venue) -> anyhow::Result<Share> {
    let file = format!("{}.png", crate::pages::slug(&e.title));
    let share = |url: Option<String>, hint| Share {
        url,
        hint,
        file: file.clone(),
    };
    if e.private() || e.visibility == "circle" {
        return Ok(share(
            None,
            "Dieses Event steht nur hier. Teilen geht als Bild.",
        ));
    }
    if let Some(url) = on_index(app, e.id).await? {
        return Ok(share(
            Some(url),
            "Geteilt wird die Seite im Index. Sie ist für alle lesbar, deine Instanz bleibt privat.",
        ));
    }
    Ok(match e.url.clone().or(venue.url.clone()) {
        Some(url) => share(
            Some(url),
            "Dieses Event steht nicht im Index. Geteilt wird die Website des Ortes.",
        ),
        None => share(
            None,
            "Dieses Event steht nicht im Index und hat keine Website. Teilen geht als Bild.",
        ),
    })
}

/// Our own record if the index has it, else that of a peer behind an index.
async fn on_index(app: &App, event: i64) -> anyhow::Result<Option<String>> {
    if let Some(index) = publish::index(app).await? {
        let ours = format!("event/{event}");
        let open = app.store.instance("index_state").await?.as_deref() == Some("open");
        if open && app.store.published(&index).await?.contains_key(&ours) {
            let me = publish::own_address(app).await?;
            return Ok(Some(format!("{me}/e/{event}")));
        }
    }
    for (kind, address, uid) in app.store.readers(event).await? {
        if kind != PEER || !address.contains("/i/") {
            continue;
        }
        let number = uid.as_deref().and_then(|u| u.strip_prefix("event/"));
        // It comes from somebody else and goes into a link.
        if let Some(n) = number.filter(|n| n.chars().all(|c| c.is_ascii_alphanumeric())) {
            return Ok(Some(format!("{address}/e/{n}")));
        }
    }
    Ok(None)
}

pub fn poster(e: &EventRow, venue: &Venue, tz: Tz) -> Poster {
    let (date, time) = words::when(e.start_date, e.end_date, e.all_day, chrono::Utc::now(), tz);
    let people: Vec<&str> = e.artists.iter().map(|a| a.name.as_str()).collect();
    let mut names = billing(e.kind(), &e.title, &people).first;
    names.truncate(8);
    let mut p = Poster {
        title: e.title.clone(),
        names,
        venue: venue.name.clone(),
        city: venue.city.clone(),
        kind: words::kind(e.kind()).into(),
        date,
        time,
        price: e.price.clone().unwrap_or_default(),
        cancelled: e.cancelled(),
        ..Poster::default()
    };
    let artist = e
        .artists
        .iter()
        .find_map(|a| Some((a.paper.as_deref()?, a.ink.as_deref(), a.face.as_deref())));
    let look = artist.or_else(|| {
        let paper = venue.paper.as_deref()?;
        Some((paper, venue.ink.as_deref(), venue.face.as_deref()))
    });
    p.dress(look, e.kind().stock());
    p
}
