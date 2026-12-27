//! What the pages of exhibitions offer for links to them: a few sentences and a picture
//! (ADR 0035). Never part of what other instances get.

use crate::{Result, Store};
use chrono::{DateTime, Utc};
use sqlx::FromRow;
use std::collections::HashMap;

/// What a page said this time.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub text: String,
    pub picture: Option<Picture>,
}

#[derive(Debug, Clone)]
pub struct Picture {
    pub jpeg: Vec<u8>,
    /// Its address on the website.
    pub from: String,
    pub width: u32,
    pub height: u32,
    /// The colour that leads in it, as #rrggbb.
    pub paper: String,
}

/// The same without the picture itself.
#[derive(Debug, Clone, FromRow)]
pub struct Preview {
    pub event_id: i64,
    pub url: String,
    pub text: String,
    /// Empty: there is no picture.
    pub picture_from: String,
    pub width: i64,
    pub height: i64,
    pub changed_at: DateTime<Utc>,
}

/// Is something the same at another exhibition of this house? Then it is about the house.
fn shared(column: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM preview q JOIN event f ON f.id = q.event_id
            WHERE q.event_id != p.event_id AND f.venue_id = e.venue_id
                AND f.title != e.title COLLATE NOCASE AND q.{column} = p.{column})"
    )
}

impl Store {
    /// The next exhibition whose page nobody has looked at lately. Invented and private ones
    /// have no page that is our business.
    pub async fn due_preview(&self, now: DateTime<Utc>) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT e.id FROM event e LEFT JOIN preview p ON p.event_id = e.id AND p.url = e.url
             WHERE e.schema_type = 'ExhibitionEvent' AND e.url IS NOT NULL
                AND coalesce(e.end_date, e.start_date) >= ?1
                AND e.status != 'cancelled' AND e.visibility != 'private'
                AND EXISTS (SELECT 1 FROM observation o WHERE o.event_id = e.id AND o.extractor != 'demo')
                AND (p.event_id IS NULL OR p.next_at <= ?1)
             ORDER BY p.event_id IS NOT NULL, e.start_date, e.id LIMIT 1",
        )
        .bind(now)
        .fetch_optional(&self.db)
        .await?)
    }

    /// `None`: the page could not be read this time. What is known of it stays.
    pub async fn save_preview(
        &self,
        event: i64,
        url: &str,
        found: Option<&Found>,
        next_at: DateTime<Utc>,
    ) -> Result<()> {
        if found.is_none() {
            let kept = sqlx::query("UPDATE preview SET next_at = ? WHERE event_id = ? AND url = ?")
                .bind(next_at)
                .bind(event)
                .bind(url)
                .execute(&self.db)
                .await?;
            if kept.rows_affected() > 0 {
                return Ok(());
            }
        }
        let picture = found.and_then(|f| f.picture.as_ref());
        // The event may be gone by now.
        sqlx::query(
            "INSERT OR REPLACE INTO preview (event_id, url, text, picture, picture_from, width, height, paper, next_at, changed_at)
             SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10 FROM event WHERE id = ?1",
        )
        .bind(event)
        .bind(url)
        .bind(found.map_or("", |f| f.text.as_str()))
        .bind(picture.map(|p| p.jpeg.as_slice()))
        .bind(picture.map_or("", |p| p.from.as_str()))
        .bind(picture.map_or(0, |p| p.width))
        .bind(picture.map_or(0, |p| p.height))
        .bind(picture.map_or("", |p| p.paper.as_str()))
        .bind(next_at)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// By event, or only the one of `event`. What a house shows for all its exhibitions alike
    /// is left out.
    pub async fn previews(&self, event: Option<i64>) -> Result<HashMap<i64, Preview>> {
        let sql = format!(
            "SELECT p.event_id, p.url, p.width, p.height, p.changed_at,
                CASE WHEN {} THEN '' ELSE p.text END AS text,
                CASE WHEN p.picture IS NULL OR {} THEN '' ELSE p.picture_from END AS picture_from
             FROM preview p JOIN event e ON e.id = p.event_id AND e.url = p.url
             WHERE ?1 IS NULL OR p.event_id = ?1",
            shared("text"),
            shared("picture_from"),
        );
        let all: Vec<Preview> = sqlx::query_as(&sql).bind(event).fetch_all(&self.db).await?;
        Ok(all.into_iter().map(|p| (p.event_id, p)).collect())
    }

    /// The colour that leads in the picture of each exhibition that has one of its own.
    pub(crate) async fn preview_papers(&self) -> Result<HashMap<i64, String>> {
        let sql = format!(
            "SELECT p.event_id, p.paper FROM preview p
             JOIN event e ON e.id = p.event_id AND e.url = p.url
             WHERE p.paper != '' AND NOT {}",
            shared("picture_from")
        );
        let all: Vec<(i64, String)> = sqlx::query_as(&sql).fetch_all(&self.db).await?;
        Ok(all.into_iter().collect())
    }

    pub async fn preview_picture(&self, event: i64) -> Result<Option<Vec<u8>>> {
        let found: Option<Option<Vec<u8>>> =
            sqlx::query_scalar("SELECT picture FROM preview WHERE event_id = ?")
                .bind(event)
                .fetch_optional(&self.db)
                .await?;
        Ok(found.flatten())
    }

    /// Somebody switched pictures off, or on again: then every page is asked once more.
    pub async fn forget_pictures(&self) -> Result<()> {
        sqlx::query(
            "UPDATE preview SET picture = NULL, picture_from = '', width = 0, height = 0, paper = '', next_at = ?",
        )
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }
}
