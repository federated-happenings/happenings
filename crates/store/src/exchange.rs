//! Changes instead of snapshots: reading a peer behind an index, telling an index what is new
//! (ADR 0017), and forgetting what nobody needs any more.

use crate::evenings::EVENT_DAYS;
use crate::{Artist, Peer, Result, Store};
use chrono::{DateTime, Duration, Utc};
use std::collections::HashMap;

impl Store {
    pub async fn set_cursor(&self, peer: i64, cursor: i64, area: &str) -> Result<()> {
        sqlx::query("UPDATE peer SET cursor = ?, area = ? WHERE id = ?")
            .bind(cursor)
            .bind(area)
            .bind(peer)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// A peer takes an event back. It stays if somebody else, or we, have read it too.
    pub async fn withdraw(&self, peer: &Peer, record: &str) -> Result<()> {
        let events: Vec<i64> = sqlx::query_scalar(
            "DELETE FROM observation WHERE source_uid = ? AND channel_id IN
                (SELECT id FROM channel WHERE kind = 'peer' AND url = ?) RETURNING event_id",
        )
        .bind(record)
        .bind(&peer.url)
        .fetch_all(&self.db)
        .await?;
        for event in events {
            sqlx::query(
                "DELETE FROM event_look WHERE event_id = ? AND channel_id IN
                    (SELECT id FROM channel WHERE kind = 'peer' AND url = ?)",
            )
            .bind(event)
            .bind(&peer.url)
            .execute(&self.db)
            .await?;
            self.answer_for_echoes(event).await?;
            sqlx::query(
                "DELETE FROM event WHERE id = ?1
                    AND NOT EXISTS (SELECT 1 FROM observation WHERE event_id = ?1)",
            )
            .bind(event)
            .execute(&self.db)
            .await?;
        }
        Ok(())
    }

    /// Takes a peer's look for an artist we know and have not dressed ourselves.
    pub async fn suggest_look(
        &self,
        artist: &str,
        url: Option<&str>,
        look: (&str, &str, &str),
    ) -> Result<()> {
        sqlx::query(
            "UPDATE artist SET url = coalesce(url, ?), paper = ?, ink = ?, face = ?
             WHERE name = ? AND paper IS NULL",
        )
        .bind(url)
        .bind(look.0)
        .bind(look.1)
        .bind(look.2)
        .bind(artist)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn dressed_artists(&self) -> Result<Vec<Artist>> {
        Ok(sqlx::query_as(
            "SELECT id, name, url, paper, ink, face, links FROM artist WHERE paper IS NOT NULL",
        )
        .fetch_all(&self.db)
        .await?)
    }

    /// Record ids an index has from us, with a digest of what they said.
    pub async fn published(&self, index: &str) -> Result<HashMap<String, String>> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT record_id, digest FROM published WHERE index_url = ?")
                .bind(index)
                .fetch_all(&self.db)
                .await?;
        Ok(rows.into_iter().collect())
    }

    /// Who has read an event: (kind of channel, its address, id at the source), ours first.
    pub async fn readers(&self, event: i64) -> Result<Vec<(String, String, Option<String>)>> {
        Ok(sqlx::query_as(
            "SELECT c.kind, c.url, o.source_uid FROM observation o
             JOIN channel c ON c.id = o.channel_id
             WHERE o.event_id = ? ORDER BY o.echo, CASE c.kind WHEN 'peer' THEN 2 WHEN 'tour' THEN 1 WHEN 'hand' THEN 1 ELSE 0 END, o.id",
        )
        .bind(event)
        .fetch_all(&self.db)
        .await?)
    }

    /// `None` for a record that is withdrawn.
    pub async fn set_published(
        &self,
        index: &str,
        records: &[(String, Option<String>)],
    ) -> Result<()> {
        let mut tx = self.db.begin().await?;
        for (id, digest) in records {
            match digest {
                Some(d) => sqlx::query(
                    "INSERT OR REPLACE INTO published (index_url, record_id, digest) VALUES (?, ?, ?)",
                )
                .bind(index)
                .bind(id)
                .bind(d),
                None => sqlx::query("DELETE FROM published WHERE index_url = ? AND record_id = ?")
                    .bind(index)
                    .bind(id),
            }
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Forgets events that ended three months ago, unless somebody went there, and artists
    /// without events, past evenings, followers, a look, or genres or a name given by hand. An instance knows its region, not the
    /// world. [`Store::retire`] comes first and keeps what the events said about genres.
    pub async fn tidy(&self, now: DateTime<Utc>) -> Result<()> {
        sqlx::query(
            "DELETE FROM event WHERE coalesce(end_date, start_date) < ?
                AND id NOT IN (SELECT event_id FROM feedback WHERE answer = 'yes'
                    UNION SELECT event_id FROM seen UNION SELECT event_id FROM purchase)",
        )
        .bind(now - Duration::days(EVENT_DAYS))
        .execute(&self.db)
        .await?;
        sqlx::query(
            "DELETE FROM artist WHERE paper IS NULL
                AND NOT EXISTS (SELECT 1 FROM artist_genres g WHERE g.artist_id = artist.id)
                AND NOT EXISTS (SELECT 1 FROM artist_alias l WHERE l.artist_id = artist.id)
                AND NOT EXISTS (SELECT 1 FROM event_artist ea WHERE ea.artist_id = artist.id)
                AND NOT EXISTS (SELECT 1 FROM past_act pa WHERE pa.artist_id = artist.id)
                AND NOT EXISTS (SELECT 1 FROM follow f WHERE f.target_type = 'artist'
                    AND f.target_id = CAST(artist.id AS TEXT))",
        )
        .execute(&self.db)
        .await?;
        self.tidy_places().await?;
        self.tidy_tours().await?;
        self.tidy_questions(now).await?;
        self.tidy_jobs(now).await?;
        self.tidy_accounts(now).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Venue;
    use happenings_core::{Answer, EventCandidate};

    fn event(uid: &str, who: &str, hours: i64) -> EventCandidate {
        EventCandidate {
            source_uid: Some(uid.into()),
            performers: vec![who.into()],
            ..EventCandidate::new(who, Utc::now() + Duration::hours(hours))
        }
    }

    async fn store() -> Store {
        let s = Store::in_memory().await.unwrap();
        let hof = Venue {
            id: "hof".into(),
            name: "Hof 12".into(),
            ..Venue::default()
        };
        s.save_venue(&hof).await.unwrap();
        s
    }

    #[tokio::test]
    async fn tidies_up_but_keeps_memories() {
        let s = store().await;
        let me = s.create_profile("Ich", true).await.unwrap().id;
        let c = s
            .add_channel("hof", "https://hof.example", "web", 72)
            .await
            .unwrap();
        for (uid, who, hours) in [("1", "A", -3000), ("2", "B", -3100), ("3", "C", 48)] {
            s.observe(c, "hof", &event(uid, who, hours)).await.unwrap();
        }
        s.answer(me, 1, Answer::Yes, "web").await.unwrap();
        s.tidy(Utc::now()).await.unwrap();
        for (id, stays) in [(1, true), (2, false), (3, true)] {
            assert_eq!(s.event(id).await.unwrap().is_some(), stays, "event {id}");
            assert_eq!(s.artist(id).await.unwrap().is_some(), stays, "artist {id}");
        }
    }

    #[tokio::test]
    async fn withdrawn_events_leave_unless_we_read_them_too() {
        let s = store().await;
        let p = s.add_peer("https://index.example/i/x").await.unwrap();
        let theirs = s.peer_channel("hof", &p).await.unwrap();
        let own = s
            .add_channel("hof", "https://hof.example", "web", 72)
            .await
            .unwrap();
        for (uid, who, hours) in [("event/1", "Chor", 48), ("event/2", "Markt", 90)] {
            s.observe(theirs, "hof", &event(uid, who, hours))
                .await
                .unwrap();
        }
        s.observe(own, "hof", &event("x", "Chor", 48))
            .await
            .unwrap();
        s.withdraw(&p, "event/1").await.unwrap();
        s.withdraw(&p, "event/2").await.unwrap();
        let left = s.upcoming(Utc::now()).await.unwrap();
        assert_eq!((left.len(), left[0].title.as_str()), (1, "Chor"));
    }
}
