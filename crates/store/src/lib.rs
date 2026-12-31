//! Storage for a Happenings instance: one SQLite file (ADR 0004).
//!
//! The only place that contains SQL. World facts live in [`events`] and [`venues`], what event pages say in [`research`] and [`preview`],
//! everything personal in [`people`], other instances in [`network`]
//! and [`exchange`]. The matching stage in [`Store::observe`] and its second stage in [`pairs`] are the only writers of events.

mod accounts;
mod backup;
mod circles;
mod embeddings;
mod errands;
mod evenings;
mod events;
mod exchange;
mod friends;
mod genres;
mod headcount;
mod houses;
mod joblog;
mod links;
mod matches;
mod names;
mod network;
mod pairs;
mod people;
mod plugins;
mod preview;
mod profiles;
mod push;
mod questions;
mod recipes;
mod research;
mod seeks;
mod taste;
mod tours;
mod venues;
mod verdicts;

pub use accounts::*;
pub use backup::{hand_out, kept, KeptCopy};
pub use circles::*;
pub use errands::*;
pub use evenings::*;
pub use events::*;
pub use friends::*;
pub use headcount::*;
pub use joblog::Planned;
pub use links::*;
pub use matches::*;
pub use names::*;
pub use network::*;
pub use pairs::*;
pub use people::*;
pub use plugins::*;
pub use preview::*;
pub use profiles::*;
pub use push::*;
pub use questions::*;
pub use recipes::*;
pub use research::*;
pub use seeks::Seek;
pub use taste::*;
pub use tours::*;
pub use venues::*;
pub use verdicts::*;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
    #[error("migration: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error(
        "no copy of the database could be made before the update, so nothing was changed: {0}"
    )]
    Backup(std::io::Error),
    #[error("stored JSON: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

#[derive(Debug, Clone)]
pub struct Store {
    db: SqlitePool,
}

impl Store {
    /// Opens or creates the file. If an update has to change it, a copy is made first, in
    /// `backups` beside it.
    pub async fn open(path: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true)
            // The container is read-only apart from the data and has no /tmp. Large changes, such
            // as migrations, need a scratch file otherwise and fail.
            .pragma("temp_store", "MEMORY")
            // Lists of thousands of venues come from another thread. Bigger portions save a third
            // of the waiting.
            .row_buffer_size(1000)
            .busy_timeout(std::time::Duration::from_secs(10));
        let db = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await?;
        backup::migrate(&db, path, &sqlx::migrate!()).await?;
        Ok(Store { db })
    }

    /// An empty database that disappears with the process. For tests.
    pub async fn in_memory() -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .in_memory(true)
            .foreign_keys(true);
        // Every connection to :memory: is its own database, so there must be exactly one.
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options)
            .await?;
        sqlx::migrate!().run(&db).await?;
        Ok(Store { db })
    }

    pub async fn ping(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(&self.db).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn no_scratch_files_beside_the_data() {
        let folder = std::env::temp_dir().join(format!("happenings-store-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let store = Store::open(&folder.join("test.db")).await.unwrap();
        let kept: i64 = sqlx::query_scalar("PRAGMA temp_store")
            .fetch_one(&store.db)
            .await
            .unwrap();
        store.db.close().await;
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(kept, 2, "2 is MEMORY");
    }

    /// While somebody else writes, a mark waits for its turn instead of giving up.
    #[tokio::test]
    async fn a_mark_waits_for_other_writers() {
        let folder = std::env::temp_dir().join(format!("happenings-marks-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let store = Store::open(&folder.join("test.db")).await.unwrap();
        let venue = Venue {
            id: "haus".into(),
            name: "Haus".into(),
            ..Venue::default()
        };
        store.save_venue(&venue).await.unwrap();
        let mut other = store.db.begin_with("BEGIN IMMEDIATE").await.unwrap();
        sqlx::query("UPDATE venue SET city = 'Köln'")
            .execute(&mut *other)
            .await
            .unwrap();
        let png: &[u8] = b"png";
        let marked = store.make_mark("haus", Origin::Name, (png, 1.0, "a"), true);
        let done = async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            other.commit().await
        };
        let (marked, done) = tokio::join!(marked, done);
        done.unwrap();
        marked.unwrap();
        store.db.close().await;
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
