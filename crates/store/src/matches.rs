//! Which entry at MusicBrainz an artist is (ADR 0026).

use crate::{Result, Store, StoreError};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use std::collections::HashMap;

#[derive(Debug, Clone, Default, FromRow, Serialize, Deserialize)]
pub struct Match {
    pub artist_id: i64,
    /// `waiting`, `done`, `open` or `none`.
    pub state: String,
    pub mbid: Option<String>,
    /// Why we believe it: `link`, `genre`, `person`, `peer` or `model`.
    pub how: String,
    pub genres: String,
    pub url: Option<String>,
    pub links: String,
    /// See [`Match::choices`].
    pub options: String,
    pub refused: Option<String>,
    pub via: Option<String>,
    pub next_at: DateTime<Utc>,
    pub changed_at: DateTime<Utc>,
}

/// Somebody of the same name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Namesake {
    pub mbid: String,
    pub name: String,
    /// What tells them apart: a remark, the place, genres.
    pub about: String,
}

impl Match {
    pub fn choices(&self) -> Vec<Namesake> {
        serde_json::from_str(&self.options).unwrap_or_default()
    }
}

/// What we know about an artist without asking anybody.
#[derive(Debug, Clone, Default)]
pub struct Clues {
    pub links: Vec<String>,
    pub genres: Vec<String>,
}

/// Genres of an artist, by who says so, each one per line.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// What a person says. Then nothing else counts.
    pub by_hand: Option<String>,
    /// At MusicBrainz.
    pub listed: String,
    /// Genres, techniques and subjects on pages about them.
    pub fields: String,
    /// What the pages of their own evenings here said, one entry per evening.
    pub evenings: Vec<String>,
}

/// So many people on a bill still share what the evening is.
const FEW: i64 = 3;

/// Of an artist `a`: plays music here soon.
pub(crate) const PLAYING: &str = "FROM event_artist ea JOIN event e ON e.id = ea.event_id
    WHERE ea.artist_id = a.id AND (e.start_date >= ?1 OR e.end_date >= ?1)
        AND e.status != 'cancelled' AND e.visibility != 'private'
        AND EXISTS (SELECT 1 FROM observation o WHERE o.event_id = e.id AND o.extractor != 'demo')";
pub(crate) const MUSIC: &str = "e.schema_type IN ('MusicEvent', 'DanceEvent', 'Festival')";

impl Store {
    /// What is known about genres of these artists, or of all.
    pub async fn artist_genres(&self, of: Option<&[i64]>) -> Result<HashMap<i64, Known>> {
        let of = of.map(serde_json::to_string).transpose()?;
        let these = "(?1 IS NULL OR artist_id IN (SELECT value FROM json_each(?1)))";
        let rows = |sql: String| {
            let of = of.clone();
            async move {
                let rows: Vec<(i64, String)> =
                    sqlx::query_as(&sql).bind(of).fetch_all(&self.db).await?;
                Ok::<_, StoreError>(rows)
            }
        };
        let mut all: HashMap<i64, Known> = HashMap::new();
        for (artist, genres) in rows(format!(
            "SELECT artist_id, genres FROM artist_match
             WHERE state = 'done' AND genres != '' AND {these}"
        ))
        .await?
        {
            all.entry(artist).or_default().listed = genres;
        }
        for (artist, genres) in rows(format!(
            "SELECT artist_id, genres FROM artist_genres WHERE {these}"
        ))
        .await?
        {
            all.entry(artist).or_default().by_hand = Some(genres);
        }
        for (artist, fields) in rows(format!(
            "SELECT artist_id, fields FROM artist_profile
             WHERE state = 'done' AND fields != '' AND {these}"
        ))
        .await?
        {
            all.entry(artist).or_default().fields = fields;
        }
        // What a festival or a long bill is says little about each of them.
        for (artist, genres) in rows(format!(
            "SELECT ea.artist_id, coalesce(g.genres, r.genres) AS said FROM event e
                LEFT JOIN research r ON r.event_id = e.id AND r.state = 'done'
                LEFT JOIN event_genres g ON g.event_id = e.id
                JOIN event_artist ea ON ea.event_id = e.id
             WHERE e.visibility != 'private'
                    AND e.status != 'cancelled' AND e.schema_type != 'Festival' AND said != '' AND {these}
                AND (SELECT count(*) FROM event_artist x WHERE x.event_id = e.id) <= {FEW}
             UNION ALL
             SELECT pa.artist_id, p.genres FROM past_evening p
                JOIN past_act pa ON pa.evening_id = p.id
             WHERE p.genres != '' AND p.schema_type != 'Festival' AND {these}
                AND (SELECT count(*) FROM past_act x WHERE x.evening_id = p.id) <= {FEW}"
        ))
        .await?
        {
            all.entry(artist).or_default().evenings.push(genres);
        }
        Ok(all)
    }

