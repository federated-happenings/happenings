//! One SQLite file (ADR 0017). The only place with SQL.

mod calendars;

pub use calendars::{Calendar, Told, PER_DAY};

use chrono::{DateTime, Duration, Utc};
use happenings_network::{
    artist_id, Area, Body, Neighbour, Passed, Record, Signed, Snapshot, FORMAT,
};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{FromRow, QueryBuilder, Sqlite, SqlitePool};
use std::collections::BTreeSet;
use std::path::Path;

pub type Result<T> = std::result::Result<T, sqlx::Error>;

/// Records per answer. Small enough for a phone's connection, large enough to be done soon.
const PAGE: usize = 500;
/// Venues per answer, events of each, and bytes in all. Instances refuse more than 5 MB.
const VENUES: i64 = 150;
const PROGRAMME: i64 = 12;
const MAX_VENUES: usize = 2 * 1024 * 1024;
/// Networks an author can agree to: more than there will be.
const MAX_NETWORKS: usize = 10;

#[derive(Debug, Clone, FromRow)]
pub struct Author {
    pub key: String,
    pub name: String,
    pub state: String,
    pub seen_at: DateTime<Utc>,
    pub events: i64,
}

#[derive(Debug, Clone, Copy, Default, FromRow)]
pub struct Totals {
    pub instances: i64,
    pub venues: i64,
    pub events: i64,
}

#[derive(Clone)]
pub struct Store {
    db: SqlitePool,
}

#[derive(FromRow)]
struct Row {
    seq: i64,
    kind: String,
    venue: Option<String>,
    artists: Option<String>,
    payload: String,
    sig: String,
}

