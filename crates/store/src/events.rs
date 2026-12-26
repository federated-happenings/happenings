//! Events, and the matching stage that is their only writer (AGENTS.md, rule 3).

use crate::{Result, Store, Venue};
use chrono::{DateTime, Duration, Utc};
use happenings_core::look::Look;
use happenings_core::matching::{self, Decision, Known};
use happenings_core::{EventCandidate, EventStatus, SchemaType};
use sqlx::FromRow;
use std::collections::HashMap;

#[derive(Debug, Clone, FromRow)]
pub struct EventRow {
    pub id: i64,
    pub title: String,
    #[sqlx(try_from = "String")]
    pub schema_type: DbType,
    pub start_date: DateTime<Utc>,
    pub end_date: Option<DateTime<Utc>>,
    pub all_day: bool,
    pub door_time: Option<DateTime<Utc>>,
    pub status: String,
    pub venue_id: String,
    pub description: Option<String>,
    pub url: Option<String>,
    pub ticket_url: Option<String>,
    pub price: Option<String>,
    pub previous_start: Option<DateTime<Utc>>,
    pub sequence: i64,
    /// A look of its own, from `event_look`. Use [`EventRow::look`].
    paper: Option<String>,
    ink: Option<String>,
    face: Option<String>,
    #[sqlx(skip)]
    pub artists: Vec<Artist>,
}

/// Lets unknown types from a newer version fall back to a plain event instead of failing.
#[derive(Debug, Clone, Copy)]
pub struct DbType(pub SchemaType);

impl From<String> for DbType {
    fn from(s: String) -> Self {
        DbType(s.parse().unwrap_or_default())
    }
}

/// Paper, ink and typeface.
pub type Colours<'a> = (&'a str, Option<&'a str>, Option<&'a str>);

/// Whose colours a sheet wears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wears<'a> {
    Own,
    Artist(&'a str),
    Venue,
}

impl EventRow {
    /// The event's own look, then the artist's, then the venue's (DESIGN.md, Guests). `None`: the
    /// house poster. `host` is the artist on whose page this hangs; their colours are the wall.
    pub fn look<'a>(
        &'a self,
        venue: Option<&'a Venue>,
        host: Option<i64>,
    ) -> Option<(Wears<'a>, Colours<'a>)> {
        fn of<'a>(
            who: Wears<'a>,
            paper: &'a Option<String>,
            ink: &'a Option<String>,
            face: &'a Option<String>,
        ) -> Option<(Wears<'a>, Colours<'a>)> {
            Some((who, (paper.as_deref()?, ink.as_deref(), face.as_deref())))
        }
        of(Wears::Own, &self.paper, &self.ink, &self.face)
            .or_else(|| {
                self.artists
                    .iter()
                    .filter(|a| Some(a.id) != host)
                    .find_map(|a| of(Wears::Artist(&a.name), &a.paper, &a.ink, &a.face))
            })
            .or_else(|| venue.and_then(|v| of(Wears::Venue, &v.paper, &v.ink, &v.face)))
    }

    pub fn kind(&self) -> SchemaType {
        self.schema_type.0
    }

    pub fn cancelled(&self) -> bool {
        self.status == EventStatus::Cancelled.as_str()
    }

    /// Exhibitions and everything else that lasts for days: shown until its end, not on a date.
    pub fn is_run(&self) -> bool {
        self.end_date
            .is_some_and(|e| e - self.start_date > Duration::hours(36))
    }

    pub fn ends(&self) -> DateTime<Utc> {
        self.end_date
            .unwrap_or(self.start_date + Duration::hours(if self.all_day { 24 } else { 3 }))
    }
}

