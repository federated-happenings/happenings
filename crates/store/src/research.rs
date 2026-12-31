//! Jobs that find out more about one event each, and what they found (ADR 0025).

use crate::{Planned, Result, Store};
use chrono::{DateTime, Utc};
use happenings_core::{matching, Details};
use sqlx::FromRow;
use std::collections::HashMap;

#[derive(Debug, Clone, FromRow)]
pub struct Job {
    pub event_id: i64,
    pub title: String,
    pub start_date: DateTime<Utc>,
    pub venue: String,
    /// `waiting`, `done` or `failed`.
    pub state: String,
    pub note: String,
    pub changed_at: Option<DateTime<Utc>>,
    pub via: Option<String>,
}

#[derive(Debug, Clone, FromRow)]
pub struct Research {
    pub event_id: i64,
    pub url: String,
    pub state: String,
    pub note: String,
    pub tries: i64,
    pub next_at: DateTime<Utc>,
    pub changed_at: DateTime<Utc>,
    pub description: Option<String>,
    pub genres: String,
    pub source: String,
    pub model: Option<String>,
    pub raw_hash: String,
    pub via: Option<String>,
    /// Where the page leads, away from its own website. One address per line.
    pub links: String,
    /// JSON; empty: nothing known.
    pub sales: String,
    /// One name per line.
    pub lineup: String,
    /// JSON; `-`: looked, there is none; empty: not looked yet.
    pub poster: String,
    /// Somebody asked for it to be read again. What is known stays until then.
    pub again: bool,
    /// JSON; empty: no hours or floors known.
    pub slots: String,
    /// Hours may come shortly before: it is read again then.
    pub late: bool,
}

impl Research {
    pub fn details(&self) -> Details {
        Details {
            description: self.description.clone(),
            genres: self.genres.lines().map(str::to_owned).collect(),
            sales: serde_json::from_str(&self.sales).unwrap_or_default(),
            lineup: self.lineup.lines().map(str::to_owned).collect(),
            slots: serde_json::from_str(&self.slots).unwrap_or_default(),
            start: None,
            poster: serde_json::from_str(&self.poster).ok(),
            source: self.source.clone(),
            model: self.model.clone(),
        }
    }
}

/// Upcoming events with a page of their own, except invented ones.
const JOBS: &str = "FROM event e JOIN venue v ON v.id = e.venue_id
    LEFT JOIN research r ON r.event_id = e.id AND r.url = e.url
    WHERE (e.start_date >= ?1 OR e.end_date >= ?1) AND e.status != 'cancelled' AND e.url IS NOT NULL
        AND e.visibility != 'private'
        AND EXISTS (SELECT 1 FROM observation o WHERE o.event_id = e.id AND o.extractor != 'demo')";

