//! The links of venues and artists (ADR 0074): pages that are read, and profiles that are not.
//! Taking a page away takes along what only it told of.

use crate::{Result, Store, GONE, TOUR};
use chrono::{DateTime, Utc};

/// A page we read, and whose it is.
#[derive(Debug, Clone, Copy)]
pub enum Reader {
    /// The channel of a venue.
    Channel(i64),
    Artist(i64),
}

impl Store {
    /// Profiles of a venue elsewhere.
    pub async fn venue_links(&self, venue: &str) -> Result<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT url FROM venue_link WHERE venue_id = ? ORDER BY url")
                .bind(venue)
                .fetch_all(&self.db)
                .await?,
        )
    }

    pub async fn set_venue_link(&self, venue: &str, url: &str, on: bool) -> Result<()> {
        let sql = match on {
            true => "INSERT OR IGNORE INTO venue_link (venue_id, url) VALUES (?, ?)",
            false => "DELETE FROM venue_link WHERE venue_id = ? AND url = ?",
        };
        sqlx::query(sql)
            .bind(venue)
            .bind(url)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Every address we know of these artists, except those a person took away: what is entered
    /// first, then MusicBrainz, then what a search on the web proved.
    pub async fn artist_addresses(&self, artists: &[i64]) -> Result<Vec<(i64, String)>> {
        let rows: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT w.value, l.links, coalesce((SELECT group_concat(u.url, char(10))
                FROM artist_unlinked u WHERE u.artist_id = w.value), '')
             FROM json_each(?1) w JOIN (
                SELECT 1 AS n, id, coalesce(url, '') || char(10) || links AS links FROM artist
                UNION ALL SELECT 2, artist_id, links FROM artist_match WHERE state = 'done'
                UNION ALL SELECT 3, artist_id, links FROM artist_profile WHERE state = 'done'
             ) l ON l.id = w.value ORDER BY w.key, l.n",
        )
        .bind(serde_json::to_string(artists)?)
        .fetch_all(&self.db)
        .await?;
        let mut out = Vec::new();
        for (id, links, gone) in rows {
            let left = links.lines().filter(|l| !l.is_empty());
            let left = left.filter(|l| !gone.lines().any(|g| g == *l));
            out.extend(left.map(|l| (id, l.to_owned())));
        }
        Ok(out)
    }

    /// How many events ahead a source told of.
    pub async fn ahead(&self, channel: i64, now: DateTime<Utc>) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(DISTINCT e.id) FROM observation o JOIN event e ON e.id = o.event_id
             WHERE o.channel_id = ?1 AND (e.start_date >= ?2 OR e.end_date >= ?2)",
        )
        .bind(channel)
        .bind(now)
        .fetch_one(&self.db)
        .await?)
    }

    /// Reads an address again that was taken away, or that only a tour came from.
    pub async fn revive_channel(&self, id: i64) -> Result<()> {
        sqlx::query(
            "UPDATE channel SET kind = 'web', enabled = 1, share = 1, raw_hash = NULL,
                last_run = NULL, last_success = NULL, last_error = NULL, doubt = NULL
             WHERE id = ? AND kind IN (?, ?)",
        )
        .bind(id)
        .bind(GONE)
        .bind(TOUR)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// The channels that speak for a page. Tours and organisers have one at every place they
    /// are at, and somebody else may be read from the same page.
    async fn voices(&self, url: &str, of: Reader) -> Result<Vec<i64>> {
        let (channel, artist) = match of {
            Reader::Channel(id) => (Some(id), None),
            Reader::Artist(id) => (None, Some(id)),
        };
        Ok(sqlx::query_scalar(
            "SELECT c.id FROM channel c WHERE c.url = ?1 AND (c.id = ?2 OR (c.kind = 'tour'
                AND (?2 IS NULL OR (SELECT roams FROM channel WHERE id = ?2))
                AND NOT EXISTS (SELECT 1 FROM channel o WHERE o.url = ?1 AND o.roams
                    AND o.kind NOT IN ('tour', 'gone') AND o.id IS NOT ?2)
                AND NOT EXISTS (SELECT 1 FROM artist a WHERE a.id IS NOT ?3 AND (a.url = ?1
                    OR instr(char(10) || a.links || char(10), char(10) || ?1 || char(10))))))",
        )
        .bind(url)
        .bind(channel)
        .bind(artist)
        .fetch_all(&self.db)
        .await?)
    }

    /// Events ahead that go with a page: only it told of them, and nobody answered or has a ticket.
    pub async fn goes_with(&self, url: &str, of: Reader) -> Result<Vec<i64>> {
        let voices = self.voices(url, of).await?;
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT e.id FROM event e JOIN observation o ON o.event_id = e.id
             WHERE o.channel_id IN (SELECT value FROM json_each(?1))
                AND (e.start_date >= ?2 OR e.end_date >= ?2)
                AND NOT EXISTS (SELECT 1 FROM observation p WHERE p.event_id = e.id
                    AND p.channel_id NOT IN (SELECT value FROM json_each(?1)))
                AND NOT EXISTS (SELECT 1 FROM feedback f WHERE f.event_id = e.id)
                AND NOT EXISTS (SELECT 1 FROM purchase b WHERE b.event_id = e.id)",
        )
        .bind(serde_json::to_string(&voices)?)
        .bind(Utc::now())
        .fetch_all(&self.db)
        .await?)
    }

    /// Stops reading a page. What stays keeps its source (ADR 0007), so the channel is only
    /// silent. Where another source tells of an event, too, that one has the word now.
    async fn silence(&self, url: &str, of: Reader) -> Result<()> {
        let voices = serde_json::to_string(&self.voices(url, of).await?)?;
        for event in self.goes_with(url, of).await? {
            sqlx::query("DELETE FROM event WHERE id = ?")
                .bind(event)
                .execute(&self.db)
                .await?;
        }
        for sql in [
            "DELETE FROM observation WHERE channel_id IN (SELECT value FROM json_each(?1))
                AND EXISTS (SELECT 1 FROM observation p WHERE p.event_id = observation.event_id
                    AND p.channel_id NOT IN (SELECT value FROM json_each(?1)))",
            "DELETE FROM channel WHERE kind = 'tour' AND id IN (SELECT value FROM json_each(?1))
                AND NOT EXISTS (SELECT 1 FROM observation o WHERE o.channel_id = channel.id)",
            "UPDATE channel SET kind = 'gone', share = 0, doubt = NULL, last_error = NULL
                WHERE id IN (SELECT value FROM json_each(?1))",
        ] {
            sqlx::query(sql).bind(&voices).execute(&self.db).await?;
        }
        Ok(())
    }

    /// A venue is not read from this address any more. Its website is another one then, too.
    pub async fn drop_channel(&self, id: i64) -> Result<()> {
        let Some(c) = self.channel(id).await?.filter(|c| c.is_own()) else {
            return Ok(());
        };
        self.silence(&c.url, Reader::Channel(id)).await?;
        sqlx::query(
            "UPDATE venue SET url = (SELECT url FROM channel WHERE venue_id = ?1 AND kind = 'web'
                ORDER BY id LIMIT 1) WHERE id = ?1 AND url = ?2",
        )
        .bind(&c.venue_id)
        .bind(&c.url)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Takes a link from an artist. `website`: which of the others is theirs from now on, if it
    /// was the website.
    pub async fn drop_artist_link(&self, id: i64, url: &str, website: Option<&str>) -> Result<()> {
        let Some(a) = self.artist(id).await? else {
            return Ok(());
        };
        self.silence(url, Reader::Artist(id)).await?;
        let site = a.url.as_deref().filter(|u| *u != url).or(website);
        let left = a.links.lines().filter(|l| *l != url && Some(*l) != site);
        let links = left.collect::<Vec<_>>().join("\n");
        self.set_artist_links(id, site, &links).await?;
        sqlx::query("INSERT OR IGNORE INTO artist_unlinked (artist_id, url) VALUES (?, ?)")
            .bind(id)
            .bind(url)
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM tour WHERE artist_id = ? AND url = ?")
            .bind(id)
            .bind(url)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// A person wants it after all.
    pub async fn allow_link(&self, id: i64, url: &str) -> Result<()> {
        sqlx::query("DELETE FROM artist_unlinked WHERE artist_id = ? AND url = ?")
            .bind(id)
            .bind(url)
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
    use happenings_core::{Answer, EventCandidate};

    fn night(title: &str, days: i64) -> EventCandidate {
        EventCandidate {
            source_uid: Some(title.into()),
            ..EventCandidate::new(title, Utc::now() + Duration::days(days))
        }
    }

    async fn titles(s: &Store) -> Vec<String> {
        let events = s.upcoming(Utc::now()).await.unwrap();
        events.into_iter().map(|e| e.title).collect()
    }

    #[tokio::test]
    async fn a_link_takes_along_what_only_it_told_of() {
        let s = Store::in_memory().await.unwrap();
        let (one, two) = ("https://hof.example/", "https://hof.example/kalender");
        let hof = Venue {
            id: "hof".into(),
            name: "Hof".into(),
            url: Some(one.into()),
            ..Venue::default()
        };
        s.save_venue(&hof).await.unwrap();
        let a = s.add_channel("hof", one, "web", 72).await.unwrap();
        let b = s.add_channel("hof", two, "web", 72).await.unwrap();
        for (channel, title, days) in [
            (a, "Chor", 1),
            (a, "Lesung", 3),
            (a, "Quiz", 5),
            (b, "Quiz", 5),
            (b, "Tanz", 7),
        ] {
            s.observe(channel, "hof", &night(title, days))
                .await
                .unwrap();
        }
        let me = s.create_profile("Ich", true).await.unwrap().id;
        let all = s.upcoming(Utc::now()).await.unwrap();
        let answered = all.iter().find(|e| e.title == "Lesung").unwrap().id;
        s.answer(me, answered, Answer::Yes, "web").await.unwrap();

        assert_eq!(s.goes_with(one, Reader::Channel(a)).await.unwrap().len(), 1);
        s.drop_channel(a).await.unwrap();
        assert_eq!(titles(&s).await, ["Lesung", "Quiz", "Tanz"]);
        assert_eq!(s.due_channels(Utc::now()).await.unwrap().len(), 1);
        let hof = s.venue("hof").await.unwrap().unwrap();
        assert_eq!(hof.url.as_deref(), Some(two));
        // The other source has the word now.
        let moved = night("Quiz am Abend", 5);
        let moved = EventCandidate {
            source_uid: Some("Quiz".into()),
            ..moved
        };
        s.observe(b, "hof", &moved).await.unwrap();
        assert!(titles(&s).await.contains(&"Quiz am Abend".to_owned()));

        // The same address again is read again.
        assert_eq!(s.add_channel("hof", one, "web", 72).await.unwrap(), a);
        s.revive_channel(a).await.unwrap();
        assert_eq!(s.due_channels(Utc::now()).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn addresses_of_artists_without_those_taken_away() {
        let s = Store::in_memory().await.unwrap();
        let ada = s.artist_named("Ada").await.unwrap();
        let bo = s.artist_named("Bo").await.unwrap();
        let (site, sound) = ("https://ada.example/", "https://soundcloud.com/ada");
        s.set_artist_links(ada, Some(site), sound).await.unwrap();
        let all = s.artist_addresses(&[bo, ada]).await.unwrap();
        assert_eq!(all, [(ada, site.to_owned()), (ada, sound.to_owned())]);
        sqlx::query(
            "INSERT INTO artist_match (artist_id, state, links, next_at, changed_at)
             VALUES (?, 'done', ?, '', '')",
        )
        .bind(ada)
        .bind(sound)
        .execute(&s.db)
        .await
        .unwrap();
        s.drop_artist_link(ada, sound, None).await.unwrap();
        let all = s.artist_addresses(&[ada]).await.unwrap();
        assert_eq!(all, [(ada, site.to_owned())]);
    }

    #[tokio::test]
    async fn a_tour_page_two_artists_share_stays() {
        let s = Store::in_memory().await.unwrap();
        let hof = Venue {
            id: "hof".into(),
            name: "Hof".into(),
            ..Venue::default()
        };
        s.save_venue(&hof).await.unwrap();
        let url = "https://duo.example/";
        let ada = s.artist_named("Ada").await.unwrap();
        let bo = s.artist_named("Bo").await.unwrap();
        s.set_artist_links(ada, Some(url), "https://ada.example/")
            .await
            .unwrap();
        s.set_artist_links(bo, None, url).await.unwrap();
        let c = s.tour_channel("hof", url).await.unwrap();
        s.observe(c, "hof", &night("Duo", 3)).await.unwrap();
        s.drop_artist_link(ada, url, Some("https://ada.example/"))
            .await
            .unwrap();
        let a = s.artist(ada).await.unwrap().unwrap();
        assert_eq!(
            (a.url.as_deref(), &*a.links),
            (Some("https://ada.example/"), "")
        );
        assert_eq!(titles(&s).await, ["Duo"]);
        s.drop_artist_link(bo, url, None).await.unwrap();
        assert!(titles(&s).await.is_empty());
        assert!(s.channels().await.unwrap().is_empty());
    }
}
