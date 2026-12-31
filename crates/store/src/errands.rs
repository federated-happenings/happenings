//! Jobs for an agent system, and what came of them (ADR 0071).

use crate::{Result, Store};
use chrono::{DateTime, Utc};
use sqlx::FromRow;
use std::collections::HashMap;

#[derive(Debug, Clone, Default, PartialEq, FromRow)]
pub struct Errand {
    pub id: i64,
    pub channel_id: i64,
    pub agent: String,
    /// Its number at the agent. Empty: it has not arrived there yet.
    pub run: String,
    /// `running`, `asked` (a person has to say whether it is right), `done`, `failed`,
    /// `refused` or `undone`.
    pub state: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    /// What was wrong with the first answer, once it was told so.
    pub retort: String,
    pub found: i64,
    /// A calendar we can read ourselves from now on.
    pub feed: Option<String>,
    /// We found it on the pages ourselves.
    pub proven: bool,
    pub note: String,
    pub model: String,
    /// The events, while a person is asked.
    pub answer: String,
}

/// How a source stands with the agent.
#[derive(Debug, Clone, Default, PartialEq, FromRow)]
pub struct Standing {
    pub channel_id: i64,
    /// A person asked for it.
    pub wanted: bool,
    /// A person said that what the agent brings from here is right.
    pub believed: bool,
    /// Not again until a person says so.
    pub paused: bool,
    /// Failures in a row.
    pub tries: i64,
    pub next_at: DateTime<Utc>,
    pub note: String,
}

/// How well it went lately.
#[derive(Debug, Clone, Copy, Default, PartialEq, FromRow)]
pub struct Record {
    pub all: i64,
    pub good: i64,
    /// Seconds one took.
    pub took: i64,
}

impl Store {
    /// A new one, before the agent knows of it.
    pub async fn begin_errand(&self, channel: i64, agent: &str) -> Result<Errand> {
        Ok(sqlx::query_as(
            "INSERT INTO errand (channel_id, agent, state, started_at)
             VALUES (?, ?, 'running', ?) RETURNING *",
        )
        .bind(channel)
        .bind(agent)
        .bind(Utc::now())
        .fetch_one(&self.db)
        .await?)
    }

