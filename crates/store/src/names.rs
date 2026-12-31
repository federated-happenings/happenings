//! What artists are called, and by whom (ADR 0073): a person may correct a name, put two
//! entries together or remove one. Sources go on printing the old name, so it is kept.

use crate::{Artist, Result, Store};
use sqlx::{FromRow, SqliteConnection};
use std::collections::{HashMap, HashSet};

/// What came of a new name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Renamed {
    Done,
    /// Somebody else here has it.
    Taken(i64),
}

/// A name from a profile they link to.
#[derive(Debug, Clone, FromRow, PartialEq, Eq)]
pub struct Offer {
    pub name: String,
    pub link: String,
}

/// What was looked up by the old name says nothing about the new one, unless a person or a link
/// said who it is.
async fn forget_lookups(db: &mut SqliteConnection, id: i64) -> Result<()> {
    for sql in [
        "UPDATE artist SET url = NULL WHERE id = ?1 AND url IN (
            SELECT url FROM artist_match WHERE artist_id = ?1 AND how NOT IN ('person', 'link')
            UNION SELECT url FROM artist_profile WHERE artist_id = ?1 AND how != 'person')",
        "DELETE FROM verdict WHERE about = ?1 AND kind = 'artist' AND NOT EXISTS (SELECT 1
            FROM artist_match WHERE artist_id = ?1 AND how IN ('person', 'link'))",
        "DELETE FROM verdict WHERE about = ?1 AND kind = 'profile' AND NOT EXISTS (SELECT 1
            FROM artist_profile WHERE artist_id = ?1 AND how = 'person')",
        "DELETE FROM artist_match WHERE artist_id = ?1 AND how NOT IN ('person', 'link')",
        "DELETE FROM artist_profile WHERE artist_id = ?1 AND how != 'person'",
    ] {
        sqlx::query(sql).bind(id).execute(&mut *db).await?;
    }
    Ok(())
}

