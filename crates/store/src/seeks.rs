//! Artists an agent system looks for, and what came of it (ADR 0076).

use crate::matches::PLAYING;
use crate::{Result, Store};
use chrono::{DateTime, Duration, Utc};
use sqlx::FromRow;

/// Nobody is looked for twice within so many days, unless a person asks.
const AGAIN_DAYS: i64 = 180;
/// After so many failures it is no use.
const TRIES: i64 = 3;

#[derive(Debug, Clone, Default, PartialEq, FromRow)]
pub struct Seek {
    pub id: i64,
    pub artist_id: i64,
    pub agent: String,
    /// Its number at the agent. Empty: it has not arrived there yet.
    pub run: String,
    /// `wanted` (a person asked for it), `running`, `done`, `none` (nobody found) or `failed`.
    pub state: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    /// What was wrong with the first answer, once it was told so.
    pub retort: String,
    pub note: String,
}

impl Store {
    /// Whom our own search has looked for and not found, and who appears here soon or is
    /// followed: the next first. Nobody a person has said no to, and nobody the search is still
    /// to look for.
    pub async fn lost_artists(&self, now: DateTime<Utc>, most: i64) -> Result<Vec<(i64, String)>> {
        let sql = format!(
            "SELECT id, name FROM (
                SELECT a.id, a.name, (SELECT min(e.start_date) {PLAYING}) AS soon,
                    EXISTS (SELECT 1 FROM follow f WHERE f.target_type = 'artist'
                        AND f.target_id = CAST(a.id AS TEXT)) AS followed
                FROM artist a JOIN artist_profile p ON p.artist_id = a.id
                WHERE p.state = 'none' AND p.how != 'person' AND p.note = '' AND NOT p.asked
                    AND p.next_at > ?1
                    AND NOT EXISTS (SELECT 1 FROM artist_match m WHERE m.artist_id = a.id
                        AND m.state IN ('done', 'open', 'waiting'))
                    AND NOT EXISTS (SELECT 1 FROM artist_errand x WHERE x.artist_id = a.id
                        AND (x.state IN ('wanted', 'running')
                            OR (x.state IN ('done', 'none') AND x.started_at > ?2)
                            OR (x.state = 'failed' AND x.started_at > ?3)))
                    AND (SELECT count(*) FROM artist_errand x WHERE x.artist_id = a.id
                        AND x.state = 'failed' AND x.started_at > ?2) < {TRIES}
             ) WHERE soon IS NOT NULL OR followed
             ORDER BY soon IS NULL, soon, id LIMIT ?4"
        );
        Ok(sqlx::query_as(&sql)
            .bind(now)
            .bind(now - Duration::days(AGAIN_DAYS))
            .bind(now - Duration::days(1))
            .bind(most)
            .fetch_all(&self.db)
            .await?)
    }

    /// A person wants the agent to look for them.
    pub async fn want_seek(&self, artist: i64) -> Result<()> {
        sqlx::query(
            "INSERT INTO artist_errand (artist_id, state, started_at) SELECT ?1, 'wanted', ?2
             WHERE NOT EXISTS (SELECT 1 FROM artist_errand
                WHERE artist_id = ?1 AND state IN ('wanted', 'running'))",
        )
        .bind(artist)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// A new one, before the agent knows of it. Takes the place of a wish.
    pub async fn begin_seek(&self, artist: i64, agent: &str) -> Result<Seek> {
        sqlx::query("DELETE FROM artist_errand WHERE artist_id = ? AND state = 'wanted'")
            .bind(artist)
            .execute(&self.db)
            .await?;
        Ok(sqlx::query_as(
            "INSERT INTO artist_errand (artist_id, agent, state, started_at)
             VALUES (?, ?, 'running', ?) RETURNING *",
        )
        .bind(artist)
        .bind(agent)
        .bind(Utc::now())
        .fetch_one(&self.db)
        .await?)
    }

    /// Those in this state, the oldest first.
    pub async fn seeks(&self, state: &str) -> Result<Vec<Seek>> {
        Ok(
            sqlx::query_as("SELECT * FROM artist_errand WHERE state = ? ORDER BY id")
                .bind(state)
                .fetch_all(&self.db)
                .await?,
        )
    }

    /// The last one about this artist.
    pub async fn last_seek(&self, artist: i64) -> Result<Option<Seek>> {
        Ok(
            sqlx::query_as("SELECT * FROM artist_errand WHERE artist_id = ? ORDER BY id DESC")
                .bind(artist)
                .fetch_optional(&self.db)
                .await?,
        )
    }

    pub async fn seeks_since(&self, since: DateTime<Utc>) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM artist_errand WHERE started_at >= ? AND state != 'wanted'",
        )
        .bind(since)
        .fetch_one(&self.db)
        .await?)
    }

    pub async fn save_seek(&self, s: &Seek) -> Result<()> {
        sqlx::query(
            "UPDATE artist_errand SET run = ?, state = ?, ended_at = ?, retort = ?, note = ?
             WHERE id = ?",
        )
        .bind(&s.run)
        .bind(&s.state)
        .bind(s.ended_at)
        .bind(&s.retort)
        .bind(&s.note)
        .bind(s.id)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// As if it had never been given.
    pub async fn forget_seek(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM artist_errand WHERE id = ?")
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }
}
