//! For admins: what is installed, what can be (ADR 0023).

use super::{html, Page};
use crate::auth::Admin;
use crate::error::{AppError, Result};
use crate::plugins::{self, Listed, PluginProblem};
use crate::present::Person;
use crate::{labels, App};
use askama::Template;
use axum::extract::{Multipart, Path, State};
use axum::response::{Html, Redirect};
use axum::Form;
use chrono::Utc;
use happenings_plugin_host::Plugin;
use serde::Deserialize;

struct Installed {
    name: String,
    title: String,
    description: String,
    version: String,
    reads: String,
    source: Option<String>,
    notes: String,
    enabled: bool,
    listed: bool,
    problem: Option<String>,
    /// What it has the language model asked. Empty: nothing.
    question: String,
    /// "12 Fragen warten"
    waiting: String,
    /// (version, what it would read)
    update: Option<(String, String)>,
}

struct Offer {
    p: Listed,
    reads: String,
}

#[derive(Template)]
#[template(path = "pages/plugins.html")]
struct PluginsPage {
    page: Page,
    installed: Vec<Installed>,
    offers: Vec<Offer>,
    /// The directory is switched on.
    directory: bool,
    /// There is a language model.
    model: bool,
}

/// Behind what it reads.
const ASKS: &str = " und fragt dein Sprachmodell zu jedem Event";

fn reads(fields: &[String]) -> String {
    let names: Vec<&str> = fields.iter().map(|f| labels::field(f)).collect();
    match names.split_last() {
        None => "nichts".into(),
        Some((one, [])) => (*one).into(),
        Some((last, rest)) => format!("{} und {last}", rest.join(", ")),
    }
}

pub async fn show(State(app): State<App>, Admin(me): Admin) -> Result<Html<String>> {
    let person = Person::load(&app, me).await?;
    let mut listed = plugins::directory(&app).await?;
    let counts = app.store.note_counts(Utc::now()).await?;
    let waiting = plugins::waiting(&app);
    let mut installed = Vec::new();
    for row in app.store.plugins().await? {
        let known = listed.iter().position(|l| l.name == row.name);
        let known = known.map(|i| listed.remove(i));
        let update = known
            .filter(|l| row.listed && l.sha256.to_lowercase() != row.digest)
            .map(|l| {
                let asks = if l.model { ASKS } else { "" };
                (l.version, reads(&l.reads) + asks)
            });
        let m = Plugin::load(&row.module).ok().map(|p| p.manifest);
        let n = counts.get(&row.name).copied().unwrap_or(0) as usize;
        installed.push(Installed {
            title: m
                .as_ref()
                .map_or_else(|| row.name.clone(), |m| m.title().into()),
            description: m
                .as_ref()
                .and_then(|m| m.plugin.description.clone())
                .unwrap_or_default(),
            reads: m
                .as_ref()
                .map(|m| reads(&m.reads.fields))
                .unwrap_or_default(),
            question: m
                .as_ref()
                .and_then(|m| Some(m.model.as_ref()?.question.trim().to_owned()))
                .unwrap_or_default(),
            waiting: match waiting.get(&row.name) {
                Some(n) => labels::count(*n, "Frage wartet", "Fragen warten"),
                None => String::new(),
            },
            source: m
                .and_then(|m| m.plugin.source)
                .as_deref()
                .and_then(happenings_core::web_url),
            notes: labels::count(n, "Hinweis", "Hinweise"),
            name: row.name,
            version: row.version,
            enabled: row.enabled,
            listed: row.listed,
            problem: row.last_error,
            update,
        });
    }
    html(&PluginsPage {
        page: Page::settings(&app, "Plugins", "plugins", &person).await?,
        installed,
        offers: listed
            .into_iter()
            .map(|p| Offer {
                reads: reads(&p.reads) + if p.model { ASKS } else { "" },
                p,
            })
            .collect(),
        directory: app.config.plugins.is_some(),
        model: app.model().is_some(),
    })
}

fn said(e: PluginProblem) -> AppError {
    match e {
        PluginProblem::Internal(e) => AppError::Internal(e),
        e => AppError::Invalid(format!("{e}.")),
    }
}

/// Installs or updates from the directory.
pub async fn install(
    State(app): State<App>,
    _: Admin,
    Path(name): Path<String>,
) -> Result<Redirect> {
    plugins::install(&app, &name).await.map_err(said)?;
    plugins::round(&app).await?;
    Ok(Redirect::to("/plugins"))
}

pub async fn upload(State(app): State<App>, _: Admin, mut form: Multipart) -> Result<Redirect> {
    let missing = || AppError::Invalid("Wähl eine Plugin-Datei aus, höchstens 2 MB groß.".into());
    while let Some(field) = form.next_field().await.map_err(|_| missing())? {
        if field.name() == Some("datei") {
            let bytes = field.bytes().await.map_err(|_| missing())?;
            plugins::upload(&app, &bytes).await.map_err(said)?;
            plugins::round(&app).await?;
            return Ok(Redirect::to("/plugins"));
        }
    }
    Err(missing())
}

#[derive(Deserialize)]
pub struct StateForm {
    /// `an`, `aus` or `weg`
    zustand: String,
}

pub async fn change(
    State(app): State<App>,
    _: Admin,
    Path(name): Path<String>,
    Form(f): Form<StateForm>,
) -> Result<Redirect> {
    match f.zustand.as_str() {
        "an" => {
            app.store.set_plugin_state(&name, true, None).await?;
            plugins::round(&app).await?;
        }
        "aus" => app.store.set_plugin_state(&name, false, None).await?,
        "weg" => app.store.remove_plugin(&name).await?,
        _ => {}
    }
    Ok(Redirect::to("/plugins"))
}