async fn also_called(db: &mut SqliteConnection, name: &str, id: Option<i64>) -> Result<()> {
    sqlx::query("INSERT OR REPLACE INTO artist_alias (name, artist_id) VALUES (?, ?)")
        .bind(name)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

impl Store {
    /// Whose name this is, by their own or another one.
    pub async fn artist_called(&self, name: &str) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM artist WHERE name = ?1 COLLATE NOCASE
             UNION ALL SELECT artist_id FROM artist_alias WHERE name = ?1 AND artist_id IS NOT NULL LIMIT 1",
        )
        .bind(name)
        .fetch_optional(&self.db)
        .await?)
    }

    /// A person removed this name.
    pub async fn is_removed(&self, name: &str) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM artist_alias WHERE name = ? AND artist_id IS NULL)",
        )
        .bind(name)
        .fetch_one(&self.db)
        .await?)
    }

    /// A person wants the name back.
    pub async fn allow_name(&self, name: &str) -> Result<()> {
        sqlx::query("DELETE FROM artist_alias WHERE name = ? AND artist_id IS NULL")
            .bind(name)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// The other names an artist has here.
    pub async fn other_names(&self, id: i64) -> Result<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT name FROM artist_alias WHERE artist_id = ? ORDER BY name")
                .bind(id)
                .fetch_all(&self.db)
                .await?,
        )
    }

    /// Those of the names that are called otherwise here, in lower case. `None`: removed.
    pub async fn corrected(&self, names: &[String]) -> Result<HashMap<String, Option<String>>> {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT DISTINCT l.name, a.name FROM json_each(?) j
             JOIN artist_alias l ON l.name = j.value LEFT JOIN artist a ON a.id = l.artist_id",
        )
        .bind(serde_json::to_string(names)?)
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(old, new)| (old.to_lowercase(), new))
            .collect())
    }

    /// Another name for the same artist. The old one still leads here.
    pub async fn rename_artist(&self, id: i64, name: &str) -> Result<Renamed> {
        if let Some(other) = self.artist_called(name).await?.filter(|o| *o != id) {
            return Ok(Renamed::Taken(other));
        }
        let Some(old) = self.artist(id).await? else {
            return Ok(Renamed::Done);
        };
        if old.name == name {
            return Ok(Renamed::Done);
        }
        let mut tx = self.db.begin().await?;
        sqlx::query("DELETE FROM artist_alias WHERE name = ?")
            .bind(name)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE artist SET name = ? WHERE id = ?")
            .bind(name)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM artist_offer WHERE artist_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        // Capitals alone make no other name.
        let same: bool = sqlx::query_scalar("SELECT ? = ? COLLATE NOCASE")
            .bind(&old.name)
            .bind(name)
            .fetch_one(&mut *tx)
            .await?;
        if !same {
            also_called(&mut tx, &old.name, Some(id)).await?;
            forget_lookups(&mut tx, id).await?;
        }
        tx.commit().await?;
        Ok(Renamed::Done)
    }

    /// Two entries are one: everything of `from` goes to `into`, which keeps its name, and what
    /// it has already.
    pub async fn merge_artists(&self, from: i64, into: i64) -> Result<()> {
        let (Some(old), Some(new)) = (self.artist(from).await?, self.artist(into).await?) else {
            return Ok(());
        };
        if from == into {
            return Ok(());
        }
        let mut tx = self.db.begin().await?;
        // What was only looked up by the other name does not come along.
        forget_lookups(&mut tx, from).await?;
        for sql in [
            "INSERT OR IGNORE INTO event_artist (event_id, artist_id, position)
                SELECT event_id, ?2, position FROM event_artist WHERE artist_id = ?1",
            "INSERT OR IGNORE INTO past_act (evening_id, artist_id)
                SELECT evening_id, ?2 FROM past_act WHERE artist_id = ?1",
            "INSERT OR IGNORE INTO saw (profile_id, event_id, artist_id)
                SELECT profile_id, event_id, ?2 FROM saw WHERE artist_id = ?1",
            "INSERT OR IGNORE INTO follow (profile_id, target_type, target_id)
                SELECT profile_id, target_type, CAST(?2 AS TEXT) FROM follow
                WHERE target_type = 'artist' AND target_id = CAST(?1 AS TEXT)",
            "DELETE FROM follow WHERE target_type = 'artist' AND target_id = CAST(?1 AS TEXT)
                AND ?1 != ?2",
            "UPDATE OR IGNORE artist_genres SET artist_id = ?2 WHERE artist_id = ?1",
            "UPDATE artist_alias SET artist_id = ?2 WHERE artist_id = ?1",
            "DELETE FROM artist_offer WHERE artist_id IN (?1, ?2)",
            "UPDATE artist SET paper = o.paper, ink = o.ink, face = o.face
                FROM (SELECT paper, ink, face FROM artist WHERE id = ?1) o
                WHERE id = ?2 AND artist.paper IS NULL",
            "UPDATE artist SET url = coalesce(url, (SELECT url FROM artist WHERE id = ?1))
                WHERE id = ?2",
        ] {
            sqlx::query(sql)
                .bind(from)
                .bind(into)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("UPDATE artist SET links = ? WHERE id = ?")
            .bind(together(&old, &new))
            .bind(into)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM artist WHERE id = ?")
            .bind(from)
            .execute(&mut *tx)
            .await?;
        also_called(&mut tx, &old.name, Some(into)).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Takes an artist off every bill. The events stay, and no source brings the name back.
    pub async fn remove_artist(&self, id: i64) -> Result<()> {
        let Some(old) = self.artist(id).await? else {
            return Ok(());
        };
        let mut tx = self.db.begin().await?;
        sqlx::query("UPDATE artist_alias SET artist_id = NULL WHERE artist_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        also_called(&mut tx, &old.name, None).await?;
        // Numbers are given again, and nobody should follow a stranger.
        sqlx::query("DELETE FROM follow WHERE target_type = 'artist' AND target_id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM artist WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Keeps a name for a person to accept, unless they refused the same one.
    pub async fn offer_name(&self, id: i64, offer: &Offer) -> Result<()> {
        sqlx::query(
            "INSERT INTO artist_offer (artist_id, name, link) VALUES (?, ?, ?)
             ON CONFLICT (artist_id) DO UPDATE SET name = excluded.name, link = excluded.link,
                refused = 0 WHERE name != excluded.name",
        )
        .bind(id)
        .bind(&offer.name)
        .bind(&offer.link)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn name_offer(&self, id: i64) -> Result<Option<Offer>> {
        Ok(sqlx::query_as(
            "SELECT name, link FROM artist_offer WHERE artist_id = ? AND NOT refused",
        )
        .bind(id)
        .fetch_optional(&self.db)
        .await?)
    }

    pub async fn refuse_offer(&self, id: i64) -> Result<()> {
        sqlx::query("UPDATE artist_offer SET refused = 1 WHERE artist_id = ?")
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }
}

/// The links of both, each once. A second website is one of them.
fn together(old: &Artist, new: &Artist) -> String {
    let website = old.url.as_deref().filter(|_| new.url.is_some());
    let mut seen: HashSet<&str> = new.url.as_deref().into_iter().collect();
    let all = new.links.lines().chain(old.links.lines()).chain(website);
    let all: Vec<&str> = all.filter(|l| seen.insert(l)).collect();
    all.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Venue;
    use chrono::{Duration, Utc};
    use happenings_core::EventCandidate;

    fn night(uid: &str, who: &[&str], days: i64) -> EventCandidate {
        EventCandidate {
            source_uid: Some(uid.into()),
            performers: who.iter().map(|w| w.to_string()).collect(),
            ..EventCandidate::new(uid, Utc::now() + Duration::days(days))
        }
    }

    async fn store() -> (Store, i64, i64) {
        let s = Store::in_memory().await.unwrap();
        s.save_venue(&Venue {
            id: "hof".into(),
            name: "Hof".into(),
            ..Venue::default()
        })
        .await
        .unwrap();
        let c = s
            .add_channel("hof", "https://hof.example/", "web", 72)
            .await
            .unwrap();
        let me = s.create_profile("Ich", true).await.unwrap().id;
        (s, c, me)
    }

    async fn bill(s: &Store) -> Vec<Vec<String>> {
        let events = s.upcoming(Utc::now()).await.unwrap();
        let names = |e: crate::EventRow| e.artists.into_iter().map(|a| a.name).collect();
        events.into_iter().map(names).collect()
    }

    #[tokio::test]
    async fn a_new_name_survives_reading() {
        let (s, c, me) = store().await;
        let a = night("a", &["Moire Tickets", "Ada"], 1);
        s.observe(c, "hof", &a).await.unwrap();
        let id = s.artist_named("moire tickets").await.unwrap();
        s.set_follow(me, "artist", &id.to_string(), true)
            .await
            .unwrap();
        assert_eq!(s.rename_artist(id, "Moiré").await.unwrap(), Renamed::Done);
        s.observe(c, "hof", &a).await.unwrap();
        s.observe(c, "hof", &night("b", &["MOIRE TICKETS"], 2))
            .await
            .unwrap();
        assert_eq!(bill(&s).await, [vec!["Moiré", "Ada"], vec!["Moiré"]]);
        assert_eq!(s.artist_named("Moire Tickets").await.unwrap(), id);
        // And back again.
        s.rename_artist(id, "Moire Tickets").await.unwrap();
        assert_eq!(s.other_names(id).await.unwrap(), ["Moiré"]);
        let ada = s.artist_named("Ada").await.unwrap();
        let taken = s.rename_artist(id, "ada").await.unwrap();
        assert_eq!(taken, Renamed::Taken(ada));
    }

    #[tokio::test]
    async fn two_become_one() {
        let (s, c, me) = store().await;
        for e in [
            night("a", &["Moiré", "Moire Tickets"], 1),
            night("b", &["Moire Tickets"], 2),
        ] {
            s.observe(c, "hof", &e).await.unwrap();
        }
        let good = s.artist_named("Moiré").await.unwrap();
        let bad = s.artist_named("Moire Tickets").await.unwrap();
        s.set_follow(me, "artist", &bad.to_string(), true)
            .await
            .unwrap();
        s.set_artist_links(good, Some("https://a.example/"), "https://x.example/1")
            .await
            .unwrap();
        s.set_artist_links(
            bad,
            Some("https://b.example/"),
            "https://x.example/1\nhttps://x.example/2",
        )
        .await
        .unwrap();
        s.merge_artists(bad, good).await.unwrap();
        assert_eq!(bill(&s).await, [["Moiré"], ["Moiré"]]);
        let follows = s.follows(me).await.unwrap().artists;
        assert_eq!(follows.into_iter().collect::<Vec<_>>(), [good]);
        assert!(s.artist(bad).await.unwrap().is_none());
        let a = s.artist(good).await.unwrap().unwrap();
        assert_eq!(a.url.as_deref(), Some("https://a.example/"));
        assert_eq!(
            a.links,
            "https://x.example/1\nhttps://x.example/2\nhttps://b.example/"
        );
        s.observe(c, "hof", &night("c", &["Moire Tickets"], 3))
            .await
            .unwrap();
        assert_eq!(bill(&s).await[2], ["Moiré"]);
    }

    #[tokio::test]
    async fn removed_names_stay_away_until_a_person_wants_them() {
        let (s, c, me) = store().await;
        let a = night("a", &["Werbung", "Ada"], 1);
        s.observe(c, "hof", &a).await.unwrap();
        let id = s.artist_named("Werbung").await.unwrap();
        s.set_follow(me, "artist", &id.to_string(), true)
            .await
            .unwrap();
        s.remove_artist(id).await.unwrap();
        s.observe(c, "hof", &a).await.unwrap();
        assert_eq!(bill(&s).await, [["Ada"]]);
        assert!(s.follows(me).await.unwrap().artists.is_empty());
        assert!(s.is_removed("werbung").await.unwrap());
        s.artist_named("Werbung").await.unwrap();
        s.observe(c, "hof", &a).await.unwrap();
        assert_eq!(bill(&s).await[0].len(), 2);
    }

    #[tokio::test]
    async fn a_refused_name_is_not_offered_again() {
        let (s, ..) = store().await;
        let id = s.artist_named("Moire Tickets").await.unwrap();
        let offer = |name: &str| Offer {
            name: name.into(),
            link: "https://x.example/".into(),
        };
        s.offer_name(id, &offer("Moiré")).await.unwrap();
        assert_eq!(s.name_offer(id).await.unwrap(), Some(offer("Moiré")));
        s.refuse_offer(id).await.unwrap();
        s.offer_name(id, &offer("Moiré")).await.unwrap();
        assert_eq!(s.name_offer(id).await.unwrap(), None);
        s.offer_name(id, &offer("Moirée")).await.unwrap();
        assert!(s.name_offer(id).await.unwrap().is_some());
    }
}
