//! What the model decided in the place of a person (ADR 0065).

use crate::{Result, Store};
use chrono::{DateTime, Utc};
use sqlx::FromRow;

#[derive(Debug, Clone, Default, PartialEq, FromRow)]
pub struct Verdict {
    pub id: i64,
    /// `double`, `house`, `artist`, `profile`, `recipe` or `link`.
    pub kind: String,
    /// The event, artist or channel.
    pub about: i64,
    /// The second event of a pair, or 0.
    pub other: i64,
    /// `waiting` (asked again later), `done`, `unsure` (a person has to say) or `undone` (a
    /// person wants to say it).
    pub state: String,
    pub answer: String,
    pub reason: String,
    /// The words that prove it.
    pub quote: String,
    /// How it was, to undo it.
    pub before: String,
    pub model: String,
    pub tries: i64,
    pub next_at: DateTime<Utc>,
    pub changed_at: DateTime<Utc>,
}

/// An event where an artist appears, as far as it helps to tell namesakes apart.
#[derive(Debug, Clone, FromRow)]
pub struct Told {
    pub title: String,
    pub schema_type: String,
    pub venue: String,
    pub city: String,
    pub description: String,
    /// What its own page says.
    pub page: String,
    pub genres: String,
    /// Who else plays there.
    pub others: String,
}

impl Store {
    pub async fn verdict(&self, kind: &str, about: i64, other: i64) -> Result<Option<Verdict>> {
        Ok(
            sqlx::query_as("SELECT * FROM verdict WHERE kind = ? AND about = ? AND other = ?")
                .bind(kind)
                .bind(about)
                .bind(other)
                .fetch_optional(&self.db)
                .await?,
        )
    }

    pub async fn verdict_by_id(&self, id: i64) -> Result<Option<Verdict>> {
        Ok(sqlx::query_as("SELECT * FROM verdict WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.db)
            .await?)
    }

    /// What was decided, the latest first.
    pub async fn decided(&self, most: i64) -> Result<Vec<Verdict>> {
        Ok(sqlx::query_as(
            "SELECT * FROM verdict WHERE state = 'done' ORDER BY changed_at DESC, id DESC LIMIT ?",
        )
        .bind(most)
        .fetch_all(&self.db)
        .await?)
    }

    /// There is one for each question.
    pub async fn save_verdict(&self, v: &Verdict) -> Result<()> {
        sqlx::query(
            "INSERT INTO verdict (kind, about, other, state, answer, reason, quote, before, model,
                tries, next_at, changed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT (kind, about, other) DO UPDATE SET state = ?4, answer = ?5, reason = ?6,
                quote = ?7, before = ?8, model = ?9, tries = ?10, next_at = ?11, changed_at = ?12",
        )
        .bind(&v.kind)
        .bind(v.about)
        .bind(v.other)
        .bind(&v.state)
        .bind(&v.answer)
        .bind(&v.reason)
        .bind(&v.quote)
        .bind(&v.before)
        .bind(&v.model)
        .bind(v.tries)
        .bind(v.next_at)
        .bind(v.changed_at)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// A person has said it, so nobody needs to know what the model thought.
    pub async fn forget_verdict(&self, kind: &str, about: i64, other: i64) -> Result<()> {
        sqlx::query("DELETE FROM verdict WHERE kind = ? AND about = ? AND other = ?")
            .bind(kind)
            .bind(about)
            .bind(other)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// The source an event got when another one went into it.
    pub async fn came_with(&self, event: i64, gone: i64) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM observation WHERE event_id = ? AND was = ? ORDER BY id LIMIT 1",
        )
        .bind(event)
        .bind(gone)
        .fetch_optional(&self.db)
        .await?)
    }

    /// Public events with this artist, the latest first.
    pub async fn told_of(&self, artist: i64) -> Result<Vec<Told>> {
        Ok(sqlx::query_as(
            "SELECT e.title, e.schema_type, v.name AS venue, v.city,
                coalesce(e.description, '') AS description, coalesce(r.description, '') AS page,
                coalesce(r.genres, '') AS genres,
                coalesce((SELECT group_concat(name, ', ') FROM (SELECT a.name FROM event_artist x
                    JOIN artist a ON a.id = x.artist_id
                    WHERE x.event_id = e.id AND x.artist_id != ?1 LIMIT 12)), '') AS others
             FROM event e JOIN event_artist ea ON ea.event_id = e.id JOIN venue v ON v.id = e.venue_id
                LEFT JOIN research r ON r.event_id = e.id AND r.state = 'done'
             WHERE ea.artist_id = ?1 AND e.visibility != 'private'
             ORDER BY e.start_date DESC LIMIT 5",
        )
        .bind(artist)
        .fetch_all(&self.db)
        .await?)
    }

