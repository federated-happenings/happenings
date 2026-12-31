//! What the web says about an artist (ADR 0034), on their page: the text, the question whether
//! it is them, and the button to search.

use super::artists::link_name;
use crate::agent::Share;
use crate::auth::Curator;
use crate::error::{AppError, Result};
use crate::reader::Period;
use crate::{agent, labels, profile, App};
use axum::extract::{Path, State};
use axum::response::Redirect;
use axum::Form;
use chrono::Utc;
use happenings_store::ArtistProfile;
use serde::Deserialize;

/// For `components/portrait.html`.
#[derive(Default)]
pub struct Portrait {
    /// "Bildhauerin: Glas, Licht"
    pub what: String,
    pub about: String,
    /// (address, name)
    pub links: Vec<(String, String)>,
    pub sources: Vec<(String, String)>,
    /// Texts from there have a licence of their own.
    pub wikipedia: bool,
    pub why: &'static str,
    pub model: String,
    pub when: String,
    /// Everybody may see it.
    pub done: bool,
    /// A curator has to say whether it is them.
    pub open: bool,
    /// How the search goes, or why it found nothing.
    pub state: String,
    pub running: bool,
    /// Nobody has asked, but it is their turn soon.
    pub soon: bool,
    /// The agent that could look for them, if there is one.
    pub agent: Option<&'static str>,
    /// How far the agent is, or what came of it.
    pub errand: String,
}

/// May an agent look for them, and how is it going?
async fn with_agent(app: &App, id: i64) -> Result<(Option<&'static str>, String)> {
    let Some(setup) = crate::errands::setup(app).await? else {
        return Ok((None, String::new()));
    };
    let name = setup.system.name();
    Ok(match app.store.last_seek(id).await? {
        Some(s) if s.state == "wanted" => (None, format!("Wartet auf {name}.")),
        Some(s) if s.state == "running" => (None, format!("{name} sucht gerade.")),
        Some(s) if s.state == "none" => (
            Some(name),
            format!(
                "{name} hat auch niemanden gefunden, {}.",
                labels::ago(s.started_at)
            ),
        ),
        Some(s) if s.state == "failed" => (Some(name), format!("{}.", s.note)),
        _ => (Some(name), String::new()),
    })
}

pub async fn portrait(app: &App, id: i64) -> Result<Portrait> {
    let Some(p) = app.store.artist_profile(id).await? else {
        let (agent, errand) = with_agent(app, id).await?;
        return Ok(Portrait {
            agent,
            errand,
            ..Portrait::default()
        });
    };
    let (agent, errand) = match p.state.as_str() {
        "done" | "open" => (None, String::new()),
        _ => with_agent(app, id).await?,
    };
    let now = Utc::now();
    let named = |s: &str| -> Vec<(String, String)> {
        s.lines().map(|l| (l.to_owned(), link_name(l))).collect()
    };
    let state = match (p.asked, app.model()) {
        (true, None) => "Wartet auf ein Sprachmodell.".into(),
        (true, Some(m)) if p.next_at <= now => match agent::used_up(app, &m, Share::All).await? {
            Some(Period::Day) => format!("Wartet bis morgen. {}.", Period::Day.used_up()),
            Some(Period::Week) => format!("Wartet bis Montag. {}.", Period::Week.used_up()),
            None => "Wird gerade gesucht. Das kann ein paar Minuten dauern.".into(),
        },
        (true, _) | (_, _) if !p.note.is_empty() => format!("{}.", p.note.trim_end_matches('.')),
        _ if p.state == "none" => match p.how.as_str() {
            "person" => "Was wir gefunden haben, war jemand anderes.".into(),
            "model" => "Was wir gefunden haben, war nicht sicher genug.".into(),
            _ => format!("Nichts gefunden, gesucht {}.", labels::ago(p.changed_at)),
        },
        _ => String::new(),
    };
    let fields = p.fields.lines().collect::<Vec<_>>().join(", ");
    Ok(Portrait {
        what: match (p.what.is_empty(), fields.is_empty()) {
            (false, false) => format!("{}: {fields}", p.what),
            _ => format!("{}{fields}", p.what),
        },
        links: named(&p.links),
        sources: named(&p.sources),
        wikipedia: p.sources.contains("wikipedia.org/"),
        why: match p.how.as_str() {
            "link" => "Erkannt an einem Link auf der Eventseite oder im Profil.",
            "venue" => "Erkannt daran, dass eine Seite auch den Ort hier nennt.",
            "model" => "Vom Sprachmodell zugeordnet.",
            "agent" => "Von einem Agenten gefunden, von uns nachgeprüft.",
            _ => "Von Hand bestätigt.",
        },
        model: p.model.unwrap_or_default(),
        when: labels::ago(p.changed_at),
        done: p.state == "done",
        open: p.state == "open",
        running: p.asked && p.next_at <= now,
        soon: p.state == "waiting" && !p.asked && p.note.is_empty() && app.model().is_some(),
        about: p.about,
        state,
        agent,
        errand,
    })
}

/// Search now, before all others.
pub async fn ask(State(app): State<App>, _: Curator, Path(id): Path<i64>) -> Result<Redirect> {
    app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    let now = Utc::now();
    let old = app.store.artist_profile(id).await?;
    let old = old.unwrap_or_else(|| ArtistProfile {
        artist_id: id,
        state: "waiting".into(),
        changed_at: now,
        ..ArtistProfile::default()
    });
    app.store
        .save_profile(&ArtistProfile {
            asked: true,
            note: String::new(),
            next_at: now,
            ..old
        })
        .await?;
    Ok(Redirect::to(&format!("/kuenstler/{id}#profil")))
}

#[derive(Deserialize)]
pub struct Verdict {
    /// `ja` or `nein`
    value: String,
}

/// A person says whether that is them.
pub async fn judge(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(v): Form<Verdict>,
) -> Result<Redirect> {
    let p = app.store.artist_profile(id).await?;
    let p = p
        .filter(|p| matches!(p.state.as_str(), "open" | "done"))
        .ok_or(AppError::NotFound)?;
    let now = Utc::now();
    let p = match v.value.as_str() {
        "ja" => ArtistProfile {
            state: "done".into(),
            how: "person".into(),
            next_at: profile::again(now),
            ..p
        },
        "nein" => {
            let mut refused: Vec<&str> = p.refused.lines().chain(p.sources.lines()).collect();
            refused.sort_unstable();
            refused.dedup();
            ArtistProfile {
                artist_id: id,
                state: "none".into(),
                how: "person".into(),
                refused: refused.join("\n"),
                next_at: now,
                changed_at: now,
                ..ArtistProfile::default()
            }
        }
        _ => return Err(AppError::Invalid("Ja oder nein?".into())),
    };
    app.store
        .forget_verdict(crate::judge::PROFILE, id, 0)
        .await?;
    app.store.save_profile(&p).await?;
    Ok(Redirect::to(&format!("/kuenstler/{id}#profil")))
}
