//! Recipes of single sources: proposed by a model, taken over by a person (ADR 0041).

use crate::{Channel, Result, Store};
use chrono::{DateTime, Utc};
use happenings_core::EventCandidate;
use sqlx::FromRow;

#[derive(Debug, Clone, Default, PartialEq, FromRow)]
pub struct ChannelRecipe {
    pub channel_id: i64,
    /// The recipe this source is read with.
    pub used: Option<String>,
    /// One that waits for a person.
    pub proposal: Option<String>,
    /// Empty, `again` (a new proposal is wanted), `open`, `refused` or `failed`.
    pub state: String,
    /// What the proposal found in its test run, as JSON.
    pub events: String,
    /// What was known before and it did not find, as JSON.
    pub missing: String,
    pub note: String,
    pub model: String,
}

impl ChannelRecipe {
    pub fn found(&self) -> Vec<EventCandidate> {
        serde_json::from_str(&self.events).unwrap_or_default()
    }

    pub fn lost(&self) -> Vec<String> {
        serde_json::from_str(&self.missing).unwrap_or_default()
    }
}

impl Store {
    pub async fn recipe(&self, channel: i64) -> Result<Option<ChannelRecipe>> {
        Ok(
            sqlx::query_as("SELECT * FROM channel_recipe WHERE channel_id = ?")
                .bind(channel)
                .fetch_optional(&self.db)
                .await?,
        )
    }

    /// Proposals that wait for a person.
    pub async fn open_recipes(&self) -> Result<Vec<ChannelRecipe>> {
        Ok(
            sqlx::query_as("SELECT * FROM channel_recipe WHERE state = 'open' ORDER BY changed_at")
                .fetch_all(&self.db)
                .await?,
        )
    }

    pub async fn save_recipe(&self, r: &ChannelRecipe) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO channel_recipe
                (channel_id, used, proposal, state, events, missing, note, model, changed_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(r.channel_id)
        .bind(&r.used)
        .bind(&r.proposal)
        .bind(&r.state)
        .bind(&r.events)
        .bind(&r.missing)
        .bind(&r.note)
        .bind(&r.model)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// The recipe finds nothing any more and a model had to help: a new one is wanted, once.
    pub async fn recipe_broke(&self, channel: i64) -> Result<()> {
        sqlx::query(
            "UPDATE channel_recipe SET state = 'again'
             WHERE channel_id = ? AND used IS NOT NULL AND state = ''",
        )
        .bind(channel)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// A source a model reads well, for which nobody has thought of a recipe yet, or where a person wants another. One event
    /// alone does not show what repeats on a page.
    pub async fn without_recipe(&self, now: DateTime<Utc>) -> Result<Option<Channel>> {
        Ok(sqlx::query_as(
            "SELECT c.* FROM channel c LEFT JOIN channel_recipe r ON r.channel_id = c.id
             WHERE c.kind = 'web' AND c.enabled AND c.pages IS NOT NULL
                AND c.last_error IS NULL AND c.quiet IS NULL AND NOT c.roams AND NOT c.pictures AND NOT c.unsorted
                AND (c.extractor = 'llm' AND r.channel_id IS NULL OR r.state = 'again')
                AND (SELECT count(*) FROM observation o JOIN event e ON e.id = o.event_id
                    WHERE o.channel_id = c.id AND NOT o.echo AND e.start_date > ?) >= 2
             ORDER BY r.state IS NULL, c.id LIMIT 1",
        )
        .bind(now)
        .fetch_optional(&self.db)
        .await?)
    }

    /// Upcoming events as this source told them.
    pub async fn told_by(&self, channel: i64, now: DateTime<Utc>) -> Result<Vec<EventCandidate>> {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT o.extract_json FROM observation o JOIN event e ON e.id = o.event_id
             WHERE o.channel_id = ? AND NOT o.echo AND e.start_date > ? ORDER BY e.start_date, e.id",
        )
        .bind(channel)
        .bind(now)
        .fetch_all(&self.db)
        .await?;
        rows.iter().map(|j| Ok(serde_json::from_str(j)?)).collect()
    }
}