    /// The event is in no house again: nobody knows which one.
    pub async fn take_out(&self, event: i64) -> Result<()> {
        sqlx::query(
            "UPDATE event SET sequence = sequence + 1, updated_at = ?1, house_at = ?1,
                house_from = '', houses = '',
                venue_id = coalesce((SELECT part_of FROM venue WHERE id = event.venue_id), venue_id)
             WHERE id = ?2 AND house_from != 'person'",
        )
        .bind(Utc::now())
        .bind(event)
        .execute(&self.db)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use happenings_core::EventCandidate;

    #[tokio::test]
    async fn there_is_one_for_each_question_and_it_goes_with_the_event() {
        let store = Store::in_memory().await.unwrap();
        let hall = crate::Venue {
            id: "halle".into(),
            name: "Halle".into(),
            ..Default::default()
        };
        store.save_venue(&hall).await.unwrap();
        let channel = store.add_channel("halle", "https://halle.example/", "web", 72);
        let channel = channel.await.unwrap();
        let c = EventCandidate::new("Quiz", Utc::now() + chrono::Duration::days(2));
        store.observe(channel, "halle", &c).await.unwrap();
        let event = store.upcoming(Utc::now()).await.unwrap()[0].id;
        let mut v = Verdict {
            kind: "house".into(),
            about: event,
            state: "waiting".into(),
            ..Verdict::default()
        };
        store.save_verdict(&v).await.unwrap();
        assert!(store.decided(9).await.unwrap().is_empty());
        v.state = "done".into();
        store.save_verdict(&v).await.unwrap();
        assert_eq!(store.decided(9).await.unwrap().len(), 1);
        store.delete_venue("halle").await.unwrap();
        assert!(store.verdict("house", event, 0).await.unwrap().is_none());
    }

    /// Migration 0052, run once more on what an older version left behind.
    #[tokio::test]
    async fn what_was_thrown_out_without_a_proof_is_asked_again() {
        let store = Store::in_memory().await.unwrap();
        let now = Utc::now();
        for name in ["Offen", "Niemand", "Profil"] {
            sqlx::query("INSERT INTO artist (name) VALUES (?)")
                .bind(name)
                .execute(&store.db)
                .await
                .unwrap();
        }
        let found = crate::Match {
            state: "open".into(),
            options: r#"[{"mbid":"a","name":"Offen","about":"Oslo"}]"#.into(),
            next_at: now,
            changed_at: now,
            ..Default::default()
        };
        let page = crate::ArtistProfile {
            artist_id: 3,
            state: "open".into(),
            what: "Malerin".into(),
            about: "Lebt in \"Oslo\".\nMalt.".into(),
            next_at: now,
            changed_at: now,
            ..Default::default()
        };
        let verdict = |kind: &str, about: i64, reason: &str, before: String| Verdict {
            kind: kind.into(),
            about,
            state: "done".into(),
            reason: reason.into(),
            before,
            ..Verdict::default()
        };
        let lost = "Es fehlt ein Beleg.";
        for (artist_id, reason) in [(1, lost), (2, "Andere Stadt.")] {
            let m = crate::Match {
                artist_id,
                ..found.clone()
            };
            let none = crate::Match {
                state: "none".into(),
                how: "model".into(),
                options: String::new(),
                ..m.clone()
            };
            store.save_match(&none).await.unwrap();
            let before = serde_json::to_string(&m).unwrap();
            let v = verdict("artist", artist_id, reason, before);
            store.save_verdict(&v).await.unwrap();
        }
        let none = crate::ArtistProfile {
            artist_id: 3,
            state: "none".into(),
            how: "model".into(),
            next_at: now,
            changed_at: now,
            ..Default::default()
        };
        store.save_profile(&none).await.unwrap();
        let v = verdict("profile", 3, lost, serde_json::to_string(&page).unwrap());
        store.save_verdict(&v).await.unwrap();

        let sql = include_str!("../migrations/0052_ask_again.sql");
        sqlx::raw_sql(sql).execute(&store.db).await.unwrap();

        let m = store.artist_match(1).await.unwrap().unwrap();
        assert_eq!((&*m.state, &*m.how, m.choices().len()), ("open", "", 1));
        assert!(store.verdict("artist", 1, 0).await.unwrap().is_none());
        assert_eq!(store.artist_match(2).await.unwrap().unwrap().state, "none");
        assert!(store.verdict("artist", 2, 0).await.unwrap().is_some());
        assert_eq!(store.artist_profile(3).await.unwrap().unwrap(), page);
        assert!(store.verdict("profile", 3, 0).await.unwrap().is_none());
    }
}
