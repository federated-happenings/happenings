//! The Happenings binary: web UI, scheduler and calendar mail in one process.
//!
//! `happenings` starts the server. `happenings venue test <address>` reads an address once and
//! prints what it finds without saving. `happenings index` is an index
//! node. `happenings backup` writes a copy of the database to its output. `happenings health` is the container's health check.

mod agent;
mod area;
mod assets;
mod auth;
mod backups;
mod community;
mod config;
mod demo;
mod desk;
mod door;
mod doubles;
mod elsewhere;
mod errands;
mod error;
mod genres;
mod geocode;
mod hermes;
mod houses;
mod invites;
mod judge;
mod labels;
mod lend;
mod listen;
mod listens;
mod looks;
mod musicbrainz;
mod network;
mod opening;
mod pages;
mod passkey;
mod picture;
mod plugins;
mod present;
mod preview;
mod profile;
mod progress;
mod publish;
mod push;
mod reader;
mod recipes;
mod recognise;
mod reminders;
mod research;
mod schedule;
mod scout;
mod search;
mod seek;
mod series;
mod share;
mod similar;
mod style;
mod suggest;
mod taste;
#[cfg(test)]
mod tests;
mod tour;
mod whereabouts;

use crate::config::Config;
use crate::reader::Reader;
use anyhow::{bail, Context};
use happenings_outlet::Outlet;
use happenings_output_activitypub::ActivityPub;
use happenings_output_imip::Mailer;
use happenings_store::Store;
use std::sync::Arc;
use tracing_subscriber::fmt::writer::BoxMakeWriter;
use tracing_subscriber::EnvFilter;

/// Shared by all requests and jobs. Cheap to clone.
#[derive(Clone)]
pub struct App(Arc<Inner>);

pub struct Inner {
    pub config: Config,
    pub store: Store,
    pub reader: Reader,
    pub mailer: Option<Mailer>,
    /// Reads pages that have neither feed nor event data. Admins can change it while we run,
    /// so ask [`App::model`].
    model: std::sync::RwLock<Option<Arc<agent::Model>>>,
    /// Passkey questions that wait for an answer.
    pub questions: passkey::Questions,
    pub limits: community::Limits,
    /// Wrong admin keys, and wrong keys of agents.
    pub door: door::Door,
    pub agents_door: door::Door,
    /// Matching compares and writes in several steps, so only one source at a time.
    pub reading: tokio::sync::Mutex<()>,
    /// Which channels are being read, so that nobody reads one twice.
    pub progress: progress::Progress,
    /// Which events are being looked into, by event.
    pub researching: progress::Progress,
    /// Everything else that is being worked on.
    pub bench: progress::Bench,
    /// Questions about events in a row that the model failed.
    pub misses: std::sync::atomic::AtomicU32,
    /// Only one round of plugins at a time.
    pub annotating: tokio::sync::Mutex<()>,
    /// Titles of plugins by digest, because reading one means loading the module.
    pub plugins_shown: std::sync::Mutex<std::collections::HashMap<String, plugins::Shown>>,
    /// Questions of plugins for the model, the soonest event first.
    pub wishes: std::sync::Mutex<Vec<plugins::Wish>>,
    /// Only one copy of the database at a time.
    pub backing_up: tokio::sync::Mutex<()>,
    /// One copy at a time on its way to a cloud.
    pub uploading: Arc<tokio::sync::Mutex<()>>,
    /// Which events are alike.
    pub similar: similar::Desk,
    pub series: series::Shelf,
    pub push_signatures: push::Signatures,
    /// Notifications and mails about the same things take turns.
    pub telling: tokio::sync::Mutex<()>,
    /// Only one delivery to the index at a time.
    pub publishing: tokio::sync::Mutex<()>,
    /// When the map was asked last.
    pub geocoding: tokio::sync::Mutex<Option<std::time::Instant>>,
}

impl std::ops::Deref for App {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl App {
    /// One more job of this kind today, for whoever looks back.
    pub async fn count(&self, kind: progress::Kind) {
        let today = chrono::Utc::now()
            .with_timezone(&self.config.tz)
            .date_naive();
        if let Err(e) = self.store.count_job(today, kind.id()).await {
            tracing::warn!("counting jobs: {e}");
        }
    }