impl Store {
    pub async fn open(path: &Path) -> anyhow::Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            // Safe with WAL. A crash loses at most the last seconds, and instances send again.
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            // Read-only container without /tmp, as in happenings-store.
            .pragma("temp_store", "MEMORY")
            .busy_timeout(std::time::Duration::from_secs(10));
        Self::connect(SqlitePoolOptions::new().max_connections(8), options).await
    }

    pub async fn in_memory() -> anyhow::Result<Self> {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None);
        let options = SqliteConnectOptions::new()
            .in_memory(true)
            .foreign_keys(true);
        Self::connect(pool, options).await
    }

    async fn connect(
        pool: SqlitePoolOptions,
        options: SqliteConnectOptions,
    ) -> anyhow::Result<Self> {
        let db = pool.connect_with(options).await?;
        sqlx::migrate!().run(&db).await?;
        Ok(Store { db })
    }

    pub async fn ping(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(&self.db).await.map(|_| ())
    }

    /// The author's state; a new one starts as `state`. `None` if too many are waiting.
    pub async fn admit(&self, key: &str, state: &str, max_waiting: i64) -> Result<Option<String>> {
        let known: Option<String> = sqlx::query_scalar("SELECT state FROM author WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.db)
            .await?;
        if let Some(s) = known {
            sqlx::query("UPDATE author SET seen_at = ? WHERE key = ?")
                .bind(Utc::now())
                .bind(key)
                .execute(&self.db)
                .await?;
            return Ok(Some(s));
        }
        if state == "waiting" {
            let waiting: i64 =
                sqlx::query_scalar("SELECT count(*) FROM author WHERE state = 'waiting'")
                    .fetch_one(&self.db)
                    .await?;
            if waiting >= max_waiting {
                return Ok(None);
            }
        }
        sqlx::query(
            "INSERT INTO author (key, state, created_at, seen_at) VALUES (?, ?, ?3, ?3) ON CONFLICT DO NOTHING",
        )
        .bind(key)
        .bind(state)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(Some(state.to_owned()))
    }

    pub async fn set_state(&self, key: &str, state: &str) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query("UPDATE author SET state = ? WHERE key = ?")
            .bind(state)
            .bind(key)
            .execute(&mut *tx)
            .await?;
        if state == "blocked" {
            sqlx::query("DELETE FROM record WHERE author = ?")
                .bind(key)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await
    }

    pub async fn count(&self, author: &str) -> Result<i64> {
        sqlx::query_scalar("SELECT count(*) FROM record WHERE author = ? AND kind != 'gone'")
            .bind(author)
            .fetch_one(&self.db)
            .await
    }

    /// Keeps records that are newer than what is there. Returns how many were taken.
    pub async fn put(&self, records: &[(Record, &Signed)]) -> Result<usize> {
        let mut tx = self.db.begin().await?;
        let mut taken = 0;
        for (r, signed) in records {
            let at = r.at.timestamp_millis();
            let known: Option<i64> =
                sqlx::query_scalar("SELECT at FROM record WHERE author = ? AND id = ?")
                    .bind(&r.author)
                    .bind(&r.id)
                    .fetch_optional(&mut *tx)
                    .await?;
            // Also keeps old versions from being played back after a record is gone.
            if known.is_some_and(|k| k >= at) {
                continue;
            }
            let (mut venue, mut artists, mut place) = (None, None, None);
            let mut target = None;
            let mut page = None;
            let days = |n: i64| Some((r.at + Duration::days(n)).timestamp_millis());
            let month = |n: i64| Some((r.at + Duration::days(30 * n)).timestamp_millis());
            let ends = match &r.body {
                Body::Venue(v) => {
                    place = v.point();
                    None
                }
                Body::Event { venue: v, event } => {
                    venue = Some(v.as_str());
                    let ids: Vec<String> = event.performers.iter().map(|p| artist_id(p)).collect();
                    artists = Some(ids.join("\n")).filter(|a| !a.is_empty());
                    page = event.url.as_deref().filter(|_| event.details.is_some());
                    let end = event
                        .end_date
                        .unwrap_or(event.start_date + Duration::hours(24));
                    Some(end.timestamp_millis())
                }
                Body::Source { venue: v, .. } => {
                    venue = Some(v.as_str());
                    month(2)
                }
                Body::Wish { helpers, .. } => {
                    target = Some(helpers.join("\n"));
                    days(4)
                }
                Body::Answer(a) => {
                    venue = Some(a.wish.as_str());
                    target = Some(a.to.clone());
                    days(4)
                }
                Body::Offer { .. } => days(3),
                Body::Gone => month(14),
                Body::Artist(_) | Body::Instance { .. } => None,
            };
            if let Body::Instance { name, networks } = &r.body {
                sqlx::query("UPDATE author SET name = ? WHERE key = ?")
                    .bind(name)
                    .bind(&r.author)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM agreed WHERE author = ?")
                    .bind(&r.author)
                    .execute(&mut *tx)
                    .await?;
                for network in networks.iter().take(MAX_NETWORKS) {
                    sqlx::query("INSERT OR IGNORE INTO agreed (author, network) VALUES (?, ?)")
                        .bind(&r.author)
                        .bind(network)
                        .execute(&mut *tx)
                        .await?;
                }
            }
            sqlx::query(
                "INSERT OR REPLACE INTO record (author, id, kind, at, ends, venue, artists, lat, lon, payload, sig, target, page)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&r.author)
            .bind(&r.id)
            .bind(r.body.kind())
            .bind(at)
            .bind(ends)
            .bind(venue)
            .bind(artists)
            .bind(place.map(|p| p.lat))
            .bind(place.map(|p| p.lon))
            .bind(&signed.payload)
            .bind(&signed.sig)
            .bind(target)
            .bind(page)
            .execute(&mut *tx)
            .await?;
            taken += 1;
        }
        tx.commit().await?;
        Ok(taken)
    }

    /// What an author said after `since`. Events outside the area are left out; those whose
    /// venue has no coordinates are not. Every event brings its venue, the sources of the
    /// venue and the artists' records along, so a page can be understood on its own.
    pub async fn page(&self, author: &str, since: i64, area: Option<Area>) -> Result<Snapshot> {
        let b = area.map(Area::bounds);
        // Asked first: what arrives meanwhile belongs to the next page.
        let last: i64 =
            sqlx::query_scalar("SELECT coalesce(max(seq), 0) FROM record WHERE author = ?")
                .bind(author)
                .fetch_one(&self.db)
                .await?;
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT r.seq, r.kind, r.venue, r.artists, r.payload, r.sig FROM record r
             LEFT JOIN record v ON r.venue IS NOT NULL AND v.author = r.author AND v.id = r.venue
             WHERE r.author = ?1 AND r.seq > ?2 AND r.seq <= ?9 AND r.kind IN ('event', 'gone', 'source', 'venue')
                AND (r.ends IS NULL OR r.ends > ?3)
                AND (?4 IS NULL OR coalesce(r.lat, v.lat) IS NULL
                    OR (coalesce(r.lat, v.lat) BETWEEN ?4 AND ?5 AND coalesce(r.lon, v.lon) BETWEEN ?6 AND ?7))
             ORDER BY r.seq LIMIT ?8",
        )
        .bind(author)
        .bind(since)
        .bind(Utc::now().timestamp_millis())
        .bind(b.map(|b| b.0))
        .bind(b.map(|b| b.1))
        .bind(b.map(|b| b.2))
        .bind(b.map(|b| b.3))
        .bind(PAGE as i64)
        .bind(last)
        .fetch_all(&self.db)
        .await?;
        let more = rows.len() == PAGE;
        let cursor = match rows.last() {
            Some(r) if more => r.seq,
            _ => last.max(since),
        };

        let mut ids = BTreeSet::new();
        let mut venues = BTreeSet::new();
        for r in rows.iter().filter(|r| r.kind == "event") {
            venues.extend(r.venue.clone());
            ids.extend(r.artists.iter().flat_map(|a| a.lines()).map(str::to_owned));
        }
        let mut records: Vec<Signed> = Vec::new();
        if !venues.is_empty() {
            let mut q: QueryBuilder<Sqlite> =
                QueryBuilder::new("SELECT payload, sig FROM record WHERE author = ");
            q.push_bind(author).push(" AND id IN (");
            let mut list = q.separated(", ");
            for id in venues.iter().chain(&ids) {
                list.push_bind(id);
            }
            q.push(") AND kind != 'gone' UNION ALL SELECT payload, sig FROM record WHERE kind = 'source' AND author = ");
            q.push_bind(author).push(" AND venue IN (");
            let mut list = q.separated(", ");
            for id in &venues {
                list.push_bind(id);
            }
            q.push(")");
            let context: Vec<(String, String)> = q.build_query_as().fetch_all(&self.db).await?;
            records.extend(
                context
                    .into_iter()
                    .map(|(payload, sig)| Signed { payload, sig }),
            );
        }
        records.extend(rows.into_iter().map(|r| Signed {
            payload: r.payload,
            sig: r.sig,
        }));
        Ok(Snapshot {
            format: FORMAT,
            records,
            cursor: Some(cursor),
            more,
        })
    }

    pub async fn offers(&self) -> Result<Vec<Passed>> {
        self.passed("r.kind = 'offer'", "").await
    }

    /// Oldest first, only what nobody has answered, and only a few of each author, so that
    /// nobody is crowded out.
    pub async fn wishes(&self, helper: &str) -> Result<Vec<Passed>> {
        self.passed(
            "r.kind = 'wish' AND instr(r.target, ?2) > 0 AND NOT EXISTS (SELECT 1 FROM record a
                WHERE a.kind = 'answer' AND a.target = r.author AND a.venue = r.id AND a.at >= r.at
                AND instr(r.target, a.author) > 0)",
            helper,
        )
        .await
        .map(|all| {
            let mut turn = std::collections::HashMap::<String, usize>::new();
            all.into_iter()
                .filter(|p| {
                    let n = turn.entry(p.author.clone()).or_default();
                    *n += 1;
                    *n <= 10
                })
                .take(100)
                .collect()
        })
    }

    pub async fn answers(&self, asker: &str) -> Result<Vec<Passed>> {
        self.passed(
            "r.kind = 'answer' AND r.target = ?2 AND EXISTS (SELECT 1 FROM record w
                WHERE w.author = ?2 AND w.id = r.venue AND w.kind = 'wish' AND w.at <= r.at
                AND instr(w.target, r.author) > 0)",
            asker,
        )
        .await
    }

    /// Events with this page that somebody has found out more about.
    pub async fn details(&self, page: &str) -> Result<Vec<Passed>> {
        let mut all = self.passed("r.page = ?2", page).await?;
        all.truncate(20);
        Ok(all)
    }

    /// `condition` is one of the above, never something that came in.
    async fn passed(&self, condition: &str, key: &str) -> Result<Vec<Passed>> {
        let rows: Vec<(String, String, String, String)> = sqlx::query_as(&format!(
            "SELECT r.author, a.name, r.payload, r.sig FROM record r JOIN author a ON a.key = r.author
             WHERE a.state = 'open' AND r.ends > ?1 AND {condition} ORDER BY r.at LIMIT 1000"
        ))
        .bind(Utc::now().timestamp_millis())
        .bind(key)
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(author, name, payload, sig)| Passed {
                author,
                name,
                signed: Signed { payload, sig },
            })
            .collect())
    }

    pub async fn record(&self, author: &str, id: &str) -> Result<Option<Signed>> {
        let row: Option<(String, String)> = sqlx::query_as(
            "SELECT payload, sig FROM record WHERE author = ? AND id = ? AND kind != 'gone'",
        )
        .bind(author)
        .bind(id)
        .fetch_optional(&self.db)
        .await?;
        Ok(row.map(|(payload, sig)| Signed { payload, sig }))
    }

    pub async fn author(&self, key: &str) -> Result<Option<Author>> {
        sqlx::query_as("SELECT key, name, state, seen_at, 0 AS events FROM author WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.db)
            .await
    }

    pub async fn authors(&self, state: &str) -> Result<Vec<Author>> {
        sqlx::query_as(
            "SELECT key, name, state, seen_at,
                (SELECT count(*) FROM record r WHERE r.author = key AND r.kind = 'event' AND r.ends > ?2) AS events
             FROM author WHERE state = ?1 ORDER BY events DESC, name LIMIT 500",
        )
        .bind(state)
        .bind(Utc::now().timestamp_millis())
        .fetch_all(&self.db)
        .await
    }

    /// Venues in the area with their sources and next events, by everybody but `but`; those
    /// with the most events first. An answer has a limit, however many venues there are.
    pub async fn venues(&self, area: Area, but: &str) -> Result<Vec<Passed>> {
        let b = area.bounds();
        let now = Utc::now().timestamp_millis();
        let venues: Vec<(String, String, String, String, String)> = sqlx::query_as(
            "SELECT v.author, a.name, v.id, v.payload, v.sig FROM record v JOIN author a ON a.key = v.author
             WHERE v.kind = 'venue' AND a.state = 'open' AND v.author != ?1
                AND v.lat BETWEEN ?2 AND ?3 AND v.lon BETWEEN ?4 AND ?5
             ORDER BY (SELECT count(*) FROM record e WHERE e.kind = 'event' AND e.author = v.author
                AND e.venue = v.id AND e.ends > ?6) DESC, v.seq LIMIT ?7",
        )
        .bind(but)
        .bind(b.0)
        .bind(b.1)
        .bind(b.2)
        .bind(b.3)
        .bind(now)
        .bind(VENUES)
        .fetch_all(&self.db)
        .await?;
        let mut out = Vec::new();
        let mut size = 0;
        for (author, name, id, payload, sig) in venues {
            let mut about = vec![(payload, sig)];
            let next: Vec<(String, String)> = sqlx::query_as(
                "SELECT payload, sig FROM (SELECT payload, sig FROM record
                    WHERE kind = 'source' AND author = ?1 AND venue = ?2 AND ends > ?3 LIMIT 3)
                 UNION ALL SELECT payload, sig FROM (SELECT payload, sig FROM record
                    WHERE kind = 'event' AND author = ?1 AND venue = ?2 AND ends > ?3
                    ORDER BY ends LIMIT ?4)",
            )
            .bind(&author)
            .bind(&id)
            .bind(now)
            .bind(PROGRAMME)
            .fetch_all(&self.db)
            .await?;
            about.extend(next);
            size += about.iter().map(|(p, _)| p.len() + 400).sum::<usize>();
            if size > MAX_VENUES {
                break;
            }
            out.extend(about.into_iter().map(|(payload, sig)| Passed {
                author: author.clone(),
                name: name.clone(),
                signed: Signed { payload, sig },
            }));
        }
        Ok(out)
    }

    /// Open instances that know venues in the area, most venues first.
    pub async fn neighbours(&self, area: Option<Area>) -> Result<Vec<Neighbour>> {
        let b = area.map(Area::bounds);
        let rows: Vec<(String, String, i64)> = sqlx::query_as(
            "SELECT a.key, a.name, count(v.seq) AS venues FROM author a
             JOIN record v ON v.author = a.key AND v.kind = 'venue'
             WHERE a.state = 'open' AND (?1 IS NULL OR (v.lat BETWEEN ?1 AND ?2 AND v.lon BETWEEN ?3 AND ?4))
             GROUP BY a.key ORDER BY venues DESC, a.name LIMIT 100",
        )
        .bind(b.map(|b| b.0))
        .bind(b.map(|b| b.1))
        .bind(b.map(|b| b.2))
        .bind(b.map(|b| b.3))
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(key, name, venues)| Neighbour { key, name, venues })
            .collect())
    }

    pub async fn totals(&self) -> Result<Totals> {
        sqlx::query_as(
            "SELECT (SELECT count(*) FROM author WHERE state = 'open') AS instances,
                (SELECT count(*) FROM record JOIN author ON key = author WHERE kind = 'venue' AND state = 'open') AS venues,
                (SELECT count(*) FROM record JOIN author ON key = author WHERE kind = 'event' AND state = 'open' AND ends > ?) AS events",
        )
        .bind(Utc::now().timestamp_millis())
        .fetch_one(&self.db)
        .await
    }

    /// Forgets what is over, and authors nobody let in within a month.
    pub async fn tidy(&self) -> Result<()> {
        sqlx::query("DELETE FROM record WHERE ends < ?")
            .bind((Utc::now() - Duration::days(1)).timestamp_millis())
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM told WHERE ends < ?")
            .bind((Utc::now() - Duration::days(30)).timestamp_millis())
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM author WHERE state = 'waiting' AND seen_at < ?")
            .bind(Utc::now() - Duration::days(30))
            .execute(&self.db)
            .await?;
        Ok(())
    }
}