    /// Artists to look up: whom somebody looks at, who is followed, then who plays soonest. An open question is
    /// looked at again when an event's page has told us more.
    pub async fn due_matches(&self, now: DateTime<Utc>) -> Result<Vec<i64>> {
        let sql = format!(
            "SELECT id FROM (
                SELECT a.id,
                    EXISTS (SELECT 1 FROM follow f WHERE f.target_type = 'artist'
                        AND f.target_id = CAST(a.id AS TEXT)) AS followed,
                    (SELECT min(e.start_date) {PLAYING} AND {MUSIC}) AS soon,
                    EXISTS (SELECT 1 {PLAYING} AND NOT {MUSIC}) AS other,
                    EXISTS (SELECT 1 FROM artist_profile p WHERE p.artist_id = a.id
                        AND p.state = 'waiting') AS wanted
                FROM artist a LEFT JOIN artist_match m ON m.artist_id = a.id
                WHERE m.artist_id IS NULL OR (m.next_at <= ?1 AND NOT (m.state = 'none' AND m.how = 'person'))
                    OR ((m.state = 'open' OR (m.state = 'none' AND m.how = 'model')) AND EXISTS (SELECT 1 FROM event_artist ea
                        JOIN research r ON r.event_id = ea.event_id
                        WHERE ea.artist_id = a.id AND r.state = 'done' AND r.changed_at > m.changed_at))
             ) WHERE soon IS NOT NULL OR ((followed OR wanted) AND NOT other)
             ORDER BY wanted DESC, followed DESC, soon IS NULL, soon, id LIMIT 50"
        );
        Ok(sqlx::query_scalar(&sql)
            .bind(now)
            .fetch_all(&self.db)
            .await?)
    }

    /// Links people entered or an event's page has, and the genres named there.
    pub async fn clues(&self, artist: i64) -> Result<Clues> {
        let mut clues = Clues::default();
        if let Some(a) = self.artist(artist).await? {
            clues.links.extend(a.url);
            clues.links.extend(a.links.lines().map(str::to_owned));
        }
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT r.links, r.genres FROM research r JOIN event_artist ea ON ea.event_id = r.event_id
             WHERE ea.artist_id = ? AND r.state = 'done'",
        )
        .bind(artist)
        .fetch_all(&self.db)
        .await?;
        for (links, genres) in rows {
            clues.links.extend(links.lines().map(str::to_owned));
            clues.genres.extend(genres.lines().map(str::to_owned));
        }
        Ok(clues)
    }

    pub async fn artist_match(&self, artist: i64) -> Result<Option<Match>> {
        Ok(
            sqlx::query_as("SELECT * FROM artist_match WHERE artist_id = ?")
                .bind(artist)
                .fetch_optional(&self.db)
                .await?,
        )
    }

    /// Everybody who plays here soon or is followed: (name, match).
    pub async fn matches(&self) -> Result<Vec<(String, Match)>> {
        #[derive(FromRow)]
        struct Named {
            name: String,
            #[sqlx(flatten)]
            m: Match,
        }
        let rows: Vec<Named> = sqlx::query_as(
            "SELECT a.name, m.* FROM artist_match m JOIN artist a ON a.id = m.artist_id
             ORDER BY a.name COLLATE NOCASE",
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().map(|r| (r.name, r.m)).collect())
    }

    /// Keeps a match. The website becomes the artist's if nobody has entered one, and goes
    /// again if the match turns out to be wrong.
    pub async fn save_match(&self, m: &Match) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query(
            "UPDATE artist SET url = NULL WHERE id = ?1
                AND url = (SELECT url FROM artist_match WHERE artist_id = ?1)",
        )
        .bind(m.artist_id)
        .execute(&mut *tx)
        .await?;
        // A search on the web may have found the same one (profiles.rs).
        sqlx::query(
            "UPDATE artist SET url = coalesce(url, (SELECT o.url FROM (SELECT 1 AS n, ?2 AS url
                UNION ALL SELECT 2, url FROM artist_profile WHERE artist_id = ?1 AND state = 'done') o
                WHERE o.url IS NOT NULL AND o.url NOT IN (SELECT url FROM artist_unlinked WHERE artist_id = ?1)
                ORDER BY n LIMIT 1))
             WHERE id = ?1",
        )
        .bind(m.artist_id)
        .bind(&m.url)
        .execute(&mut *tx)
        .await?;
        // The artist may be gone by now, which is no reason to complain.
        sqlx::query(
            "INSERT OR REPLACE INTO artist_match (artist_id, state, mbid, how, genres, url, links,
                options, refused, via, next_at, changed_at)
             SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12 FROM artist WHERE id = ?1",
        )
        .bind(m.artist_id)
        .bind(&m.state)
        .bind(&m.mbid)
        .bind(&m.how)
        .bind(&m.genres)
        .bind(&m.url)
        .bind(&m.links)
        .bind(&m.options)
        .bind(&m.refused)
        .bind(&m.via)
        .bind(m.next_at)
        .bind(m.changed_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Another instance knows who it is. We look it up unless we know it ourselves.
    pub async fn suggest_match(&self, name: &str, mbid: &str, via: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO artist_match (artist_id, state, mbid, how, via, next_at, changed_at)
             SELECT id, 'waiting', ?2, 'peer', ?3, ?4, ?4 FROM artist WHERE name = ?1 COLLATE NOCASE
             ON CONFLICT (artist_id) DO UPDATE SET state = 'waiting', mbid = excluded.mbid,
                how = 'peer', via = excluded.via, next_at = excluded.next_at
             WHERE (state = 'open' OR (state = 'none' AND how != 'person'))
                AND refused IS NOT excluded.mbid",
        )
        .bind(name)
        .bind(mbid)
        .bind(via)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }
}