    pub fn new(config: Config, store: Store) -> anyhow::Result<Self> {
        let mailer = match &config.smtp_url {
            Some(smtp) => Some(Mailer::new(
                smtp,
                config.imap_url.as_deref(),
                config.mail_from.as_deref(),
            )?),
            None => None,
        };
        let reader = Reader::new(config.tz, config.allow_private)?;
        if config.llm_url.is_some() != config.llm_model.is_some() {
            bail!("HAPPENINGS_LLM_URL and HAPPENINGS_LLM_MODEL belong together");
        }
        let model = agent::Setup::from_config(&config)
            .map(|s| agent::Model::new(s, config.llm_window, config.llm_parallel))
            .transpose()?
            .map(Arc::new);
        Ok(App(Arc::new(Inner {
            config,
            store,
            reader,
            mailer,
            model: std::sync::RwLock::new(model),
            questions: passkey::Questions::new()?,
            limits: Default::default(),
            door: Default::default(),
            agents_door: Default::default(),
            reading: tokio::sync::Mutex::new(()),
            progress: Default::default(),
            researching: Default::default(),
            bench: Default::default(),
            misses: Default::default(),
            annotating: tokio::sync::Mutex::new(()),
            plugins_shown: Default::default(),
            wishes: Default::default(),
            backing_up: Default::default(),
            uploading: Default::default(),
            similar: Default::default(),
            series: Default::default(),
            push_signatures: Default::default(),
            telling: Default::default(),
            publishing: tokio::sync::Mutex::new(()),
            geocoding: Default::default(),
        })))
    }

