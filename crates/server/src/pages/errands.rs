//! The agent system that gets the hard jobs, on the page about the language model, and what
//! people say to its errands (ADR 0071).

use crate::auth::{Admin, Curator};
use crate::errands::{self, Setup, System};
use crate::error::{AppError, Result};
use crate::{labels, App};
use axum::extract::{Path, State};
use axum::response::Redirect;
use axum::Form;
use serde::Deserialize;
use url::Url;

/// For `components/errands.html`.
pub struct Office {
    /// `None`: nobody is asked.
    pub name: Option<&'static str>,
    pub url: String,
    pub limit: u32,
    pub minutes: u32,
    pub programmes: bool,
    pub artists: bool,
    pub paused: bool,
    pub today: i64,
    /// "41 von 47", empty without any.
    pub record: String,
    pub took: String,
    /// Why nothing is given out right now.
    pub hindrance: String,
    pub note: String,
}

pub async fn office(app: &App, note: String) -> Result<Office> {
    let setup = errands::setup(app).await?;
    let lately = errands::lately(app).await?;
    let hindrance = match &setup {
        Some(s) if !s.paused => errands::hindrance(app, s).await?,
        _ => None,
    };
    let s = setup.as_ref();
    Ok(Office {
        name: s.map(|s| s.system.name()),
        url: s.map(|s| s.url.clone()).unwrap_or_default(),
        limit: s.map_or(10, |s| s.limit),
        minutes: s.map_or(15, |s| s.minutes),
        programmes: s.is_none_or(|s| s.programmes),
        artists: s.is_none_or(|s| s.artists),
        paused: s.is_some_and(|s| s.paused),
        today: errands::today(app).await?,
        record: match lately.all {
            0 => String::new(),
            n => format!("{} von {n}", lately.good),
        },
        took: match lately.took {
            0..=59 => "unter 1 Min.".into(),
            s => format!("{} Min.", (s + 30) / 60),
        },
        hindrance: hindrance.unwrap_or_default(),
        note,
    })
}

