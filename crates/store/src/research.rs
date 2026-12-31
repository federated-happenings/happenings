//! Jobs that find out more about one event each, and what they found (ADR 0025).

use crate::{Planned, Result, Store};
use chrono::{DateTime, Utc};
use happenings_core::Details;
use sqlx::FromRow;
use std::collections::HashMap;

#[derive(Debug, Clone, FromRow)]
pub struct Job {
    pub event_id: i64,
    pub title: String,
    pub start_date: DateTime<Utc>,
    pub venue: String,
    /// `waiting`, `done` or `failed`.
    pub state: String,
    pub note: String,
    pub changed_at: Option<DateTime<Utc>>,
    pub via: Option<String>,
}

#[derive(Debug, Clone, FromRow)]
pub struct Research {
    pub event_id: i64,
    pub url: String,
    pub state: String,
    pub note: String,
    pub tries: i64,
    pub next_at: DateTime<Utc>,
    pub changed_at: DateTime<Utc>,
    pub description: Option<String>,
    pub genres: String,
    pub source: String,
    pub model: Option<String>,
    pub raw_hash: String,
    pub via: Option<String>,
    /// Where the page leads, away from its own website. One address per line.
    pub links: String,
    /// JSON; empty: nothing known.
    pub sales: String,
    /// One name per line.
    pub lineup: String,
    /// JSON; `-`: looked, there is none; empty: not looked yet.
    pub poster: String,
}

impl Research {
    pub fn details(&self) -> Details {
        Details {
            description: self.description.clone(),
            genres: self.genres.lines().map(str::to_owned).collect(),
            sales: serde_json::from_str(&self.sales).unwrap_or_default(),
            lineup: self.lineup.lines().map(str::to_owned).collect(),
            poster: serde_json::from_str(&self.poster).ok(),
            source: self.source.clone(),
            model: self.model.clone(),
        }
    }
}

/// Upcoming events with a page of their own, except invented ones.
const JOBS: &str = "FROM event e JOIN venue v ON v.id = e.venue_id
    LEFT JOIN research r ON r.event_id = e.id AND r.url = e.url
    WHERE (e.start_date >= ?1 OR e.end_date >= ?1) AND e.status != 'cancelled' AND e.url IS NOT NULL
        AND e.visibility != 'private'
        AND EXISTS (SELECT 1 FROM observation o WHERE o.event_id = e.id AND o.extractor != 'demo')";