    /// The language model of this moment. Who holds it finishes with it, even if it changes.
    pub fn model(&self) -> Option<Arc<agent::Model>> {
        self.model.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_model(&self, model: Option<agent::Model>) {
        *self.model.write().unwrap_or_else(|e| e.into_inner()) = model.map(Arc::new);
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    let filter =
        EnvFilter::try_from_env("HAPPENINGS_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // There the output is the copy itself.
    let writer = match args.as_slice() {
        ["backup"] => BoxMakeWriter::new(std::io::stderr),
        _ => BoxMakeWriter::new(std::io::stdout),
    };
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .init();

    let config = Config::from_env()?;
    match args.as_slice() {
        [] | ["serve"] => serve(config).await,
        ["index"] => serve_index(config).await,
        ["venue", "test", url] => test_venue(config, url).await,
        ["doubles", "test"] => test_doubles(config).await,
        ["backup"] => backup(&config).await,
        ["health"] => health(&config).await,
        _ => bail!(
            "usage: happenings [serve | index | venue test <address> | doubles test | backup | health]"
        ),
    }
}

/// For whoever keeps it on another machine, see docs/deployment.md.
async fn backup(config: &Config) -> anyhow::Result<()> {
    let mut out = std::io::stdout().lock();
    if std::io::IsTerminal::is_terminal(&out) {
        bail!("the copy goes to the output, so send it somewhere: happenings backup > copy.db");
    }
    let path = config.data_dir.join("happenings.db");
    let bytes = happenings_store::hand_out(&path, &mut out)
        .await
        .with_context(|| format!("no copy of {}", path.display()))?;
    tracing::info!("copied {bytes} bytes");
    Ok(())
}

async fn serve(config: Config) -> anyhow::Result<()> {
    std::fs::create_dir_all(&config.data_dir)
        .with_context(|| format!("cannot create {}", config.data_dir.display()))?;
    let path = config.data_dir.join("happenings.db");
    let store = Store::open(&path)
        .await
        .with_context(|| format!("cannot open {} (is the folder writable?)", path.display()))?;
    let app = App::new(config, store)?;
    let tz = app.config.tz;
    let midnight =
        |t: chrono::DateTime<chrono::Utc>| t.with_timezone(&tz).time() == chrono::NaiveTime::MIN;
    app.store.mend(midnight).await?;
    agent::restore(&app).await?;
    config::load_venues(&app).await?;
    if app.config.demo {
        demo::seed(&app).await?;
    }
    if app.config.admin_token.is_none() {
        tracing::warn!(
            "HAPPENINGS_ADMIN_TOKEN is empty: everyone who can reach this address is the owner"
        );
    }
    if app
        .config
        .admin_token
        .as_deref()
        .is_some_and(door::is_short)
    {
        tracing::warn!("HAPPENINGS_ADMIN_TOKEN is short, others may guess it");
    }
    schedule::start(app.clone());

    let address = app.config.listen;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .with_context(|| format!("cannot listen on {address}"))?;
    tracing::info!(
        "happenings {} on http://{address}",
        env!("CARGO_PKG_VERSION")
    );
    let router = pages::router(app).into_make_service_with_connect_info::<std::net::SocketAddr>();
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

/// The index node (ADR 0017): same program, different job.
async fn serve_index(config: Config) -> anyhow::Result<()> {
    std::fs::create_dir_all(&config.data_dir)
        .with_context(|| format!("cannot create {}", config.data_dir.display()))?;
    let store = happenings_index::Store::open(&config.data_dir.join("index.db")).await?;
    if config.admin_token.is_none() && !config.index_open {
        tracing::warn!("Without HAPPENINGS_ADMIN_TOKEN nobody can let new instances in");
    }
    happenings_index::start_tidying(store.clone());
    let outlets = outlets(&config).await?;
    let settings = happenings_index::Settings {
        name: config.name.unwrap_or_else(|| "Index".into()),
        open: config.index_open,
        token: config.admin_token,
        url: config.public_url,
        tz: config.tz,
        quota: 50_000,
        outlets,
        contact: config.contact,
    };
    let router = happenings_index::router(store, settings)
        .route("/static/{*path}", axum::routing::get(assets::serve));
    let listener = tokio::net::TcpListener::bind(config.listen).await?;
    tracing::info!("happenings index on http://{}", config.listen);
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

/// Modules that bring an index's events into other networks. A new one is added here.
async fn outlets(config: &Config) -> anyhow::Result<Vec<Arc<dyn Outlet>>> {
    let mut all: Vec<Arc<dyn Outlet>> = Vec::new();
    if config.fediverse {
        // Others would not accept an address without HTTPS, and could never forget it.
        if !config.allow_private && !config.public_url.starts_with("https://") {
            tracing::warn!("The Fediverse needs HAPPENINGS_PUBLIC_URL with https://");
            return Ok(all);
        }
        if config.contact.is_none() {
            tracing::warn!(
                "The Fediverse needs HAPPENINGS_CONTACT, so that venues know whom to ask"
            );
            return Ok(all);
        }
        let settings = happenings_output_activitypub::Settings {
            base: config.public_url.clone(),
            tz: config.tz,
            http: reader::Reader::new(config.tz, config.allow_private)?
                .http()
                .clone(),
            private: config.allow_private,
        };
        let path = config.data_dir.join("activitypub.db");
        all.push(Arc::new(ActivityPub::open(&path, settings).await?));
    }
    Ok(all)
}

async fn shutdown() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! { _ = ctrl_c => {}, _ = term.recv() => {} }
            return;
        }
    }
    let _ = ctrl_c.await;
}

async fn test_venue(config: Config, url: &str) -> anyhow::Result<()> {
    let tz = config.tz;
    let app = App::new(config, Store::in_memory().await?)?;
    let found = agent::read(&app, url, "").await?;
    println!("{} events with {}", found.candidates.len(), found.extractor);
    if let Some(feed) = &found.feed_url {
        println!("feed: {feed}");
    }
    for page in &found.pages {
        println!("page: {page}");
    }
    for c in &found.candidates {
        let start = c.start_date.with_timezone(&tz).format("%Y-%m-%d %H:%M");
        println!("{start}  {:16} {}", c.schema_type.as_str(), c.title);
    }
    Ok(())
}

/// Asks the model that is set in the app, or else in the `.env`, about the test set.
async fn test_doubles(config: Config) -> anyhow::Result<()> {
    let path = config.data_dir.join("happenings.db");
    let store = match path.exists() {
        true => Store::open(&path).await?,
        false => Store::in_memory().await?,
    };
    let app = App::new(config, store)?;
    agent::restore(&app).await?;
    doubles::test(&app).await
}

/// Talks plain HTTP to itself, so the container needs no curl.
async fn health(config: &Config) -> anyhow::Result<()> {
    let url = format!("http://127.0.0.1:{}/healthz", config.listen.port());
    let client = reqwest::Client::builder().no_proxy().build()?;
    client.get(url).send().await?.error_for_status()?;
    Ok(())
}
