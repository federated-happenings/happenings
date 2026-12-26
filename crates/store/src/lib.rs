//! Storage for a Happenings instance: one SQLite file (ADR 0004).
//!
//! The only place that contains SQL. World facts live in [`events`] and [`venues`], what event pages say in [`research`],
//! everything personal in [`people`], other instances in [`network`]
//! and [`exchange`]. The matching stage in [`Store::observe`] is the only writer of events.

mod accounts;
mod events;
mod exchange;
mod matches;
mod network;
mod people;
mod plugins;
mod research;
mod tours;
mod venues;

pub use accounts::*;
pub use events::*;
pub use matches::*;
pub use network::*;
pub use people::*;
pub use plugins::*;
pub use research::*;
pub use tours::*;
pub use venues::*;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
    #[error("migration: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("stored JSON: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

#[derive(Debug, Clone)]
pub struct Store {
    db: SqlitePool,
}

impl Store {
    pub async fn open(path: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true)
            .busy_timeout(std::time::Duration::from_secs(10));
        Self::connect(SqlitePoolOptions::new().max_connections(4), options).await
    }

    /// An empty database that disappears with the process. For tests.
    pub async fn in_memory() -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .in_memory(true)
            .foreign_keys(true);
        // Every connection to :memory: is its own database, so there must be exactly one.
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None);
        Self::connect(pool, options).await
    }

    async fn connect(pool: SqlitePoolOptions, options: SqliteConnectOptions) -> Result<Self> {
        let db = pool.connect_with(options).await?;
        sqlx::migrate!().run(&db).await?;
        Ok(Store { db })
    }

    pub async fn ping(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(&self.db).await?;
        Ok(())
    }
}