impl Store {
    /// The next events to look at, soonest first.
    pub async fn due_research(&self, now: DateTime<Utc>) -> Result<Vec<i64>> {
        // Something new from another instance ends the waiting.
        let sql = format!(
            "SELECT e.id {JOBS} AND (r.event_id IS NULL OR (r.state = 'waiting' AND (r.next_at <= ?1
                OR EXISTS (SELECT 1 FROM observation o WHERE o.event_id = e.id AND o.observed_at > r.changed_at
                    AND json_extract(o.extract_json, '$.details') IS NOT NULL)))
                OR (r.state = 'done' AND (e.schema_type = 'Festival' OR r.poster = '' OR (e.schema_type = 'ExhibitionEvent' AND r.raw_hash = '')) AND r.next_at <= ?1))
             ORDER BY e.start_date, e.id LIMIT 50"
        );
        Ok(sqlx::query_scalar(&sql)
            .bind(now)
            .fetch_all(&self.db)
            .await?)
    }

    /// Pages that have their next turn between now and then, see [`Store::due_research`].
    pub async fn planned(&self, now: DateTime<Utc>, until: DateTime<Utc>) -> Result<Vec<Planned>> {
        let sql = format!(
            "SELECT e.id AS event_id, e.title, v.name AS venue, r.state = 'waiting' AS waits, r.next_at
             {JOBS} AND r.next_at > ?1 AND r.next_at < ?2 AND (r.state = 'waiting'
                OR (r.state = 'done' AND (e.schema_type = 'Festival' OR r.poster = ''
                    OR (e.schema_type = 'ExhibitionEvent' AND r.raw_hash = ''))))
             ORDER BY r.next_at, e.id"
        );
        Ok(sqlx::query_as(&sql)
            .bind(now)
            .bind(until)
            .fetch_all(&self.db)
            .await?)
    }

    pub async fn jobs(&self, now: DateTime<Utc>) -> Result<Vec<Job>> {
        let sql = format!(
            "SELECT e.id AS event_id, e.title, e.start_date, v.name AS venue,
                coalesce(r.state, 'waiting') AS state, coalesce(r.note, '') AS note, r.changed_at, r.via
             {JOBS} ORDER BY e.start_date, e.id"
        );
        Ok(sqlx::query_as(&sql).bind(now).fetch_all(&self.db).await?)
    }

    pub async fn research(&self, event: i64) -> Result<Option<Research>> {
        Ok(sqlx::query_as("SELECT * FROM research WHERE event_id = ?")
            .bind(event)
            .fetch_optional(&self.db)
            .await?)
    }

    /// Genres as the events' own pages name them, one per line.
    pub async fn researched_genres(&self) -> Result<HashMap<i64, String>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT event_id, genres FROM research WHERE state = 'done' AND genres != ''",
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// Found out for another date of the same event on the same page.
    pub async fn twin(&self, event: i64, url: &str, title: &str) -> Result<Option<Research>> {
        Ok(sqlx::query_as(
            "SELECT r.* FROM research r JOIN event e ON e.id = r.event_id
             WHERE r.url = ? AND r.state = 'done' AND r.event_id != ? AND e.title = ? COLLATE NOCASE
             ORDER BY r.changed_at DESC LIMIT 1",
        )
        .bind(url)
        .bind(event)
        .bind(title)
        .fetch_optional(&self.db)
        .await?)
    }

    /// What instances we follow say about it: (details, name of the instance).
    pub async fn offered(&self, event: i64) -> Result<Vec<(Details, String)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT json_extract(o.extract_json, '$.details'), p.name FROM observation o
             JOIN channel c ON c.id = o.channel_id JOIN peer p ON p.url = c.url
             WHERE o.event_id = ? AND c.kind = 'peer'
                AND json_extract(o.extract_json, '$.details') IS NOT NULL ORDER BY o.id",
        )
        .bind(event)
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(json, name)| Some((serde_json::from_str(&json).ok()?, name)))
            .collect())
    }

    /// The event may be gone by now, which is no reason to complain.
    pub async fn save_research(&self, r: &Research) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO research (event_id, url, state, note, tries, next_at, changed_at,
                description, genres, source, model, raw_hash, via, links,
                sales, lineup, poster)
             SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17 FROM event WHERE id = ?1",
        )
        .bind(r.event_id)
        .bind(&r.url)
        .bind(&r.state)
        .bind(&r.note)
        .bind(r.tries)
        .bind(r.next_at)
        .bind(r.changed_at)
        .bind(&r.description)
        .bind(&r.genres)
        .bind(&r.source)
        .bind(&r.model)
        .bind(&r.raw_hash)
        .bind(&r.via)
        .bind(&r.links)
        .bind(&r.sales)
        .bind(&r.lineup)
        .bind(&r.poster)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Whoever plays at a festival often becomes known last, and whose work an exhibition shows
    /// is seldom in the programme. Only adds names, like a second source would.
    pub async fn learn_lineup(&self, event: i64, names: &[String]) -> Result<()> {
        let open: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM event WHERE id = ? AND schema_type IN ('Festival', 'ExhibitionEvent'))",
        )
        .bind(event)
        .fetch_one(&self.db)
        .await?;
        if open {
            self.add_artists(event, names).await?;
        }
        Ok(())
    }

    /// Everything that waits or failed starts again, or only one event, whatever its state.
    pub async fn research_again(&self, event: Option<i64>) -> Result<()> {
        sqlx::query("DELETE FROM research WHERE event_id = ?1 OR (?1 IS NULL AND state != 'done')")
            .bind(event)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// What we found out ourselves, to tell others.
    pub async fn own_research(&self) -> Result<Vec<Research>> {
        Ok(sqlx::query_as(
            "SELECT * FROM research WHERE state = 'done' AND via IS NULL AND model IS NOT NULL
                AND (description IS NOT NULL OR genres != '' OR sales != '' OR lineup != '' OR length(poster) > 1)",
        )
        .fetch_all(&self.db)
        .await?)
    }
}
