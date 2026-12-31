//! Who an artist is, as pages on the web say (ADR 0034).

use crate::matches::{MUSIC, PLAYING};
use crate::{Result, Store};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Default, PartialEq, FromRow, Serialize, Deserialize)]
pub struct ArtistProfile {
    pub artist_id: i64,
    /// `waiting`, `done`, `open` or `none`.
    pub state: String,
    /// A person wants it now.
    pub asked: bool,
    pub note: String,
    /// Why we believe it: `link`, `venue`, `person` or `model`.
    pub how: String,
    pub what: String,
    pub about: String,
    pub fields: String,
    pub url: Option<String>,
    pub links: String,
    pub sources: String,
    pub model: Option<String>,
    pub raw_hash: String,
    pub refused: String,
    pub next_at: DateTime<Utc>,
    pub changed_at: DateTime<Utc>,
}

/// Where an artist appears here soon.
#[derive(Debug, Clone, FromRow)]
pub struct Appearance {
    pub title: String,
    pub schema_type: String,
    /// The event's own page.
    pub url: Option<String>,
    pub venue: String,
    pub city: String,
}

impl Store {
    /// The next artist to search for, and whether a person asked. Without being asked we search
    /// once MusicBrainz has answered and the pages of their events are read: these are the best
    /// way to tell namesakes apart. Whom somebody looks at comes first, whom MusicBrainz knows
    /// last. `all`: MusicBrainz is not asked here.
    pub async fn due_profile(&self, now: DateTime<Utc>, all: bool) -> Result<Option<(i64, bool)>> {
        let sql = format!(
            "SELECT id, asked FROM (
                SELECT a.id, coalesce(p.asked, 0) AS asked, coalesce(p.state = 'waiting', 0) AS wanted,
                    EXISTS (SELECT 1 FROM follow f WHERE f.target_type = 'artist'
                        AND f.target_id = CAST(a.id AS TEXT)) AS followed,
                    (SELECT min(e.start_date) {PLAYING}) AS soon,
                    EXISTS (SELECT 1 {PLAYING} AND NOT {MUSIC}) AS other,
                    coalesce(m.state, '') AS known,
                    EXISTS (SELECT 1 {PLAYING} AND e.url IS NOT NULL AND NOT EXISTS (
                        SELECT 1 FROM research r WHERE r.event_id = e.id AND r.state != 'waiting')) AS unread
                FROM artist a LEFT JOIN artist_profile p ON p.artist_id = a.id
                    LEFT JOIN artist_match m ON m.artist_id = a.id
                WHERE p.artist_id IS NULL OR (p.next_at <= ?1 AND (p.asked
                    OR (p.state != 'open' AND NOT (p.state = 'none' AND p.how = 'person'))))
             ) WHERE asked OR (NOT unread AND (
                (soon IS NOT NULL AND other)
                OR ((soon IS NOT NULL OR followed OR wanted)
                    AND (?2 OR known IN ('none', 'open', 'done')))))
             ORDER BY asked DESC, wanted DESC, followed DESC, known = 'done', soon IS NULL, soon, id LIMIT 1"
        );
        Ok(sqlx::query_as(&sql)
            .bind(now)
            .bind(all)
            .fetch_optional(&self.db)
            .await?)
    }

    pub async fn artist_profile(&self, artist: i64) -> Result<Option<ArtistProfile>> {
        Ok(
            sqlx::query_as("SELECT * FROM artist_profile WHERE artist_id = ?")
                .bind(artist)
                .fetch_optional(&self.db)
                .await?,
        )
    }

    /// Those a person should look at: (id, name, what they may be).
    pub async fn open_profiles(&self) -> Result<Vec<(i64, String, String)>> {
        Ok(sqlx::query_as(
            "SELECT a.id, a.name, p.what FROM artist_profile p JOIN artist a ON a.id = p.artist_id
             WHERE p.state = 'open' ORDER BY a.name COLLATE NOCASE",
        )
        .fetch_all(&self.db)
        .await?)
    }

    /// Public events here, the soonest first.
    pub async fn appearances(&self, artist: i64, now: DateTime<Utc>) -> Result<Vec<Appearance>> {
        Ok(sqlx::query_as(
            "SELECT e.title, e.schema_type, e.url, v.name AS venue, v.city
             FROM event e JOIN event_artist ea ON ea.event_id = e.id JOIN venue v ON v.id = e.venue_id
             WHERE ea.artist_id = ? AND e.visibility != 'private'
             ORDER BY coalesce(e.end_date, e.start_date) < ?, e.start_date LIMIT 5",
        )
        .bind(artist)
        .bind(now)
        .fetch_all(&self.db)
        .await?)
    }

    /// Who shares a bill with them, whoever is here least often first: their names say most.
    pub async fn on_the_same_bill(&self, artist: i64) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT a.name FROM event_artist mine JOIN event e ON e.id = mine.event_id
                JOIN event_artist x ON x.event_id = e.id AND x.artist_id != mine.artist_id
                JOIN artist a ON a.id = x.artist_id
             WHERE mine.artist_id = ? AND e.visibility != 'private' GROUP BY a.id
             ORDER BY (SELECT count(*) FROM event_artist y WHERE y.artist_id = a.id),
                length(a.name) DESC, a.id LIMIT 5",
        )
        .bind(artist)
        .fetch_all(&self.db)
        .await?)
    }

    /// Keeps a profile. As with a match, its website becomes the artist's if nobody has entered
    /// one, and goes again with the profile.
    pub async fn save_profile(&self, p: &ArtistProfile) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query(
            "UPDATE artist SET url = NULL WHERE id = ?1
                AND url = (SELECT url FROM artist_profile WHERE artist_id = ?1 AND state = 'done')",
        )
        .bind(p.artist_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE artist SET url = coalesce(url, (SELECT o.url FROM (
                SELECT 1 AS n, url FROM artist_match WHERE artist_id = ?1 UNION ALL SELECT 2, ?2) o
                WHERE o.url IS NOT NULL AND o.url NOT IN (SELECT url FROM artist_unlinked WHERE artist_id = ?1)
                ORDER BY n LIMIT 1))
             WHERE id = ?1",
        )
        .bind(p.artist_id)
        .bind(p.url.as_ref().filter(|_| p.state == "done"))
        .execute(&mut *tx)
        .await?;
        // The artist may be gone by now, which is no reason to complain.
        sqlx::query(
            "INSERT OR REPLACE INTO artist_profile (artist_id, state, asked, note, how, what, about,
                fields, url, links, sources, model, raw_hash, refused, next_at, changed_at)
             SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16
             FROM artist WHERE id = ?1",
        )
        .bind(p.artist_id)
        .bind(&p.state)
        .bind(p.asked)
        .bind(&p.note)
        .bind(&p.how)
        .bind(&p.what)
        .bind(&p.about)
        .bind(&p.fields)
        .bind(&p.url)
        .bind(&p.links)
        .bind(&p.sources)
        .bind(&p.model)
        .bind(&p.raw_hash)
        .bind(&p.refused)
        .bind(p.next_at)
        .bind(p.changed_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