impl Store {
    /// The next events to look at, soonest first.
    pub async fn due_research(&self, now: DateTime<Utc>) -> Result<Vec<i64>> {
        // Something new from another instance ends the waiting.
        let sql = format!(
            "SELECT e.id {JOBS} AND (r.event_id IS NULL OR (r.state = 'waiting' AND (r.next_at <= ?1
                OR EXISTS (SELECT 1 FROM observation o WHERE o.event_id = e.id AND o.observed_at > r.changed_at
                    AND json_extract(o.extract_json, '$.details') IS NOT NULL)))
                OR (r.state = 'done' AND (r.again OR r.late OR e.schema_type = 'Festival' OR r.poster = '' OR (e.schema_type = 'ExhibitionEvent' AND r.raw_hash = '')) AND r.next_at <= ?1))
             ORDER BY coalesce(r.again, 0) DESC, e.start_date, e.id LIMIT 50"
        );
        Ok(sqlx::query_scalar(&sql)
            .bind(now)
            .fetch_all(&self.db)
            .await?)
    }

    /// Pages that have their next turn between now and then, see [`Store::due_research`].
    pub async fn planned(&self, now: DateTime<Utc>, until: DateTime<Utc>) -> Result<Vec<Planned>> {
        let sql = format!(
            "SELECT e.id AS event_id, e.title, v.name AS venue, r.state = 'waiting' AS waits, r.next_at
             {JOBS} AND r.next_at > ?1 AND r.next_at < ?2 AND (r.state = 'waiting'
                OR (r.state = 'done' AND (r.again OR r.late OR e.schema_type = 'Festival' OR r.poster = ''
                    OR (e.schema_type = 'ExhibitionEvent' AND r.raw_hash = ''))))
             ORDER BY r.next_at, e.id"
        );
        Ok(sqlx::query_as(&sql)
            .bind(now)
            .bind(until)
            .fetch_all(&self.db)
            .await?)
    }

    pub async fn jobs(&self, now: DateTime<Utc>) -> Result<Vec<Job>> {
        let sql = format!(
            "SELECT e.id AS event_id, e.title, e.start_date, v.name AS venue,
                coalesce(r.state, 'waiting') AS state, coalesce(r.note, '') AS note, r.changed_at, r.via
             {JOBS} ORDER BY e.start_date, e.id"
        );
        Ok(sqlx::query_as(&sql).bind(now).fetch_all(&self.db).await?)
    }

    pub async fn research(&self, event: i64) -> Result<Option<Research>> {
        Ok(sqlx::query_as("SELECT * FROM research WHERE event_id = ?")
            .bind(event)
            .fetch_optional(&self.db)
            .await?)
    }

    /// Genres as the events' own pages name them, one per line.
    pub async fn researched_genres(&self) -> Result<HashMap<i64, String>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT event_id, genres FROM research WHERE state = 'done' AND genres != ''",
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// Found out for another date of the same event on the same page.
    pub async fn twin(&self, event: i64, url: &str, title: &str) -> Result<Option<Research>> {
        Ok(sqlx::query_as(
            "SELECT r.* FROM research r JOIN event e ON e.id = r.event_id
             WHERE r.url = ? AND r.state = 'done' AND r.event_id != ? AND e.title = ? COLLATE NOCASE
             ORDER BY r.changed_at DESC LIMIT 1",
        )
        .bind(url)
        .bind(event)
        .bind(title)
        .fetch_optional(&self.db)
        .await?)
    }

    /// What instances we follow say about it: (details, name of the instance).
    pub async fn offered(&self, event: i64) -> Result<Vec<(Details, String)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT json_extract(o.extract_json, '$.details'), p.name FROM observation o
             JOIN channel c ON c.id = o.channel_id JOIN peer p ON p.url = c.url
             WHERE o.event_id = ? AND c.kind = 'peer'
                AND json_extract(o.extract_json, '$.details') IS NOT NULL ORDER BY o.id",
        )
        .bind(event)
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(json, name)| Some((serde_json::from_str(&json).ok()?, name)))
            .collect())
    }

    /// The event may be gone by now, which is no reason to complain.
    pub async fn save_research(&self, r: &Research) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO research (event_id, url, state, note, tries, next_at, changed_at,
                description, genres, source, model, raw_hash, via, links,
                sales, lineup, poster, again, slots, late)
             SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20 FROM event WHERE id = ?1",
        )
        .bind(r.event_id)
        .bind(&r.url)
        .bind(&r.state)
        .bind(&r.note)
        .bind(r.tries)
        .bind(r.next_at)
        .bind(r.changed_at)
        .bind(&r.description)
        .bind(&r.genres)
        .bind(&r.source)
        .bind(&r.model)
        .bind(&r.raw_hash)
        .bind(&r.via)
        .bind(&r.links)
        .bind(&r.sales)
        .bind(&r.lineup)
        .bind(&r.poster)
        .bind(r.again)
        .bind(&r.slots)
        .bind(r.late)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Whom an event's own page names. The programme often leaves them out, or knows only some.
    /// Only adds names, like a second source would, and none that is part of one we have, or the
    /// other way round: "Lotte Fluss" next to "Lotte Fluss & Band" is nobody new.
    pub async fn learn_lineup(&self, event: i64, names: &[String]) -> Result<()> {
        let known: Vec<String> = sqlx::query_scalar(
            "SELECT a.name FROM event_artist ea JOIN artist a ON a.id = ea.artist_id WHERE ea.event_id = ?",
        )
        .bind(event)
        .fetch_all(&self.db)
        .await?;
        let known: Vec<String> = known.iter().map(|k| matching::plain(k)).collect();
        let within = |a: &str, b: &str| format!(" {b} ").contains(&format!(" {a} "));
        let new: Vec<String> = names
            .iter()
            .filter(|n| {
                let n = matching::plain(matching::without_instrument(n));
                !known.iter().any(|k| within(&n, k) || within(k, &n))
            })
            .cloned()
            .collect();
        self.add_artists(event, &new).await
    }

    /// The hour an event starts, from its own page, if its source named only the day. Nobody who
    /// said yes is asked again for that.
    pub async fn learn_start(&self, event: i64, start: DateTime<Utc>) -> Result<()> {
        let Some(e) = self.any_event(event).await? else {
            return Ok(());
        };
        if e.all_day && !e.is_run() && matching::same_day((e.start_date, true), (start, false)) {
            sqlx::query(
                "UPDATE event SET start_date = ?, all_day = 0, updated_at = ? WHERE id = ?",
            )
            .bind(start)
            .bind(Utc::now())
            .bind(event)
            .execute(&self.db)
            .await?;
        }
        Ok(())
    }

    /// Names of floors on the pages of the events of a venue, the most frequent first, with how
    /// many events are there. Not those named like the venue: that is where people go anyway.
    pub async fn stages(&self, venue: &str) -> Result<Vec<(String, i64)>> {
        Ok(sqlx::query_as(
            "SELECT json_extract(s.value, '$.stage') AS stage, count(DISTINCT e.id) AS n
             FROM research r JOIN event e ON e.id = r.event_id, json_each(r.slots) s
             WHERE e.venue_id = ?1 AND r.slots != '' AND e.visibility = 'public' AND r.state = 'done'
                AND coalesce(stage, '') != ''
                AND NOT EXISTS (SELECT 1 FROM venue v WHERE (v.id = ?1 OR v.part_of = ?1) AND v.name = stage COLLATE NOCASE)
             GROUP BY lower(stage) ORDER BY n DESC, min(s.key) LIMIT 12",
        )
        .bind(venue)
        .fetch_all(&self.db)
        .await?)
    }

    /// Will the event's page be read at all? Not if it is over, private or made up.
    pub async fn has_page(&self, event: i64, now: DateTime<Utc>) -> Result<bool> {
        let sql = format!("SELECT EXISTS (SELECT 1 {JOBS} AND e.id = ?2)");
        Ok(sqlx::query_scalar(&sql)
            .bind(now)
            .bind(event)
            .fetch_one(&self.db)
            .await?)
    }

    /// Somebody wants the page read again, now. What is known stays until that is done.
    pub async fn read_again(&self, event: i64, now: DateTime<Utc>) -> Result<()> {
        sqlx::query("DELETE FROM research WHERE event_id = ? AND state != 'done'")
            .bind(event)
            .execute(&self.db)
            .await?;
        sqlx::query("UPDATE research SET again = 1, next_at = ? WHERE event_id = ?")
            .bind(now)
            .bind(event)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Everything that waits or failed starts again, or only one event, whatever its state.
    pub async fn research_again(&self, event: Option<i64>) -> Result<()> {
        sqlx::query("DELETE FROM research WHERE event_id = ?1 OR (?1 IS NULL AND state != 'done')")
            .bind(event)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// What we found out ourselves, to tell others.
    pub async fn own_research(&self) -> Result<Vec<Research>> {
        Ok(sqlx::query_as(
            "SELECT * FROM research WHERE state = 'done' AND via IS NULL AND model IS NOT NULL
                AND (description IS NOT NULL OR genres != '' OR sales != '' OR lineup != '' OR slots != '' OR length(poster) > 1)",
        )
        .fetch_all(&self.db)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use happenings_core::EventCandidate;

    #[tokio::test]
    async fn names_read_before_are_not_lost() {
        let s = Store::in_memory().await.unwrap();
        let v = crate::Venue {
            id: "keller".into(),
            name: "Keller".into(),
            ..Default::default()
        };
        s.save_venue(&v).await.unwrap();
        let c = s.add_channel("keller", "https://keller.example", "web", 72);
        let c = c.await.unwrap();
        for (title, who) in [("Nacht", None), ("Konzert", Some("Lotte Fluss & Band"))] {
            let night = EventCandidate {
                performers: who.map(str::to_owned).into_iter().collect(),
                ..EventCandidate::new(title, Utc::now())
            };
            s.observe(c, "keller", &night).await.unwrap();
        }
        sqlx::query(
            "INSERT INTO research (event_id, url, state, next_at, changed_at, lineup) VALUES
                (1, '', 'done', '', '', 'Ada' || char(10) || 'Trafo Süd'),
                (2, '', 'done', '', '', 'Lotte Fluss' || char(10) || 'Ada – Posaune' || char(10) || 'ADA' || char(10) || 'Kabelbrand - Klavier / Flöte und Tuba' || char(10) || 'Resi Dent – Posaune für alle')",
        )
        .execute(&s.db)
        .await
        .unwrap();
        let sql = include_str!("../migrations/0053_names_and_again.sql");
        for i in matching::INSTRUMENTS {
            assert!(sql.contains(&format!("('{i}')")), "{i}");
        }
        let names = &sql[sql.find("CREATE TABLE instrument").unwrap()..];
        sqlx::raw_sql(names).execute(&s.db).await.unwrap();
        let playing = |id| {
            let s = &s;
            async move {
                let e = s.event(id).await.unwrap().unwrap();
                e.artists.into_iter().map(|a| a.name).collect::<Vec<_>>()
            }
        };
        assert_eq!(playing(1).await, ["Ada", "Trafo Süd"]);
        assert_eq!(
            playing(2).await,
            [
                "Lotte Fluss & Band",
                "Ada",
                "Kabelbrand",
                "Resi Dent – Posaune für alle"
            ]
        );
    }

    #[tokio::test]
    async fn long_line_ups_are_read_once_more_after_the_update() {
        let s = Store::in_memory().await.unwrap();
        let v = crate::Venue {
            id: "keller".into(),
            name: "Keller".into(),
            ..Default::default()
        };
        s.save_venue(&v).await.unwrap();
        let c = s.add_channel("keller", "https://keller.example", "web", 72);
        let c = c.await.unwrap();
        for (title, days) in [("Nacht", 2), ("Konzert", 3), ("Vorbei", -9)] {
            let e = EventCandidate {
                schema_type: happenings_core::SchemaType::MusicEvent,
                ..EventCandidate::new(title, Utc::now() + chrono::Duration::days(days))
            };
            s.observe(c, "keller", &e).await.unwrap();
        }
        sqlx::query(
            "INSERT INTO research (event_id, url, state, next_at, changed_at, raw_hash, lineup) VALUES
                (1, '', 'done', '', '', 'a', 'Ada' || char(10) || 'Trafo Süd' || char(10) || 'Kabelbrand'),
                (2, '', 'done', '', '', 'b', 'Ada' || char(10) || 'Trafo Süd'),
                (3, '', 'done', '', '', 'c', 'Ada' || char(10) || 'Trafo Süd' || char(10) || 'Kabelbrand')",
        )
        .execute(&s.db)
        .await
        .unwrap();
        let sql = include_str!("../migrations/0054_slots_and_floors.sql");
        let update = &sql[sql.find("UPDATE research").unwrap()..];
        sqlx::raw_sql(update).execute(&s.db).await.unwrap();
        let sql = "SELECT late, raw_hash FROM research ORDER BY event_id";
        let all: Vec<(bool, String)> = sqlx::query_as(sql).fetch_all(&s.db).await.unwrap();
        let all: Vec<_> = all.iter().map(|(l, h)| (*l, h.as_str())).collect();
        assert_eq!(all, [(true, "-"), (false, "b"), (false, "c")]);
    }
}
