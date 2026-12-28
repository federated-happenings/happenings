//! One SQLite file of our own: key, followers, parcels.

use chrono::{DateTime, Utc};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{FromRow, SqlitePool};
use std::path::Path;

type Result<T> = std::result::Result<T, sqlx::Error>;

/// Followers of all calendars together. Accounts cost nothing to make up.
const MAX_FOLLOWERS: i64 = 100_000;
/// About half a day of trying: after 1, 2, 4 … minutes.
const TRIES: i64 = 10;

#[derive(Debug, Clone, FromRow)]
pub struct Parcel {
    pub id: i64,
    pub handle: String,
    pub inbox: String,
    pub body: String,
}

fn ms(t: DateTime<Utc>) -> i64 {
    t.timestamp_millis()
}

pub struct Store {
    db: SqlitePool,
}

impl Store {
    pub async fn open(path: &Path) -> anyhow::Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            // Read-only container without /tmp, as in happenings-store.
            .pragma("temp_store", "MEMORY")
            .busy_timeout(std::time::Duration::from_secs(10));
        Self::connect(SqlitePoolOptions::new().max_connections(4), options).await
    }

    pub async fn in_memory() -> anyhow::Result<Self> {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None);
        Self::connect(pool, SqliteConnectOptions::new().in_memory(true)).await
    }

    async fn connect(
        pool: SqlitePoolOptions,
        options: SqliteConnectOptions,
    ) -> anyhow::Result<Self> {
        let db = pool.connect_with(options).await?;
        sqlx::migrate!().run(&db).await?;
        Ok(Store { db })
    }

    pub async fn key(&self) -> Result<Option<String>> {
        sqlx::query_scalar("SELECT pem FROM own_key")
            .fetch_optional(&self.db)
            .await
    }

    /// The first one stays.
    pub async fn keep_key(&self, pem: &str) -> Result<()> {
        sqlx::query("INSERT INTO own_key (one, pem) VALUES (1, ?) ON CONFLICT DO NOTHING")
            .bind(pem)
            .execute(&self.db)
            .await
            .map(|_| ())
    }

    /// Whether they are new. `None` if there is no room for more.
    pub async fn follow(&self, handle: &str, actor: &str, inbox: &str) -> Result<Option<bool>> {
        let all: i64 = sqlx::query_scalar("SELECT count(*) FROM follower")
            .fetch_one(&self.db)
            .await?;
        let known = sqlx::query("UPDATE follower SET inbox = ? WHERE handle = ? AND actor = ?")
            .bind(inbox)
            .bind(handle)
            .bind(actor)
            .execute(&self.db)
            .await?;
        if known.rows_affected() > 0 {
            return Ok(Some(false));
        }
        if all >= MAX_FOLLOWERS {
            return Ok(None);
        }
        let new = sqlx::query(
            "INSERT INTO follower (handle, actor, inbox, at) VALUES (?, ?, ?, ?) ON CONFLICT DO NOTHING",
        )
        .bind(handle)
        .bind(actor)
        .bind(inbox)
        .bind(ms(Utc::now()))
        .execute(&self.db)
        .await?;
        Ok(Some(new.rows_affected() > 0))
    }

    pub async fn unfollow(&self, handle: &str, actor: &str) -> Result<()> {
        sqlx::query("DELETE FROM follower WHERE handle = ? AND actor = ?")
            .bind(handle)
            .bind(actor)
            .execute(&self.db)
            .await
            .map(|_| ())
    }

    pub async fn follows(&self, actor: &str) -> Result<bool> {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM follower WHERE actor = ?)")
            .bind(actor)
            .fetch_one(&self.db)
            .await
    }

    /// An account that no longer exists.
    pub async fn forget(&self, actor: &str) -> Result<()> {
        sqlx::query("DELETE FROM follower WHERE actor = ?")
            .bind(actor)
            .execute(&self.db)
            .await
            .map(|_| ())
    }

    /// All followers of a calendar that is closed.
    pub async fn let_go(&self, handle: &str) -> Result<()> {
        sqlx::query("DELETE FROM follower WHERE handle = ?")
            .bind(handle)
            .execute(&self.db)
            .await
            .map(|_| ())
    }

    pub async fn followers(&self, handle: &str) -> Result<i64> {
        sqlx::query_scalar("SELECT count(*) FROM follower WHERE handle = ?")
            .bind(handle)
            .fetch_one(&self.db)
            .await
    }

    /// Where its followers are, every server once.
    pub async fn inboxes(&self, handle: &str) -> Result<Vec<String>> {
        sqlx::query_scalar("SELECT DISTINCT inbox FROM follower WHERE handle = ?")
            .bind(handle)
            .fetch_all(&self.db)
            .await
    }

    /// Not before `due`.
    pub async fn send(
        &self,
        handle: &str,
        inbox: &str,
        bodies: &[String],
        due: DateTime<Utc>,
    ) -> Result<()> {
        let mut tx = self.db.begin().await?;
        for body in bodies {
            sqlx::query("INSERT INTO parcel (handle, inbox, body, due) VALUES (?, ?, ?, ?)")
                .bind(handle)
                .bind(inbox)
                .bind(body)
                .bind(ms(due))
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await
    }

    /// In the order they were written, because an update must not overtake its event.
    pub async fn due(&self, now: DateTime<Utc>, limit: i64) -> Result<Vec<Parcel>> {
        sqlx::query_as(
            "SELECT id, handle, inbox, body FROM parcel p WHERE NOT EXISTS
                (SELECT 1 FROM parcel e WHERE e.inbox = p.inbox AND e.id <= p.id AND e.due > ?)
             ORDER BY id LIMIT ?",
        )
        .bind(ms(now))
        .bind(limit)
        .fetch_all(&self.db)
        .await
    }

    pub async fn arrived(&self, parcel: i64) -> Result<()> {
        sqlx::query("DELETE FROM parcel WHERE id = ?")
            .bind(parcel)
            .execute(&self.db)
            .await
            .map(|_| ())
    }

    /// Later, and in the end not at all.
    pub async fn postpone(&self, parcel: i64, now: DateTime<Utc>) -> Result<()> {
        sqlx::query("UPDATE parcel SET due = ? + (60000 << tries), tries = tries + 1 WHERE id = ?")
            .bind(ms(now))
            .bind(parcel)
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM parcel WHERE id = ? AND tries >= ?")
            .bind(parcel)
            .bind(TRIES)
            .execute(&self.db)
            .await
            .map(|_| ())
    }

    /// A server that says it is gone for good.
    pub async fn abandon(&self, inbox: &str) -> Result<()> {
        let mut tx = self.db.begin().await?;
        for table in ["parcel", "follower"] {
            sqlx::query(&format!("DELETE FROM {table} WHERE inbox = ?"))
                .bind(inbox)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await
    }
}