    pub async fn errand(&self, id: i64) -> Result<Option<Errand>> {
        Ok(sqlx::query_as("SELECT * FROM errand WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.db)
            .await?)
    }

    /// Those in this state, the oldest first.
    pub async fn errands(&self, state: &str) -> Result<Vec<Errand>> {
        Ok(
            sqlx::query_as("SELECT * FROM errand WHERE state = ? ORDER BY id")
                .bind(state)
                .fetch_all(&self.db)
                .await?,
        )
    }

    /// The last one of each source, if it brought something, the latest first. Older ones are
    /// part of it: the agent always tells the whole programme.
    pub async fn errands_done(&self, most: i64) -> Result<Vec<Errand>> {
        Ok(sqlx::query_as(
            "SELECT * FROM errand e WHERE state = 'done' AND id =
                (SELECT max(id) FROM errand WHERE channel_id = e.channel_id AND state = 'done')
             ORDER BY id DESC LIMIT ?",
        )
        .bind(most)
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn errands_since(&self, since: DateTime<Utc>) -> Result<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM errand WHERE started_at >= ?")
                .bind(since)
                .fetch_one(&self.db)
                .await?,
        )
    }

    pub async fn errand_record(&self, since: DateTime<Utc>) -> Result<Record> {
        Ok(sqlx::query_as(
            "SELECT count(*) AS \"all\", coalesce(sum(state IN ('done', 'asked')), 0) AS good,
                coalesce(CAST(avg((julianday(ended_at) - julianday(started_at)) * 86400)
                    AS INTEGER), 0) AS took
             FROM errand WHERE started_at >= ? AND state <> 'running'",
        )
        .bind(since)
        .fetch_one(&self.db)
        .await?)
    }

    /// Everything about it but its source and when it began.
    pub async fn save_errand(&self, e: &Errand) -> Result<()> {
        sqlx::query(
            "UPDATE errand SET run = ?, state = ?, ended_at = ?, retort = ?, found = ?, feed = ?,
                proven = ?, note = ?, model = ?, answer = ? WHERE id = ?",
        )
        .bind(&e.run)
        .bind(&e.state)
        .bind(e.ended_at)
        .bind(&e.retort)
        .bind(e.found)
        .bind(&e.feed)
        .bind(e.proven)
        .bind(&e.note)
        .bind(&e.model)
        .bind(&e.answer)
        .bind(e.id)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// As if it had never been given.
    pub async fn forget_errand(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM errand WHERE id = ?")
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// By source. Whoever is not in it stands as new.
    pub async fn standings(&self) -> Result<HashMap<i64, Standing>> {
        let all: Vec<Standing> = sqlx::query_as("SELECT * FROM errand_standing")
            .fetch_all(&self.db)
            .await?;
        Ok(all.into_iter().map(|s| (s.channel_id, s)).collect())
    }

    pub async fn standing(&self, channel: i64) -> Result<Standing> {
        let known = sqlx::query_as("SELECT * FROM errand_standing WHERE channel_id = ?")
            .bind(channel)
            .fetch_optional(&self.db)
            .await?;
        Ok(known.unwrap_or(Standing {
            channel_id: channel,
            ..Standing::default()
        }))
    }

    pub async fn save_standing(&self, s: &Standing) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO errand_standing
                (channel_id, wanted, believed, paused, tries, next_at, note)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(s.channel_id)
        .bind(s.wanted)
        .bind(s.believed)
        .bind(s.paused)
        .bind(s.tries)
        .bind(s.next_at)
        .bind(&s.note)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Whoever waits for another try has it now.
    pub async fn hurry_errands(&self) -> Result<()> {
        sqlx::query("UPDATE errand_standing SET next_at = ? WHERE NOT paused")
            .bind(Utc::now())
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Takes back what an errand brought. Events nobody else told of go, the others are as those
    /// others say. A calendar it found is forgotten, with all that was read from it.
    pub async fn undo_errand(&self, e: &Errand) -> Result<()> {
        let events: Vec<i64> = sqlx::query_scalar(
            "SELECT DISTINCT event_id FROM observation
             WHERE channel_id = ? AND observed_at >= ? AND (extractor = 'agent' OR ?)",
        )
        .bind(e.channel_id)
        .bind(e.ended_at)
        .bind(e.feed.is_some())
        .fetch_all(&self.db)
        .await?;
        for event in events {
            let before = self.any_event(event).await?;
            for table in ["observation", "event_look"] {
                sqlx::query(&format!(
                    "DELETE FROM {table} WHERE event_id = ? AND channel_id = ?"
                ))
                .bind(event)
                .bind(e.channel_id)
                .execute(&self.db)
                .await?;
            }
            let gone = sqlx::query(
                "DELETE FROM event WHERE id = ?1
                    AND NOT EXISTS (SELECT 1 FROM observation WHERE event_id = ?1)",
            )
            .bind(event)
            .execute(&self.db)
            .await?;
            if let Some(before) = before.filter(|_| gone.rows_affected() == 0) {
                self.answer_for_echoes(event).await?;
                self.refill(&before, None).await?;
            }
        }
        sqlx::query(
            "UPDATE channel SET raw_hash = NULL,
                feed_url = CASE WHEN feed_url = ?2 THEN NULL ELSE feed_url END WHERE id = ?1",
        )
        .bind(e.channel_id)
        .bind(&e.feed)
        .execute(&self.db)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Venue;
    use chrono::Duration;
    use happenings_core::EventCandidate;

    #[tokio::test]
    async fn undoing_leaves_what_others_told() {
        let s = Store::in_memory().await.unwrap();
        let hof = Venue {
            id: "hof".into(),
            name: "Hof 12".into(),
            ..Venue::default()
        };
        s.save_venue(&hof).await.unwrap();
        let mut ids = Vec::new();
        for url in ["https://hof.example", "https://stadt.example"] {
            ids.push(s.add_channel("hof", url, "web", 72).await.unwrap());
        }
        let event = |title: &str, price: &str, by: &str| {
            let start = Utc::now() + Duration::days(3);
            let mut e = EventCandidate::new(title, start);
            e.price = Some(price.into());
            e.provenance.extractor = by.into();
            e
        };
        for (channel, e) in [
            (ids[0], event("Lesekreis", "frei", "llm")),
            (ids[1], event("Chor", "5 €", "ical")),
        ] {
            s.observe(channel, "hof", &e).await.unwrap();
        }
        let mut errand = s.begin_errand(ids[0], "Hermes").await.unwrap();
        errand.ended_at = Some(Utc::now());
        for title in ["Chor", "Markt"] {
            let e = event(title, "9 €", "agent");
            s.observe(ids[0], "hof", &e).await.unwrap();
        }
        assert_eq!(s.upcoming(Utc::now()).await.unwrap().len(), 3);
        s.undo_errand(&errand).await.unwrap();
        let left = s.upcoming(Utc::now()).await.unwrap();
        let mut left: Vec<_> = left
            .iter()
            .map(|e| (&*e.title, e.price.as_deref()))
            .collect();
        left.sort();
        assert_eq!(left, [("Chor", Some("5 €")), ("Lesekreis", Some("frei"))]);
    }
}
