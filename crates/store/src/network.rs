//! Other instances: whom we follow, what we give them, where their venues are ours.

use crate::{Result, Store, Venue};
use chrono::{DateTime, Duration, Utc};
use happenings_core::geo;
use happenings_core::EventCandidate;
use sqlx::FromRow;

/// Channels that carry what a peer has read.
pub const PEER: &str = "peer";

#[derive(Debug, Clone, FromRow)]
pub struct Peer {
    pub id: i64,
    pub url: String,
    pub name: String,
    /// `None` until the first contact.
    pub key: Option<String>,
    pub etag: Option<String>,
    /// How far we have read behind an index, and for which area.
    pub cursor: i64,
    pub area: String,
    pub last_run: Option<DateTime<Utc>>,
    pub last_success: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

/// An event as we read it ourselves, ready to be shared.
#[derive(Debug, Clone)]
pub struct Shared {
    pub event_id: i64,
    pub venue_id: String,
    pub observed_at: DateTime<Utc>,
    pub candidate: EventCandidate,
}

impl Store {
    pub async fn instance(&self, key: &str) -> Result<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT value FROM instance WHERE key = ?")
                .bind(key)
                .fetch_optional(&self.db)
                .await?,
        )
    }

    pub async fn set_instance(&self, key: &str, value: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO instance (key, value) VALUES (?, ?)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Only if there is nothing yet, so two at once agree on one.
    pub async fn keep_instance(&self, key: &str, value: &str) -> Result<()> {
        sqlx::query("INSERT INTO instance (key, value) VALUES (?, ?) ON CONFLICT DO NOTHING")
            .bind(key)
            .bind(value)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Puts a new random secret under a key.
    pub async fn draw_secret(&self, key: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO instance (key, value) VALUES (?, lower(hex(randomblob(24))))
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Seed of the instance's key, drawn on first use. It never leaves the database.
    pub async fn seed(&self) -> Result<String> {
        sqlx::query(
            "INSERT INTO instance (key, value) VALUES ('seed', lower(hex(randomblob(32))))
             ON CONFLICT DO NOTHING",
        )
        .execute(&self.db)
        .await?;
        Ok(self.instance("seed").await?.unwrap_or_default())
    }

    pub async fn peers(&self) -> Result<Vec<Peer>> {
        Ok(sqlx::query_as(
            "SELECT id, url, name, key, etag, cursor, area, last_run, last_success, last_error FROM peer ORDER BY id",
        )
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn add_peer(&self, url: &str) -> Result<Peer> {
        sqlx::query("INSERT INTO peer (url, added_at) VALUES (?, ?) ON CONFLICT DO NOTHING")
            .bind(url)
            .bind(Utc::now())
            .execute(&self.db)
            .await?;
        Ok(sqlx::query_as(
            "SELECT id, url, name, key, etag, cursor, area, last_run, last_success, last_error FROM peer WHERE url = ?",
        )
        .bind(url)
        .fetch_one(&self.db)
        .await?)
    }

    /// Remembers name and key. The key is only set once.
    pub async fn meet_peer(&self, id: i64, name: &str, key: &str) -> Result<()> {
        sqlx::query("UPDATE peer SET name = ?, key = coalesce(key, ?) WHERE id = ?")
            .bind(name)
            .bind(key)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn finish_sync(&self, id: i64, result: Result<Option<&str>, &str>) -> Result<()> {
        let now = Utc::now();
        match result {
            Ok(etag) => sqlx::query(
                "UPDATE peer SET last_run = ?, last_success = ?, last_error = NULL, etag = ? WHERE id = ?",
            )
            .bind(now)
            .bind(now)
            .bind(etag)
            .bind(id),
            Err(message) => {
                sqlx::query("UPDATE peer SET last_run = ?, last_error = ?, etag = NULL WHERE id = ?")
                    .bind(now)
                    .bind(message)
                    .bind(id)
            }
        }
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Stops following and forgets everything only this peer told us.
    pub async fn remove_peer(&self, id: i64) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query(
            "DELETE FROM channel WHERE kind = 'peer' AND url = (SELECT url FROM peer WHERE id = ?)",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM event WHERE id NOT IN (SELECT event_id FROM observation)")
            .execute(&mut *tx)
            .await?;
        const LEFT_OVER: &str = "SELECT venue_id FROM peer_venue pv WHERE peer_id = ? AND created = 1
            AND venue_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM channel c WHERE c.venue_id = pv.venue_id)";
        sqlx::query(&format!(
            "DELETE FROM follow WHERE target_type = 'venue' AND target_id IN ({LEFT_OVER})"
        ))
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(&format!("DELETE FROM venue WHERE id IN ({LEFT_OVER})"))
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM peer WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Our own readings of upcoming events, from channels that share. Never what peers told us:
    /// everybody speaks for themselves.
    pub async fn shared_events(&self, now: DateTime<Utc>) -> Result<Vec<Shared>> {
        let rows: Vec<(i64, String, DateTime<Utc>, String)> = sqlx::query_as(
            "SELECT e.id, e.venue_id, o.observed_at, o.extract_json
             FROM observation o JOIN channel c ON c.id = o.channel_id JOIN event e ON e.id = o.event_id
             WHERE c.kind != 'peer' AND c.share = 1 AND e.visibility = 'public'
                AND json_extract(o.extract_json, '$.visibility') = 'public'
                AND (e.start_date >= ? OR e.end_date >= ?)
             ORDER BY e.id, o.echo, o.id",
        )
        .bind(now - Duration::hours(24))
        .bind(now)
        .fetch_all(&self.db)
        .await?;
        let mut out: Vec<Shared> = Vec::new();
        for (event_id, venue_id, observed_at, json) in rows {
            // Two own sources for one event: the first one leads.
            if out.last().is_some_and(|s| s.event_id == event_id) {
                continue;
            }
            out.push(Shared {
                event_id,
                venue_id,
                observed_at,
                candidate: serde_json::from_str(&json)?,
            });
        }
        Ok(out)
    }

    /// Finds the venue a peer means, or adds it. `None`: it was removed here.
    /// `sources` are the addresses the peer reads for it: the surest sign of the same venue.
    pub async fn place(
        &self,
        peer: i64,
        remote: &str,
        theirs: &Venue,
        sources: &[&str],
    ) -> Result<Option<String>> {
        if let Some(venue) = self.placed(peer, remote).await? {
            return Ok(venue);
        }
        let own = self.channels().await?;
        let ours = self.venues().await?;
        let found = own
            .iter()
            .find(|c| c.is_own() && sources.contains(&c.url.as_str()))
            .map(|c| c.venue_id.clone())
            .or_else(|| {
                ours.iter()
                    .find(|v| v.is_same_as(theirs) || same_place(v, theirs))
                    .map(|v| v.id.clone())
            });
        let created = found.is_none();
        let id = match found {
            Some(id) => id,
            None => {
                let mut id = theirs.id.clone();
                let mut n = 2;
                while ours.iter().any(|v| v.id == id) {
                    id = format!("{}-{n}", theirs.id);
                    n += 1;
                }
                self.save_venue(&Venue {
                    id: id.clone(),
                    ..theirs.clone()
                })
                .await?;
                id
            }
        };
        sqlx::query(
            "INSERT INTO peer_venue (peer_id, remote_id, venue_id, created) VALUES (?, ?, ?, ?)",
        )
        .bind(peer)
        .bind(remote)
        .bind(&id)
        .bind(created)
        .execute(&self.db)
        .await?;
        Ok(Some(id))
    }

    /// The channel that carries a peer's readings of one venue. Never shared further.
    pub async fn peer_channel(&self, venue: &str, peer: &Peer) -> Result<i64> {
        let id = self.add_channel(venue, &peer.url, PEER, 24).await?;
        self.set_share(id, false).await?;
        Ok(id)
    }

    /// The venue meant by a peer's record, if it was placed before.
    pub async fn placed(&self, peer: i64, remote: &str) -> Result<Option<Option<String>>> {
        Ok(sqlx::query_scalar(
            "SELECT venue_id FROM peer_venue WHERE peer_id = ? AND remote_id = ?",
        )
        .bind(peer)
        .bind(remote)
        .fetch_optional(&self.db)
        .await?)
    }

    /// `whole`: this is everything the peer has read. Otherwise it adds to what we know.
    pub async fn set_peer_sources(
        &self,
        peer: i64,
        all: &[(String, DateTime<Utc>)],
        whole: bool,
    ) -> Result<()> {
        let mut tx = self.db.begin().await?;
        if whole {
            sqlx::query("DELETE FROM peer_source WHERE peer_id = ?")
                .bind(peer)
                .execute(&mut *tx)
                .await?;
        }
        for (url, read_at) in all {
            sqlx::query(
                "INSERT OR REPLACE INTO peer_source (peer_id, url, read_at) VALUES (?, ?, ?)",
            )
            .bind(peer)
            .bind(url)
            .bind(read_at)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// The peer that read this address since `since` and whose reading we have.
    pub async fn read_by_peer(&self, url: &str, since: DateTime<Utc>) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT p.name FROM peer_source s JOIN peer p ON p.id = s.peer_id
             WHERE s.url = ? AND s.read_at > ? AND p.last_success >= s.read_at
             ORDER BY s.read_at DESC LIMIT 1",
        )
        .bind(url)
        .bind(since)
        .fetch_optional(&self.db)
        .await?)
    }

    /// How many upcoming events each peer contributes: by its address.
    pub async fn peer_counts(&self, now: DateTime<Utc>) -> Result<Vec<(String, i64)>> {
        Ok(sqlx::query_as(
            "SELECT c.url, count(DISTINCT o.event_id) FROM channel c JOIN observation o ON o.channel_id = c.id
             JOIN event e ON e.id = o.event_id
             WHERE c.kind = 'peer' AND (e.start_date >= ?1 OR e.end_date >= ?1) GROUP BY c.url",
        )
        .bind(now)
        .fetch_all(&self.db)
        .await?)
    }
}

/// Same name, and nothing speaks against it.
fn same_place(a: &Venue, b: &Venue) -> bool {
    let plain = |s: &str| {
        s.to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    plain(&a.name) == plain(&b.name)
        && match (a.point(), b.point()) {
            (Some(p), Some(q)) => geo::distance_km(p, q) < 0.5,
            _ => a.city.is_empty() || b.city.is_empty() || plain(&a.city) == plain(&b.city),
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Outcome;
    use happenings_core::EventStatus;

    fn venue(id: &str, name: &str, at: Option<(f64, f64)>) -> Venue {
        Venue {
            id: id.into(),
            name: name.into(),
            lat: at.map(|p| p.0),
            lon: at.map(|p| p.1),
            ..Venue::default()
        }
    }

    fn event(uid: &str, title: &str, hours: i64) -> EventCandidate {
        EventCandidate {
            source_uid: Some(uid.into()),
            ..EventCandidate::new(title, Utc::now() + Duration::hours(hours))
        }
    }

    #[tokio::test]
    async fn finds_the_same_venue_and_respects_removal() {
        let s = Store::in_memory().await.unwrap();
        s.save_venue(&venue("hof", "Hof 12", Some((51.25, 7.14))))
            .await
            .unwrap();
        s.save_venue(&venue("boerse", "die börse", None))
            .await
            .unwrap();
        s.add_channel("boerse", "https://boerse.example/", "web", 72)
            .await
            .unwrap();
        let p = s.add_peer("https://tal.example").await.unwrap().id;

        let same = venue("hof-12", "HOF 12", Some((51.2501, 7.1401)));
        assert_eq!(s.place(p, "a", &same, &[]).await.unwrap().unwrap(), "hof");
        let other = venue("hof", "Hof 12", Some((50.9, 6.9)));
        assert_eq!(
            s.place(p, "b", &other, &[]).await.unwrap().unwrap(),
            "hof-2"
        );
        let by_source = venue("x", "Kommunikationszentrum", None);
        assert_eq!(
            s.place(p, "c", &by_source, &["https://boerse.example/"])
                .await
                .unwrap()
                .unwrap(),
            "boerse"
        );
        s.delete_venue("hof-2").await.unwrap();
        assert_eq!(s.place(p, "b", &other, &[]).await.unwrap(), None);
    }

    #[tokio::test]
    async fn own_readings_lead_and_peers_leave_no_trace() {
        let s = Store::in_memory().await.unwrap();
        let me = s.create_profile("Ich", true).await.unwrap().id;
        let p = s.add_peer("https://tal.example").await.unwrap();
        s.save_venue(&venue("hof", "Hof 12", None)).await.unwrap();
        let theirs = s.peer_channel("hof", &p).await.unwrap();
        s.observe(theirs, "hof", &event("event/1", "Lotte Fluss", 48))
            .await
            .unwrap();
        assert!(s.shared_events(Utc::now()).await.unwrap().is_empty());

        // Later we read the venue ourselves: our title counts from now on.
        let own = s
            .add_channel("hof", "https://hof.example", "web", 72)
            .await
            .unwrap();
        let mine = event("1", "Lotte Fluss (Folk)", 48);
        assert_eq!(s.observe(own, "hof", &mine).await.unwrap(), Outcome::Merged);
        let title =
            |s: Store| async move { s.upcoming(Utc::now()).await.unwrap()[0].title.clone() };
        assert_eq!(title(s.clone()).await, "Lotte Fluss (Folk)");
        let cancelled = EventCandidate {
            status: EventStatus::Cancelled,
            ..event("event/1", "Gehackt", 48)
        };
        assert_eq!(
            s.observe(theirs, "hof", &cancelled).await.unwrap(),
            Outcome::Seen
        );
        assert_eq!(title(s.clone()).await, "Lotte Fluss (Folk)");
        assert!(!s.upcoming(Utc::now()).await.unwrap()[0].cancelled());
        assert_eq!(s.shared_events(Utc::now()).await.unwrap().len(), 1);

        // A venue only the peer knows disappears with it, ours stays.
        let far = s
            .place(p.id, "v", &venue("kubus", "Kubus", None), &[])
            .await
            .unwrap()
            .unwrap();
        let c = s.peer_channel(&far, &p).await.unwrap();
        s.observe(c, &far, &event("event/2", "Moiré", 50))
            .await
            .unwrap();
        s.set_follow(me, "venue", &far, true).await.unwrap();
        s.remove_peer(p.id).await.unwrap();
        let left = s.upcoming(Utc::now()).await.unwrap();
        assert_eq!((left.len(), left[0].venue_id.as_str()), (1, "hof"));
        assert_eq!(s.venues().await.unwrap().len(), 1);
        assert!(s.follows(me).await.unwrap().venues.is_empty());
    }

    #[tokio::test]
    async fn a_fresh_reading_by_a_peer_saves_ours() {
        let s = Store::in_memory().await.unwrap();
        let p = s.add_peer("https://tal.example").await.unwrap().id;
        s.meet_peer(p, "Tal", "k").await.unwrap();
        let now = Utc::now();
        let u = "https://hof.example/";
        s.set_peer_sources(p, &[(u.into(), now - Duration::hours(5))], true)
            .await
            .unwrap();
        let day = now - Duration::hours(24);
        assert_eq!(s.read_by_peer(u, day).await.unwrap(), None, "not received");
        s.finish_sync(p, Ok(None)).await.unwrap();
        assert_eq!(s.read_by_peer(u, day).await.unwrap().unwrap(), "Tal");
        assert_eq!(
            s.read_by_peer(u, now - Duration::hours(4)).await.unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn one_house_under_two_names_is_one_venue() {
        let s = Store::in_memory().await.unwrap();
        let ours = Venue {
            osm_id: Some("way/9".into()),
            ..venue("loch", "Loch", None)
        };
        s.save_venue(&ours).await.unwrap();
        let peer = s.add_peer("https://tal.example").await.unwrap();
        let theirs = Venue {
            osm_id: Some("way/9".into()),
            ..venue("kulturverein", "Kulturverein", None)
        };
        let id = s.place(peer.id, "venue/1", &theirs, &[]).await.unwrap();
        assert_eq!(id.as_deref(), Some("loch"));
        // Two that nobody looked up are not the same for that.
        let new = venue("hof", "Hof", None);
        let id = s.place(peer.id, "venue/2", &new, &[]).await.unwrap();
        assert_eq!(id.as_deref(), Some("hof"));
    }
}
