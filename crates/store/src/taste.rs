//! Whom people listen to, from music services they named.

use crate::{Result, Store};
use chrono::{DateTime, Utc};
use sqlx::FromRow;
use std::collections::HashMap;

/// An account at a music service.
#[derive(Debug, Clone, FromRow)]
pub struct TasteSource {
    pub profile_id: i64,
    pub plugin: String,
    pub account: String,
    pub read_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Heard {
    /// 0 is whom they hear most.
    pub place: i64,
    pub name: String,
    pub mbid: Option<String>,
    pub listens: i64,
}

const SOURCE: &str = "SELECT profile_id, plugin, account, read_at, error FROM taste_source";

impl Store {
    /// An empty account forgets everything that came from there.
    pub async fn set_taste_source(&self, profile: i64, plugin: &str, account: &str) -> Result<()> {
        sqlx::query("DELETE FROM taste_source WHERE profile_id = ? AND plugin = ?")
            .bind(profile)
            .bind(plugin)
            .execute(&self.db)
            .await?;
        if account.is_empty() {
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO taste_source (profile_id, plugin, account, next_at) VALUES (?, ?, ?, ?)",
        )
        .bind(profile)
        .bind(plugin)
        .bind(account)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn taste_source(&self, profile: i64, plugin: &str) -> Result<Option<TasteSource>> {
        let sql = format!("{SOURCE} WHERE profile_id = ? AND plugin = ?");
        let row = sqlx::query_as(&sql).bind(profile).bind(plugin);
        Ok(row.fetch_optional(&self.db).await?)
    }

    pub async fn due_taste_sources(&self, now: DateTime<Utc>) -> Result<Vec<TasteSource>> {
        let sql = format!("{SOURCE} WHERE next_at <= ? ORDER BY next_at");
        Ok(sqlx::query_as(&sql).bind(now).fetch_all(&self.db).await?)
    }

    /// What a service answered. After a failure what we knew before stays. Nothing happens if
    /// the account was changed or removed meanwhile.
    pub async fn save_taste(
        &self,
        source: &TasteSource,
        answer: std::result::Result<&[Heard], &str>,
        next_at: DateTime<Utc>,
    ) -> Result<()> {
        let mut tx = self.db.begin().await?;
        let known = sqlx::query(
            "UPDATE taste_source SET next_at = ?1, error = ?2,
                read_at = CASE WHEN ?2 IS NULL THEN ?3 ELSE read_at END
             WHERE profile_id = ?4 AND plugin = ?5 AND account = ?6",
        )
        .bind(next_at)
        .bind(answer.err())
        .bind(Utc::now())
        .bind(source.profile_id)
        .bind(&source.plugin)
        .bind(&source.account)
        .execute(&mut *tx)
        .await?;
        if let (1.., Ok(all)) = (known.rows_affected(), answer) {
            sqlx::query("DELETE FROM taste WHERE profile_id = ? AND plugin = ?")
                .bind(source.profile_id)
                .bind(&source.plugin)
                .execute(&mut *tx)
                .await?;
            for h in all {
                sqlx::query(
                    "INSERT INTO taste (profile_id, plugin, place, name, mbid, listens)
                     VALUES (?, ?, ?, ?, ?, ?)",
                )
                .bind(source.profile_id)
                .bind(&source.plugin)
                .bind(h.place)
                .bind(&h.name)
                .bind(&h.mbid)
                .bind(h.listens)
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// Whom this person hears, the most heard first, from all services.
    pub async fn heard(&self, profile: i64) -> Result<Vec<Heard>> {
        Ok(sqlx::query_as(
            "SELECT place, name, mbid, listens FROM taste WHERE profile_id = ? ORDER BY place",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?)
    }

    /// Those they hear most, as one service says.
    pub async fn heard_at(&self, profile: i64, plugin: &str, most: i64) -> Result<Vec<String>> {
        let sql =
            "SELECT name FROM taste WHERE profile_id = ? AND plugin = ? ORDER BY place LIMIT ?";
        let names = sqlx::query_scalar(sql).bind(profile).bind(plugin);
        Ok(names.bind(most).fetch_all(&self.db).await?)
    }

    /// Which entry at MusicBrainz our artists are.
    pub async fn artist_mbids(&self) -> Result<HashMap<i64, String>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT artist_id, mbid FROM artist_match WHERE state = 'done' AND mbid IS NOT NULL",
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().collect())
    }
}
