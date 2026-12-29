//! What people say about genres (ADR 0055): the last word on events and artists, and what a
//! venue is not.

use crate::{Result, Store};
use chrono::Utc;
use std::collections::HashMap;

impl Store {
    /// Of all events somebody corrected, one genre per line.
    pub async fn event_genres(&self) -> Result<HashMap<i64, String>> {
        let rows: Vec<(i64, String)> = sqlx::query_as("SELECT event_id, genres FROM event_genres")
            .fetch_all(&self.db)
            .await?;
        Ok(rows.into_iter().collect())
    }

    /// `None`: nobody has said anything, or it is taken back.
    pub async fn set_event_genres(&self, event: i64, genres: Option<&[String]>) -> Result<()> {
        self.set_genres("event", event, genres).await
    }

    pub async fn set_artist_genres(&self, artist: i64, genres: Option<&[String]>) -> Result<()> {
        self.set_genres("artist", artist, genres).await
    }

    /// `of` is one of ours, never something typed.
    async fn set_genres(&self, of: &str, id: i64, genres: Option<&[String]>) -> Result<()> {
        let Some(genres) = genres else {
            sqlx::query(&format!("DELETE FROM {of}_genres WHERE {of}_id = ?"))
                .bind(id)
                .execute(&self.db)
                .await?;
            return Ok(());
        };
        sqlx::query(&format!(
            "INSERT INTO {of}_genres ({of}_id, genres, changed_at) VALUES (?, ?, ?)
             ON CONFLICT ({of}_id) DO UPDATE SET genres = excluded.genres,
                changed_at = excluded.changed_at"
        ))
        .bind(id)
        .bind(genres.join("\n"))
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Genres that do not count for a venue, by venue.
    pub async fn unfit_genres(&self) -> Result<HashMap<String, Vec<String>>> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT venue_id, genre FROM venue_not_genre ORDER BY genre")
                .fetch_all(&self.db)
                .await?;
        let mut all: HashMap<String, Vec<String>> = HashMap::new();
        for (venue, genre) in rows {
            all.entry(venue).or_default().push(genre);
        }
        Ok(all)
    }

    pub async fn set_unfit_genre(&self, venue: &str, genre: &str, unfit: bool) -> Result<()> {
        let sql = match unfit {
            true => {
                "INSERT INTO venue_not_genre (venue_id, genre) VALUES (?, ?) ON CONFLICT DO NOTHING"
            }
            false => "DELETE FROM venue_not_genre WHERE venue_id = ? AND genre = ?",
        };
        sqlx::query(sql)
            .bind(venue)
            .bind(genre)
            .execute(&self.db)
            .await?;
        Ok(())
    }
}