/// What a test of the connection has shown, in words.
pub async fn tried(app: &App, saved: bool) -> Result<String> {
    let Some(setup) = errands::setup(app).await? else {
        return Ok("Aufträge an Agenten sind aus.".into());
    };
    let name = setup.system.name();
    let start = if saved { "Gespeichert. " } else { "" };
    Ok(match errands::check(&setup).await {
        Err(e) => format!("{start}{e}."),
        Ok(a) if a.silent => {
            format!("{start}{name} antwortet, sagt aber nicht, welche Werkzeuge er hat.")
        }
        Ok(a) => {
            let browser = match a.browser {
                true => "hat einen Browser",
                false => "hat keinen Browser, Seiten mit viel JavaScript bleiben für ihn leer",
            };
            let risky = match a.risky.is_empty() {
                true => String::new(),
                false => format!(
                    " Er darf auch: {}. Eine fremde Website könnte ihn dazu verleiten, das zu benutzen.",
                    a.risky.join(", ")
                ),
            };
            format!("{start}{name} antwortet und {browser}.{risky}")
        }
    })
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct OfficeForm {
    url: String,
    /// Empty keeps the one we have, as long as the server stays the same.
    key: String,
    limit: u32,
    minutes: u32,
    programmes: Option<String>,
    artists: Option<String>,
    /// `off`, `pause` or `go`; otherwise the fields count.
    set: String,
}

/// People copy the address from different places.
fn address(s: &str) -> Option<Url> {
    let s = s.trim().trim_end_matches('/');
    let s = s.strip_suffix("/runs").unwrap_or(s);
    let s = s.strip_suffix("/v1").unwrap_or(s);
    let url = Url::parse(s).ok()?;
    let plain = url.query().is_none() && url.fragment().is_none() && url.username().is_empty();
    (matches!(url.scheme(), "http" | "https") && url.has_host() && plain).then_some(url)
}

pub async fn set(
    State(app): State<App>,
    Admin(_): Admin,
    Form(f): Form<OfficeForm>,
) -> Result<Redirect> {
    let old = errands::setup(&app).await?;
    let done = Redirect::to("/agenten#auftrag");
    if !f.set.is_empty() {
        let new = old.filter(|_| f.set != "off").map(|s| Setup {
            paused: f.set == "pause",
            ..s
        });
        errands::choose(&app, new).await?;
        return Ok(done);
    }
    let url = address(&f.url).ok_or_else(|| {
        AppError::Invalid("Die Adresse des Agenten muss mit http:// oder https:// beginnen.".into())
    })?;
    // A key goes only to the server it was entered for.
    let same = |s: &&Setup| Url::parse(&s.url).is_ok_and(|u| u.origin() == url.origin());
    let kept = old.as_ref().filter(same).map(|s| s.key.clone());
    let typed = Some(f.key.trim().to_owned()).filter(|k| !k.is_empty());
    let key = typed.or(kept).ok_or_else(|| {
        AppError::Invalid(
            "Trag den Schlüssel des Agenten ein. Bei Hermes heißt er API_SERVER_KEY.".into(),
        )
    })?;
    let new = Setup {
        system: System::Hermes,
        url: url.as_str().trim_end_matches('/').to_owned(),
        key,
        limit: f.limit.clamp(1, 200),
        minutes: f.minutes.clamp(2, 120),
        programmes: f.programmes.is_some(),
        artists: f.artists.is_some(),
        paused: old.is_some_and(|s| s.paused),
    };
    errands::choose(&app, Some(new)).await?;
    Ok(Redirect::to("/agenten?auftrag=neu#auftrag"))
}

pub async fn test(_: Admin) -> Redirect {
    Redirect::to("/agenten?auftrag=test#auftrag")
}

/// "An den Agenten geben", on the page of a venue.
pub async fn commission(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<String>,
) -> Result<Redirect> {
    app.store.venue(&id).await?.ok_or(AppError::NotFound)?;
    if errands::setup(&app).await?.is_none() {
        return Err(AppError::Invalid("Es ist kein Agent eingetragen.".into()));
    }
    for c in app.store.channels().await? {
        if c.venue_id == id && errands::can_go(&c) {
            errands::commission(&app, c.id).await?;
        }
    }
    Ok(Redirect::to("/jobs"))
}

/// The same for somebody our own search has not found.
pub async fn seek(State(app): State<App>, _: Curator, Path(id): Path<i64>) -> Result<Redirect> {
    app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    if errands::setup(&app).await?.is_none() {
        return Err(AppError::Invalid("Es ist kein Agent eingetragen.".into()));
    }
    app.store.want_seek(id).await?;
    Ok(Redirect::to(&format!("/kuenstler/{id}#agent")))
}

/// The same for one source, on the page *Jobs*.
pub async fn once_more(
    State(app): State<App>,
    _: Curator,
    Path(channel): Path<i64>,
) -> Result<Redirect> {
    let c = app.store.channel(channel).await?;
    let c = c.filter(errands::can_go).ok_or(AppError::NotFound)?;
    errands::commission(&app, c.id).await?;
    Ok(Redirect::to("/jobs"))
}

#[derive(Deserialize)]
pub struct Judgement {
    /// `ja` or `nein`.
    stimmt: String,
}

pub async fn answer(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(f): Form<Judgement>,
) -> Result<Redirect> {
    let right = match f.stimmt.as_str() {
        "ja" => true,
        "nein" => false,
        _ => return Err(AppError::Invalid("Stimmt es oder nicht?".into())),
    };
    errands::answer(&app, id, right).await?;
    Ok(Redirect::to("/jobs#braucht"))
}

pub async fn undo(State(app): State<App>, _: Curator, Path(id): Path<i64>) -> Result<Redirect> {
    errands::undo(&app, id).await?;
    Ok(Redirect::to("/jobs#agent"))
}

/// Day, time and title of an event, for whoever compares it with the website.
pub fn sample(e: &happenings_core::EventCandidate, tz: chrono_tz::Tz) -> String {
    let time = match e.all_day {
        true => String::new(),
        false => format!(", {}", labels::time(e.start_date, tz)),
    };
    format!("{}{time}: {}", labels::date(e.start_date, tz), e.title)
}
