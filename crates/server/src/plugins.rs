//! Installed plugins: from the directory or a file into the database, and over the events
//! (ADR 0023). Code only ever comes in because somebody pressed a button.

use crate::present::World;
use crate::reader::ReadError;
use crate::App;
use anyhow::Context;
use happenings_plugin_host::{Event, HostError, Note, Plugin};
use happenings_store::{EventRow, Venue};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// The last directory we saw, for when it does not answer.
const KNOWN: &str = "plugin_directory";
/// Events one plugin may look at in one go; the rest follows in the next.
const TURN: usize = 500;
/// So many crashes in one go, and it is switched off.
const CRASHES: usize = 3;

#[derive(Debug, thiserror::Error)]
pub enum PluginProblem {
    #[error(transparent)]
    Host(#[from] HostError),
    #[error("Das Verzeichnis kennt dieses Plugin nicht")]
    Unknown,
    #[error("Die Datei ist nicht die, die im Verzeichnis steht. Sie wird nicht installiert")]
    Changed,
    #[error("Das Plugin „{0}“ schreibt schon in denselben Bereich. Entferne es zuerst")]
    Taken(String),
    #[error("Das Plugin lässt sich nicht herunterladen: {0}")]
    Download(#[from] ReadError),
    #[error("Interner Fehler")]
    Internal(#[from] anyhow::Error),
}

impl From<happenings_store::StoreError> for PluginProblem {
    fn from(e: happenings_store::StoreError) -> Self {
        PluginProblem::Internal(e.into())
    }
}

/// `index.json` of the directory.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Directory {
    format: u32,
    plugins: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub name: String,
    pub title: String,
    pub description: String,
    pub version: String,
    /// Fields it reads, so people know before they install.
    pub reads: Vec<String>,
    pub url: String,
    pub sha256: String,
    pub source: String,
}

/// What can be installed. Entries of a kind we do not know yet are left out.
pub async fn directory(app: &App) -> anyhow::Result<Vec<Listed>> {
    let mut known = app.store.instance(KNOWN).await?.unwrap_or_default();
    if let Some(url) = &app.config.plugins {
        let quickly = std::time::Duration::from_secs(5);
        match tokio::time::timeout(quickly, app.reader.text(url, None)).await {
            Ok(Ok(Some((text, _)))) if serde_json::from_str::<Directory>(&text).is_ok() => {
                app.store.set_instance(KNOWN, &text).await?;
                known = text;
            }
            _ => tracing::info!("plugin directory {url} does not answer"),
        }
    } else {
        return Ok(Vec::new());
    }
    let d: Directory = serde_json::from_str(&known).unwrap_or_default();
    Ok(match d.format {
        1 => d
            .plugins
            .into_iter()
            .filter_map(|p| serde_json::from_value(p).ok())
            .filter(|p: &Listed| happenings_core::web_url(&p.source).is_some())
            .collect(),
        _ => Vec::new(),
    })
}

/// Installs or updates from the directory. The file has to be exactly the one listed there.
pub async fn install(app: &App, name: &str) -> Result<(), PluginProblem> {
    let all = directory(app).await?;
    let l = all
        .into_iter()
        .find(|p| p.name == name)
        .ok_or(PluginProblem::Unknown)?;
    let url = url::Url::parse(&l.url).map_err(|_| ReadError::Address)?;
    let bytes = app.reader.bytes(&url).await?;
    if digest(&bytes) != l.sha256.to_lowercase() {
        return Err(PluginProblem::Changed);
    }
    let p = Plugin::load(&bytes)?;
    let mut reads = p.manifest.reads.fields.clone();
    let mut said = l.reads.clone();
    reads.sort();
    said.sort();
    if p.manifest.plugin.name != l.name || p.manifest.plugin.version != l.version || reads != said {
        return Err(PluginProblem::Changed);
    }
    keep(app, &p, &bytes, true).await
}

/// Installs a file somebody chose.
pub async fn upload(app: &App, bytes: &[u8]) -> Result<(), PluginProblem> {
    let p = Plugin::load(bytes)?;
    keep(app, &p, bytes, false).await
}

async fn keep(app: &App, p: &Plugin, bytes: &[u8], listed: bool) -> Result<(), PluginProblem> {
    let me = &p.manifest.plugin;
    let namespace = p.manifest.writes.as_ref().map(|w| &w.namespace);
    for other in app.store.plugins().await? {
        if other.name == me.name {
            continue;
        }
        if let Ok(o) = Plugin::load(&other.module) {
            if o.manifest.writes.as_ref().map(|w| &w.namespace) == namespace {
                return Err(PluginProblem::Taken(o.manifest.title().into()));
            }
        }
    }
    app.store
        .save_plugin(&me.name, &me.version, bytes, &digest(bytes), listed)
        .await?;
    tracing::info!("plugin {} {} installed", me.name, me.version);
    Ok(())
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn describe(e: &EventRow, venue: Option<&Venue>, tz: chrono_tz::Tz) -> Event {
    let artists: Vec<&str> = e.artists.iter().map(|a| a.name.as_str()).collect();
    Event {
        title: e.title.clone(),
        description: e.description.clone().unwrap_or_default(),
        kind: e.kind().as_str().into(),
        venue: venue.map(|v| v.name.clone()).unwrap_or_default(),
        city: venue.map(|v| v.city.clone()).unwrap_or_default(),
        artists: artists.join(", "),
        price: e.price.clone().unwrap_or_default(),
        start: e
            .start_date
            .with_timezone(&tz)
            .format("%Y-%m-%dT%H:%M")
            .to_string(),
    }
}

/// Shows every plugin the events it has not seen in this form.
pub async fn round(app: &App) -> anyhow::Result<()> {
    let plugins = app.store.plugins().await?;
    if !plugins.iter().any(|p| p.enabled) {
        return Ok(());
    }
    // The button and the schedule may come at the same time.
    let _one_at_a_time = app.annotating.lock().await;
    let world = World::load(app, None).await?;
    for row in plugins.into_iter().filter(|p| p.enabled) {
        let p = match Plugin::load(&row.module) {
            Ok(p) => p,
            Err(e) => {
                let e = e.to_string();
                app.store
                    .set_plugin_state(&row.name, false, Some(&e))
                    .await?;
                continue;
            }
        };
        let seen = app.store.annotated(&row.name).await?;
        let mut todo = Vec::new();
        for e in &world.events {
            let input = p.input(&describe(e, world.place(e), app.config.tz));
            let print = digest(format!("{} {input}", row.digest).as_bytes());
            if seen.get(&e.id) != Some(&print) {
                todo.push((e.id, input, print));
            }
        }
        todo.truncate(TURN);
        if todo.is_empty() {
            continue;
        }
        let namespace = p
            .manifest
            .writes
            .as_ref()
            .map(|w| w.namespace.clone())
            .unwrap_or_default();
        // Counting is work for a thread of its own.
        let answers = tokio::task::spawn_blocking(move || {
            let mut crashes = 0;
            let mut out = Vec::new();
            for (event, input, print) in todo {
                let answer = p.run(&input);
                crashes += usize::from(answer.is_err());
                out.push((event, print, answer));
                if crashes >= CRASHES {
                    break;
                }
            }
            out
        })
        .await
        .context("plugin thread")?;
        let mut problem = None;
        let mut crashes = 0;
        for (event, print, answer) in answers {
            // What went wrong once goes wrong again: asked is asked.
            let body = match answer {
                Ok(n) => serde_json::to_string(&n)?,
                Err(e) => {
                    crashes += 1;
                    problem = Some(e.to_string());
                    "null".into()
                }
            };
            let who = (row.name.as_str(), row.version.as_str(), namespace.as_str());
            app.store.annotate(event, who, &print, &body).await?;
        }
        if let Some(e) = &problem {
            tracing::warn!("plugin {}: {e}", row.name);
            app.store
                .set_plugin_state(&row.name, crashes < CRASHES, Some(e))
                .await?;
        }
    }
    Ok(())
}

/// Plugin → what people call it.
async fn titles(app: &App) -> anyhow::Result<HashMap<String, String>> {
    let known = || app.plugin_titles.lock().unwrap_or_else(|e| e.into_inner());
    let all = app.store.plugin_digests().await?;
    if all.iter().any(|(_, digest)| !known().contains_key(digest)) {
        for p in app.store.plugins().await? {
            let title = match Plugin::load(&p.module) {
                Ok(m) => m.manifest.title().to_owned(),
                Err(_) => p.name,
            };
            known().insert(p.digest, title);
        }
    }
    let known = known();
    Ok(all
        .into_iter()
        .filter_map(|(name, digest)| Some((name, known.get(&digest)?.clone())))
        .collect())
}

/// A strip on the event's page (DESIGN.md, Plugins).
pub struct Band {
    pub name: String,
    pub text: String,
    /// Address of everything with the same tag, and its label.
    pub tags: Vec<(String, String)>,
}

pub async fn bands(app: &App, event: i64) -> anyhow::Result<Vec<Band>> {
    let notes = app.store.notes(event).await?;
    if notes.is_empty() {
        return Ok(Vec::new());
    }
    let titles = titles(app).await?;
    Ok(notes
        .into_iter()
        .filter_map(|(plugin, body)| {
            let note: Note = serde_json::from_str(&body).ok()?;
            Some(Band {
                name: titles.get(&plugin).cloned().unwrap_or(plugin),
                text: note.text,
                tags: note
                    .tags
                    .into_iter()
                    .filter(|t| can_be_chosen(&t.id))
                    .map(|t| (format!("/?hinweis={}", in_address(&t.id)), t.label))
                    .collect(),
            })
        })
        .collect())
}

/// A comma separates tags in the address.
fn can_be_chosen(tag: &str) -> bool {
    !tag.contains(',')
}

/// Tags come from plugins, so they can be anything.
pub fn in_address(tag: &str) -> String {
    let safe: String = url::form_urlencoded::byte_serialize(tag.as_bytes()).collect();
    safe.replace("%3A", ":")
}

/// What plugins say about the events, for choosing by it. A choice is a tag (`sdg:12`) or a
/// whole namespace (`sdg`): everything the plugin has a note about.
#[derive(Default)]
pub struct Hints {
    /// Namespace and title of each plugin.
    pub plugins: Vec<(String, String)>,
    labels: HashMap<String, String>,
    /// Event → its choices.
    events: HashMap<i64, Vec<String>>,
}

impl Hints {
    pub async fn load(app: &App) -> anyhow::Result<Hints> {
        let notes = app.store.all_notes(chrono::Utc::now()).await?;
        let mut all = Hints::default();
        if notes.is_empty() {
            return Ok(all);
        }
        let titles = titles(app).await?;
        for n in notes {
            let Ok(note) = serde_json::from_str::<Note>(&n.body_json) else {
                continue;
            };
            if !all.plugins.iter().any(|(space, _)| *space == n.namespace) {
                let title = titles.get(&n.plugin).unwrap_or(&n.plugin);
                all.plugins.push((n.namespace.clone(), title.clone()));
            }
            let own = all.events.entry(n.event_id).or_default();
            own.push(n.namespace);
            for t in note.tags.into_iter().filter(|t| can_be_chosen(&t.id)) {
                if !own.contains(&t.id) {
                    own.push(t.id.clone());
                }
                all.labels.entry(t.id).or_insert(t.label);
            }
        }
        Ok(all)
    }

    pub fn of(&self, event: i64) -> &[String] {
        self.events.get(&event).map_or(&[], Vec::as_slice)
    }

    /// What people read. A tag nobody has any more keeps the end of its name.
    pub fn label<'a>(&'a self, tag: &'a str) -> &'a str {
        let end = || tag.split_once(':').map_or(tag, |(_, value)| value);
        self.labels.get(tag).map_or_else(end, String::as_str)
    }
}
