//! The Happenings binary: web UI, scheduler and calendar mail in one process.
//!
//! `happenings` starts the server. `happenings venue test <address>` reads an address once and
//! prints what it finds without saving. `happenings index` is an index
//! node. `happenings health` is the container's health check.

mod agent;
mod assets;
mod auth;
mod community;
mod config;
mod demo;
mod desk;
mod error;
mod geocode;
mod invites;
mod labels;
mod lend;
mod network;
mod pages;
mod passkey;
mod plugins;
mod present;
mod progress;
mod publish;
mod reader;
mod research;
mod schedule;
mod share;
mod style;
#[cfg(test)]
mod tests;
mod tour;

use crate::config::Config;
use crate::reader::Reader;
use anyhow::{bail, Context};
use happenings_output_imip::Mailer;
use happenings_store::Store;
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

/// Shared by all requests and jobs. Cheap to clone.
#[derive(Clone)]
pub struct App(Arc<Inner>);

pub struct Inner {
    pub config: Config,
    pub store: Store,
    pub reader: Reader,
    pub mailer: Option<Mailer>,
    /// Reads pages that have neither feed nor event data.
    pub model: Option<agent::Model>,
    /// Passkey questions that wait for an answer.
    pub questions: passkey::Questions,
    pub limits: community::Limits,
    /// Matching compares and writes in several steps, so only one source at a time.
    pub reading: tokio::sync::Mutex<()>,
    /// Which channels are being read, so that nobody reads one twice.
    pub progress: progress::Progress,
    /// Which events are being looked into, by event.
    pub researching: progress::Progress,
    /// Only one round of plugins at a time.
    pub annotating: tokio::sync::Mutex<()>,
    /// Only one delivery to the index at a time.
    pub publishing: tokio::sync::Mutex<()>,
}

impl std::ops::Deref for App {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl App {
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
        let model = match (&config.llm_url, &config.llm_model) {
            (Some(url), Some(name)) => Some(agent::Model::new(
                url,
                name,
                config.llm_key.clone(),
                config.llm_daily,
                config.llm_window,
                config.llm_parallel,
            )?),
            (None, None) => None,
            _ => bail!("HAPPENINGS_LLM_URL and HAPPENINGS_LLM_MODEL belong together"),
        };
        Ok(App(Arc::new(Inner {
            config,
            store,
            reader,
            mailer,
            model,
            questions: Default::default(),
            limits: Default::default(),
            reading: tokio::sync::Mutex::new(()),
            progress: Default::default(),
            researching: Default::default(),
            annotating: tokio::sync::Mutex::new(()),
            publishing: tokio::sync::Mutex::new(()),
        })))
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    let filter =
        EnvFilter::try_from_env("HAPPENINGS_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let config = Config::from_env()?;
    match args.as_slice() {
        [] | ["serve"] => serve(config).await,
        ["index"] => serve_index(config).await,
        ["venue", "test", url] => test_venue(config, url).await,
        ["health"] => health(&config).await,
        _ => bail!("usage: happenings [serve | index | venue test <address> | health]"),
    }
}

async fn serve(config: Config) -> anyhow::Result<()> {
    std::fs::create_dir_all(&config.data_dir)
        .with_context(|| format!("cannot create {}", config.data_dir.display()))?;
    let path = config.data_dir.join("happenings.db");
    let store = Store::open(&path)
        .await
        .with_context(|| format!("cannot open {} (is the folder writable?)", path.display()))?;
    let app = App::new(config, store)?;
    config::load_venues(&app).await?;
    if app.config.demo {
        demo::seed(&app).await?;
    }
    if app.config.admin_token.is_none() {
        tracing::warn!(
            "HAPPENINGS_ADMIN_TOKEN is empty: everyone who can reach this address is the owner"
        );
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
    axum::serve(listener, pages::router(app))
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
    let settings = happenings_index::Settings {
        name: config.name.unwrap_or_else(|| "Index".into()),
        open: config.index_open,
        token: config.admin_token,
        url: config.public_url,
        tz: config.tz,
        quota: 50_000,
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

/// Talks plain HTTP to itself, so the container needs no curl.
async fn health(config: &Config) -> anyhow::Result<()> {
    let url = format!("http://127.0.0.1:{}/healthz", config.listen.port());
    let client = reqwest::Client::builder().no_proxy().build()?;
    client.get(url).send().await?.error_for_status()?;
    Ok(())
}