#[derive(Debug, Clone, Default, PartialEq, FromRow)]
pub struct Artist {
    pub id: i64,
    pub name: String,
    pub url: Option<String>,
    pub paper: Option<String>,
    pub ink: Option<String>,
    pub face: Option<String>,
    /// Profiles elsewhere, one address per line.
    pub links: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct Observation {
    pub source: String,
    pub extractor: String,
    pub model: Option<String>,
    /// The instance that read it, if it was not this one.
    pub via: Option<String>,
    pub observed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct DedupeDecision {
    pub event_id: i64,
    pub title: String,
    pub candidate: String,
    pub decision: String,
    pub reason: String,
    pub decided_at: DateTime<Utc>,
}

/// What one candidate led to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    New,
    /// A second source for a known event.
    Merged,
    /// Date or status changed: people who answered need to know.
    Changed,
    Seen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Voice {
    /// May change everything.
    Lead,
    /// Another source of ours: fills gaps and may cancel.
    Second,
    /// Another instance, while we have a reading of our own: only fills gaps.
    Peer,
}

const EVENT: &str =
    "SELECT id, title, schema_type, start_date, end_date, all_day, door_time, status,
    venue_id, description, url, ticket_url, price, previous_start, sequence, paper, ink, face
    FROM event LEFT JOIN event_look ON event_id = id";

impl Store {
    /// Everything that has not ended yet, by date.
    pub async fn upcoming(&self, now: DateTime<Utc>) -> Result<Vec<EventRow>> {
        let sql = format!("{EVENT} WHERE start_date >= ? OR end_date >= ? ORDER BY start_date, id");
        let rows = sqlx::query_as(&sql)
            .bind(now - Duration::hours(24))
            .bind(now)
            .fetch_all(&self.db)
            .await?;
        let mut rows = self.with_artists(rows).await?;
        rows.retain(|e| e.ends() >= now);
        Ok(rows)
    }

    pub async fn event(&self, id: i64) -> Result<Option<EventRow>> {
        let sql = format!("{EVENT} WHERE id = ?");
        let row: Vec<EventRow> = sqlx::query_as(&sql).bind(id).fetch_all(&self.db).await?;
        Ok(self.with_artists(row).await?.pop())
    }

    async fn with_artists(&self, mut rows: Vec<EventRow>) -> Result<Vec<EventRow>> {
        #[derive(FromRow)]
        struct On {
            event_id: i64,
            #[sqlx(flatten)]
            artist: Artist,
        }
        // Upcoming events are the newest rows, so their ids lie close together.
        let first = rows.iter().map(|r| r.id).min().unwrap_or(0);
        let last = rows.iter().map(|r| r.id).max().unwrap_or(-1);
        let list: Vec<On> = sqlx::query_as(
            "SELECT ea.event_id, a.id, a.name, a.url, a.paper, a.ink, a.face, a.links FROM event_artist ea JOIN artist a ON a.id = ea.artist_id
             WHERE ea.event_id BETWEEN ? AND ? ORDER BY ea.event_id, ea.position",
        )
        .bind(first)
        .bind(last)
        .fetch_all(&self.db)
        .await?;
        let mut by_event: HashMap<i64, Vec<Artist>> = HashMap::new();
        for on in list {
            by_event.entry(on.event_id).or_default().push(on.artist);
        }
        for r in &mut rows {
            r.artists = by_event.remove(&r.id).unwrap_or_default();
        }
        Ok(rows)
    }

    pub async fn artist(&self, id: i64) -> Result<Option<Artist>> {
        Ok(
            sqlx::query_as(
                "SELECT id, name, url, paper, ink, face, links FROM artist WHERE id = ?",
            )
            .bind(id)
            .fetch_optional(&self.db)
            .await?,
        )
    }

    /// Where to find them: their website and profiles elsewhere.
    pub async fn set_artist_links(&self, id: i64, url: Option<&str>, links: &str) -> Result<()> {
        sqlx::query("UPDATE artist SET url = ?, links = ? WHERE id = ?")
            .bind(url)
            .bind(links)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn dress_artist(
        &self,
        id: i64,
        url: Option<&str>,
        look: Option<(&str, &str, &str)>,
    ) -> Result<()> {
        sqlx::query("UPDATE artist SET url = ?, paper = ?, ink = ?, face = ? WHERE id = ?")
            .bind(url)
            .bind(look.map(|l| l.0))
            .bind(look.map(|l| l.1))
            .bind(look.map(|l| l.2))
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Gives one event a look of its own. `None`: like artist or venue, whatever peers say.
    pub async fn dress_event(&self, id: i64, look: Option<Colours<'_>>) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO event_look (event_id, paper, ink, face) VALUES (?, ?, ?, ?)",
        )
        .bind(id)
        .bind(look.map(|l| l.0))
        .bind(look.and_then(|l| l.1))
        .bind(look.and_then(|l| l.2))
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// What a peer says about the look of the event it calls `uid`. Never replaces what was
    /// chosen here or came from somebody else first.
    pub async fn suggest_event_look(
        &self,
        channel: i64,
        uid: &str,
        look: Option<&Look>,
    ) -> Result<()> {
        let Some(look) = look else {
            sqlx::query(
                "DELETE FROM event_look WHERE channel_id = ?1 AND event_id =
                    (SELECT event_id FROM observation WHERE channel_id = ?1 AND source_uid = ?2)",
            )
            .bind(channel)
            .bind(uid)
            .execute(&self.db)
            .await?;
            return Ok(());
        };
        sqlx::query(
            "INSERT INTO event_look (event_id, channel_id, paper, ink, face)
             SELECT event_id, channel_id, ?3, ?4, ?5 FROM observation
                WHERE channel_id = ?1 AND source_uid = ?2
             ON CONFLICT (event_id) DO UPDATE
                SET paper = excluded.paper, ink = excluded.ink, face = excluded.face
                WHERE channel_id = excluded.channel_id",
        )
        .bind(channel)
        .bind(uid)
        .bind(&look.paper)
        .bind(&look.ink)
        .bind(&look.face)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Looks chosen here, by event. What peers chose is for them to pass on.
    pub async fn own_event_looks(&self) -> Result<HashMap<i64, Look>> {
        let rows: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
            "SELECT event_id, paper, ink, face FROM event_look
             WHERE channel_id IS NULL AND paper IS NOT NULL AND ink IS NOT NULL",
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, paper, ink, face)| (id, Look { paper, ink, face }))
            .collect())
    }

    pub async fn observations(&self, event: i64) -> Result<Vec<Observation>> {
        Ok(sqlx::query_as(
            "SELECT o.source, o.extractor, o.model, p.name AS via, o.observed_at FROM observation o
             JOIN channel c ON c.id = o.channel_id
             LEFT JOIN peer p ON c.kind = 'peer' AND p.url = c.url
             WHERE o.event_id = ? ORDER BY CASE c.kind WHEN 'peer' THEN 2 WHEN 'tour' THEN 1 ELSE 0 END, o.id",
        )
        .bind(event)
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn decisions(&self, limit: i64) -> Result<Vec<DedupeDecision>> {
        Ok(sqlx::query_as(
            "SELECT d.event_id, e.title, d.candidate, d.decision, d.reason, d.decided_at
             FROM dedupe_decision d JOIN event e ON e.id = d.event_id ORDER BY d.id DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&self.db)
        .await?)
    }

    /// Takes in one candidate: recognise it, or compare it with what is known, or add it.
    pub async fn observe(&self, channel: i64, venue: &str, c: &EventCandidate) -> Result<Outcome> {
        if let Some(uid) = &c.source_uid {
            let known: Option<i64> = sqlx::query_scalar(
                "SELECT event_id FROM observation WHERE channel_id = ? AND source_uid = ?",
            )
            .bind(channel)
            .bind(uid)
            .fetch_optional(&self.db)
            .await?;
            if let Some(id) = known {
                let voice = self.voice(channel, id).await?;
                let changed = self.update(id, c, voice).await?;
                self.record(channel, id, c).await?;
                return Ok(if changed {
                    Outcome::Changed
                } else {
                    Outcome::Seen
                });
            }
        }
        // Two entries of one source are two events, however similar they look.
        let known: Vec<(i64, String, DateTime<Utc>, bool, bool)> = sqlx::query_as(
            "SELECT id, title, start_date, all_day,
                EXISTS (SELECT 1 FROM observation o WHERE o.event_id = event.id AND o.channel_id = ?1) AS own
             FROM event WHERE venue_id = ?2 AND start_date BETWEEN ?3 AND ?4",
        )
        .bind(channel)
        .bind(venue)
        .bind(c.start_date - Duration::hours(26))
        .bind(c.start_date + Duration::hours(26))
        .fetch_all(&self.db)
        .await?;
        let known: Vec<Known> = known
            .into_iter()
            .filter(|k| !(k.4 && c.source_uid.is_some()))
            .map(|(id, title, start_date, all_day, _)| Known {
                id,
                title,
                start_date,
                all_day,
            })
            .collect();
        match matching::decide(c, &known) {
            Decision::Same { id, reason } => {
                self.record(channel, id, c).await?;
                let voice = self.voice(channel, id).await?;
                self.update(id, c, voice).await?;
                self.log_decision(id, c, "same", &reason).await?;
                Ok(Outcome::Merged)
            }
            Decision::Unclear { id, reason } => {
                self.log_decision(id, c, "unclear", &reason).await?;
                self.insert(channel, venue, c).await?;
                Ok(Outcome::New)
            }
            Decision::New => {
                self.insert(channel, venue, c).await?;
                Ok(Outcome::New)
            }
        }
    }

    async fn insert(&self, channel: i64, venue: &str, c: &EventCandidate) -> Result<()> {
        let now = Utc::now();
        let id = sqlx::query(
            "INSERT INTO event (title, schema_type, start_date, end_date, all_day, door_time, status,
                venue_id, description, url, ticket_url, price, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&c.title)
        .bind(c.schema_type.as_str())
        .bind(c.start_date)
        .bind(c.end_date)
        .bind(c.all_day)
        .bind(c.door_time)
        .bind(c.status.as_str())
        .bind(venue)
        .bind(&c.description)
        .bind(&c.url)
        .bind(&c.ticket_url)
        .bind(&c.price)
        .bind(now)
        .bind(now)
        .execute(&self.db)
        .await?
        .last_insert_rowid();
        self.add_artists(id, &c.performers).await?;
        self.record(channel, id, c).await
    }

    /// Who speaks here? The venue itself comes before a tour, a tour before peers, then the first source.
    async fn voice(&self, channel: i64, event: i64) -> Result<Voice> {
        let first: Option<i64> = sqlx::query_scalar(
            "SELECT o.channel_id FROM observation o JOIN channel c ON c.id = o.channel_id
             WHERE o.event_id = ? ORDER BY CASE c.kind WHEN 'peer' THEN 2 WHEN 'tour' THEN 1 ELSE 0 END, o.id LIMIT 1",
        )
        .bind(event)
        .fetch_optional(&self.db)
        .await?;
        if first == Some(channel) {
            return Ok(Voice::Lead);
        }
        let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM channel WHERE id = ?")
            .bind(channel)
            .fetch_optional(&self.db)
            .await?;
        Ok(match kind.as_deref() {
            Some(crate::PEER) => Voice::Peer,
            _ => Voice::Second,
        })
    }

    async fn update(&self, id: i64, c: &EventCandidate, voice: Voice) -> Result<bool> {
        let owner = voice == Voice::Lead;
        let Some(old) = self.event(id).await? else {
            return Ok(false);
        };
        // Learning the time of a day we knew is not a new date.
        let refined = old.all_day
            && !c.all_day
            && matching::same_day((old.start_date, true), (c.start_date, false));
        let moved = owner && old.start_date != c.start_date && !refined;
        let cancelled =
            voice != Voice::Peer && c.status == EventStatus::Cancelled && !old.cancelled();
        let revived = owner && c.status == EventStatus::Scheduled && old.cancelled();
        let changed = moved || cancelled || revived;
        let kind = if owner && c.schema_type != SchemaType::Event || old.kind() == SchemaType::Event
        {
            c.schema_type
        } else {
            old.kind()
        };
        fn pick<T: Clone>(owner: bool, new: &Option<T>, old: &Option<T>) -> Option<T> {
            if owner {
                new.clone().or(old.clone())
            } else {
                old.clone().or(new.clone())
            }
        }
        let status = if cancelled {
            c.status.as_str()
        } else if revived {
            "scheduled"
        } else {
            &old.status
        };
        sqlx::query(
            "UPDATE event SET title = ?, schema_type = ?, start_date = ?, end_date = ?, all_day = ?,
                door_time = ?, status = ?, description = ?, url = ?, ticket_url = ?, price = ?,
                previous_start = ?, sequence = sequence + ?, updated_at = ? WHERE id = ?",
        )
        .bind(if owner { &c.title } else { &old.title })
        .bind(kind.as_str())
        .bind(if owner { c.start_date } else { old.start_date })
        .bind(pick(owner, &c.end_date, &old.end_date.filter(|_| !moved)))
        .bind(if owner { c.all_day } else { old.all_day })
        .bind(pick(owner, &c.door_time, &old.door_time.filter(|_| !moved)))
        .bind(status)
        .bind(pick(owner, &c.description, &old.description))
        .bind(pick(owner, &c.url, &old.url))
        .bind(pick(owner, &c.ticket_url, &old.ticket_url))
        .bind(pick(owner, &c.price, &old.price))
        .bind(if moved { Some(old.start_date) } else { old.previous_start })
        .bind(i64::from(changed))
        .bind(Utc::now())
        .bind(id)
        .execute(&self.db)
        .await?;
        self.add_artists(id, &c.performers).await?;
        if moved {
            // The new date may not suit anyone who said yes to the old one (DESIGN.md).
            sqlx::query("DELETE FROM feedback WHERE event_id = ? AND answer IN ('yes', 'maybe')")
                .bind(id)
                .execute(&self.db)
                .await?;
        }
        Ok(changed)
    }

    async fn add_artists(&self, event: i64, names: &[String]) -> Result<()> {
        for (i, name) in names.iter().enumerate() {
            sqlx::query("INSERT INTO artist (name) VALUES (?) ON CONFLICT DO NOTHING")
                .bind(name)
                .execute(&self.db)
                .await?;
            sqlx::query(
                "INSERT INTO event_artist (event_id, artist_id, position)
                 SELECT ?, id, ? FROM artist WHERE name = ? COLLATE NOCASE ON CONFLICT DO NOTHING",
            )
            .bind(event)
            .bind(i as i64)
            .bind(name)
            .execute(&self.db)
            .await?;
        }
        Ok(())
    }

    async fn record(&self, channel: i64, event: i64, c: &EventCandidate) -> Result<()> {
        sqlx::query(
            "INSERT INTO observation (channel_id, event_id, source_uid, source, extractor, model,
                raw_hash, extract_json, observed_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (channel_id, event_id) DO UPDATE SET source_uid = excluded.source_uid,
                source = excluded.source, extractor = excluded.extractor, model = excluded.model,
                raw_hash = excluded.raw_hash, extract_json = excluded.extract_json,
                observed_at = excluded.observed_at",
        )
        .bind(channel)
        .bind(event)
        .bind(&c.source_uid)
        .bind(&c.provenance.source)
        .bind(&c.provenance.extractor)
        .bind(&c.provenance.model)
        .bind(&c.provenance.raw_hash)
        .bind(serde_json::to_string(c)?)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    async fn log_decision(
        &self,
        event: i64,
        c: &EventCandidate,
        what: &str,
        why: &str,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO dedupe_decision (event_id, candidate, decision, decided_by, reason, decided_at)
             VALUES (?, ?, ?, 'rules', ?, ?)",
        )
        .bind(event)
        .bind(&c.title)
        .bind(what)
        .bind(why)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Venue;
    use happenings_core::Answer;

    async fn store() -> (Store, i64, i64) {
        let s = Store::in_memory().await.unwrap();
        let v = Venue {
            id: "hof".into(),
            name: "Hof 12".into(),
            ..Venue::default()
        };
        s.save_venue(&v).await.unwrap();
        let a = s
            .add_channel("hof", "https://a.example", "web", 72)
            .await
            .unwrap();
        let b = s
            .add_channel("hof", "https://b.example", "web", 72)
            .await
            .unwrap();
        (s, a, b)
    }

    fn candidate(uid: &str, title: &str, hours: i64) -> EventCandidate {
        let start = Utc::now() + Duration::hours(hours);
        EventCandidate {
            source_uid: Some(uid.into()),
            ..EventCandidate::new(title, start)
        }
    }

    #[tokio::test]
    async fn two_sources_become_one_event_with_two_observations() {
        let (s, a, b) = store().await;
        let first = candidate("1", "Lotte Fluss", 48);
        let second = EventCandidate {
            price: Some("12 €".into()),
            ..candidate("x", "LOTTE FLUSS (Folk)", 48)
        };
        assert_eq!(s.observe(a, "hof", &first).await.unwrap(), Outcome::New);
        assert_eq!(s.observe(b, "hof", &second).await.unwrap(), Outcome::Merged);
        let events = s.upcoming(Utc::now()).await.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0].title, "Lotte Fluss",
            "the first source keeps the title"
        );
        assert_eq!(
            events[0].price.as_deref(),
            Some("12 €"),
            "the second fills the gap"
        );
        assert_eq!(s.observations(events[0].id).await.unwrap().len(), 2);
        assert_eq!(s.decisions(10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn two_shows_of_one_source_stay_two() {
        let (s, a, _) = store().await;
        s.observe(a, "hof", &candidate("1", "Kindertheater", 48))
            .await
            .unwrap();
        s.observe(a, "hof", &candidate("2", "Kindertheater", 51))
            .await
            .unwrap();
        assert_eq!(s.upcoming(Utc::now()).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_new_date_reopens_the_answer() {
        let (s, a, _) = store().await;
        let owner = s.create_profile("Ich", true).await.unwrap();
        let c = candidate("1", "Plattenabend", 48);
        s.observe(a, "hof", &c).await.unwrap();
        let id = s.upcoming(Utc::now()).await.unwrap()[0].id;
        s.answer(owner.id, id, Answer::Yes, "web").await.unwrap();
        assert_eq!(s.observe(a, "hof", &c).await.unwrap(), Outcome::Seen);
        assert_eq!(s.answers(owner.id).await.unwrap()[&id], Answer::Yes);

        let moved = EventCandidate {
            start_date: c.start_date + Duration::days(1),
            ..c.clone()
        };
        assert_eq!(s.observe(a, "hof", &moved).await.unwrap(), Outcome::Changed);
        let e = s.event(id).await.unwrap().unwrap();
        assert_eq!(e.sequence, 1);
        assert_eq!(
            e.previous_start.unwrap().timestamp(),
            c.start_date.timestamp()
        );
        assert!(s.answers(owner.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn channels_wait_for_their_interval() {
        let (s, a, _) = store().await;
        let now = Utc::now();
        assert_eq!(s.due_channels(now).await.unwrap().len(), 2);
        let read = crate::RunResult::Read {
            extractor: "ical".into(),
            raw_hash: "h".into(),
            feed_url: None,
            pages: None,
        };
        s.finish_run(a, &read).await.unwrap();
        assert_eq!(s.due_channels(now).await.unwrap().len(), 1);
        assert_eq!(
            s.due_channels(now + Duration::hours(73))
                .await
                .unwrap()
                .len(),
            2
        );
        s.finish_run(a, &crate::RunResult::Failed("kaputt".into()))
            .await
            .unwrap();
        assert_eq!(
            s.due_channels(now + Duration::hours(7))
                .await
                .unwrap()
                .len(),
            2,
            "retry sooner"
        );
    }
}
