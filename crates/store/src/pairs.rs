//! Matching stage 2: pairs of stored events that may be one, and making them one or two again
//! (ADR 0032). Whoever calls [`Store::merge`] or [`Store::split`] must be alone with matching.

use crate::events::{sales_json, Voice};
use crate::{EventRow, Result, Store, Venue};
use chrono::{DateTime, Duration, Utc};
use happenings_core::matching::{self, Side};
use happenings_core::EventCandidate;
use sqlx::FromRow;
use std::collections::{HashMap, HashSet};

/// Two places this close may be two names for one, in degrees: about 150 metres.
const NEXT_DOOR: (f64, f64) = (0.0014, 0.0022);

/// `decided_by` when it was no model.
pub const PERSON: &str = "person";

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Pair {
    pub a: i64,
    pub b: i64,
    /// `open`, `unsure` (a person has to say) or `two`.
    pub state: String,
    pub reason: String,
    /// What the model said.
    pub note: String,
    pub decided_by: Option<String>,
    pub tries: i64,
    pub next_at: DateTime<Utc>,
}

fn ordered(a: i64, b: i64) -> (i64, i64) {
    (a.min(b), a.max(b))
}

impl Store {
    /// Compares all upcoming events and notes which may be one. What a source tells apart is
    /// apart, unless nearly everything is the same. A recipe names the entries of a page anew, so
    /// what a model has read there before counts as another source. Pairs that were decided stay; open ones that do not look alike any more go.
    pub async fn find_pairs(&self, now: DateTime<Utc>) -> Result<usize> {
        let events = self.upcoming(now).await?;
        let mut told: HashMap<i64, HashSet<(i64, bool)>> = HashMap::new();
        let rows: Vec<(i64, i64, bool)> = sqlx::query_as(
            "SELECT event_id, channel_id, extractor = 'recipe' FROM observation WHERE NOT echo",
        )
        .fetch_all(&self.db)
        .await?;
        for (event, channel, recipe) in rows {
            told.entry(event).or_default().insert((channel, recipe));
        }
        let venues: HashMap<String, Venue> = self
            .venues()
            .await?
            .into_iter()
            .map(|v| (v.id.clone(), v))
            .collect();
        let near = |a: &str, b: &str| {
            let (Some(a), Some(b)) = (venues.get(a), venues.get(b)) else {
                return false;
            };
            let next_door = a.point().zip(b.point()).is_some_and(|(a, b)| {
                (a.lat - b.lat).abs() < NEXT_DOOR.0 && (a.lon - b.lon).abs() < NEXT_DOOR.1
            });
            next_door || a.is_same_as(b)
        };
        let one_source = |a: &EventRow, b: &EventRow| match (told.get(&a.id), told.get(&b.id)) {
            (Some(a), Some(b)) => !a.is_disjoint(b),
            _ => true,
        };
        let names: Vec<Vec<String>> = events
            .iter()
            .map(|e| e.artists.iter().map(|a| a.name.clone()).collect())
            .collect();
        let side = |i: usize| Side {
            title: &events[i].title,
            start_date: events[i].start_date,
            end_date: events[i].end_date,
            all_day: events[i].all_day,
            performers: &names[i],
        };
        let mut found = HashMap::new();
        for (i, a) in events.iter().enumerate() {
            for (j, b) in events.iter().enumerate().skip(i + 1) {
                // By date, so nothing after this one is on the same day. Runs overlap for long.
                if !a.is_run() && b.start_date - a.start_date > Duration::hours(26) {
                    break;
                }
                let same = a.venue_id == b.venue_id;
                if !(same || near(&a.venue_id, &b.venue_id)) {
                    continue;
                }
                let why = match one_source(a, b) {
                    true if same => matching::listed_twice(side(i), side(j)),
                    true => None,
                    false => matching::suspicion(side(i), side(j), same),
                };
                if let Some(why) = why {
                    found.insert(ordered(a.id, b.id), why);
                }
            }
        }
        let known: Vec<(i64, i64, String)> = sqlx::query_as("SELECT a, b, state FROM pair")
            .fetch_all(&self.db)
            .await?;
        for (a, b, state) in known {
            if found.remove(&(a, b)).is_none() && state != "two" {
                self.forget_pair(a, b).await?;
            }
        }
        for ((a, b), why) in &found {
            sqlx::query("INSERT INTO pair (a, b, reason, next_at) VALUES (?, ?, ?, ?)")
                .bind(a)
                .bind(b)
                .bind(why)
                .bind(now)
                .execute(&self.db)
                .await?;
        }
        Ok(found.len())
    }

    async fn forget_pair(&self, a: i64, b: i64) -> Result<()> {
        sqlx::query("DELETE FROM pair WHERE a = ? AND b = ?")
            .bind(a)
            .bind(b)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Pairs nobody has decided yet, the soonest first.
    pub async fn open_pairs(&self) -> Result<Vec<Pair>> {
        Ok(sqlx::query_as(
            "SELECT p.* FROM pair p JOIN event e ON e.id = p.a
             WHERE p.state != 'two' ORDER BY e.start_date, p.a, p.b",
        )
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn pair(&self, a: i64, b: i64) -> Result<Option<Pair>> {
        let (a, b) = ordered(a, b);
        Ok(sqlx::query_as("SELECT * FROM pair WHERE a = ? AND b = ?")
            .bind(a)
            .bind(b)
            .fetch_optional(&self.db)
            .await?)
    }

    /// Not decided, but something has changed: asked again later, or left to a person.
    pub async fn save_pair(&self, p: &Pair) -> Result<()> {
        sqlx::query(
            "UPDATE pair SET state = ?, note = ?, decided_by = ?, tries = ?, next_at = ?
             WHERE a = ? AND b = ?",
        )
        .bind(&p.state)
        .bind(&p.note)
        .bind(&p.decided_by)
        .bind(p.tries)
        .bind(p.next_at)
        .bind(p.a)
        .bind(p.b)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// These are two events, and nobody asks again.
    pub async fn keep_apart(&self, a: i64, b: i64, who: &str, why: &str) -> Result<()> {
        let (a, b) = ordered(a, b);
        let (Some(_), Some(other)) = (self.any_event(a).await?, self.any_event(b).await?) else {
            return Ok(());
        };
        if a == b {
            return Ok(());
        }
        self.set_apart(a, b, who, why).await?;
        self.log_decision(a, &other.title, "two", who, why).await
    }

    async fn set_apart(&self, a: i64, b: i64, who: &str, why: &str) -> Result<()> {
        let (a, b) = ordered(a, b);
        sqlx::query(
            "INSERT INTO pair (a, b, state, reason, note, decided_by, next_at)
             VALUES (?1, ?2, 'two', '', ?3, ?4, ?5)
             ON CONFLICT (a, b) DO UPDATE SET state = 'two', note = ?3, decided_by = ?4",
        )
        .bind(a)
        .bind(b)
        .bind(why)
        .bind(who)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Makes one event of two and returns which one is left. It has all sources of both, and
    /// what people said about either. `None`: one is gone or private.
    pub async fn merge(&self, a: i64, b: i64, who: &str, why: &str) -> Result<Option<i64>> {
        let (Some(x), Some(y)) = (self.event(a).await?, self.event(b).await?) else {
            return Ok(None);
        };
        if a == b {
            return Ok(None);
        }
        // Calendars know an event by its number, so the one they know stays.
        let invited = |id: i64| {
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM invitation WHERE event_id = ? AND NOT cancelled",
            )
            .bind(id)
            .fetch_one(&self.db)
        };
        let (of_x, of_y) = (invited(a).await?, invited(b).await?);
        let stays = of_x > of_y || (of_x == of_y && a < b);
        let (keep, gone) = if stays { (x, y) } else { (y, x) };
        let read = [self.research(keep.id).await?, self.research(gone.id).await?];

        let mut tx = self.db.begin().await?;
        // Two entries of one source: the one that leads the event that stays has the say, unless
        // only the other one links to a page of that day.
        let off = |e: &EventRow| {
            let url = e.url.as_deref();
            url.map(|u| matching::links_to_another_day(u, e.start_date))
        };
        // Or it is the one the source is read by now: nothing new comes of the other.
        let newer: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM observation k JOIN observation g ON g.channel_id = k.channel_id
             WHERE k.event_id = ?1 AND g.event_id = ?2 AND NOT k.echo AND NOT g.echo
                AND (k.extractor = 'recipe') != (g.extractor = 'recipe')
                AND g.observed_at > k.observed_at)",
        )
        .bind(keep.id)
        .bind(gone.id)
        .fetch_one(&mut *tx)
        .await?;
        let better = newer || off(&keep) == Some(true) && off(&gone) == Some(false);
        let (says, echoes) = if better {
            (&gone, &keep)
        } else {
            (&keep, &gone)
        };
        sqlx::query(
            "UPDATE observation SET echo = 1 WHERE event_id = ?2 AND channel_id IN
                (SELECT channel_id FROM observation WHERE event_id = ?1)",
        )
        .bind(says.id)
        .bind(echoes.id)
        .execute(&mut *tx)
        .await?;
        for sql in [
            "UPDATE observation SET event_id = ?1, was = coalesce(was, ?2) WHERE event_id = ?2",
            // It is the same evening, so every answer stands. The later one of a person counts.
            "INSERT INTO feedback (profile_id, event_id, answer, channel, answered_at)
                SELECT profile_id, ?1, answer, channel, answered_at FROM feedback WHERE event_id = ?2
                ON CONFLICT (profile_id, event_id) DO UPDATE SET answer = excluded.answer,
                    channel = excluded.channel, answered_at = excluded.answered_at
                    WHERE excluded.answered_at > feedback.answered_at",
            "UPDATE OR IGNORE purchase SET event_id = ?1 WHERE event_id = ?2",
            "UPDATE OR IGNORE discreet SET event_id = ?1 WHERE event_id = ?2",
            "UPDATE OR IGNORE headcount SET event_id = ?1 WHERE event_id = ?2",
            "UPDATE OR IGNORE seen SET event_id = ?1 WHERE event_id = ?2",
            "UPDATE OR IGNORE saw SET event_id = ?1 WHERE event_id = ?2",
            "UPDATE OR IGNORE event_look SET event_id = ?1 WHERE event_id = ?2",
            "UPDATE OR IGNORE event_genres SET event_id = ?1 WHERE event_id = ?2",
            "UPDATE dedupe_decision SET event_id = ?1 WHERE event_id = ?2",
            "INSERT OR IGNORE INTO pair (a, b, state, reason, note, decided_by, tries, next_at)
                SELECT min(?1, other), max(?1, other), state, reason, note, decided_by, tries, next_at
                FROM (SELECT *, CASE a WHEN ?2 THEN b ELSE a END AS other FROM pair WHERE a = ?2 OR b = ?2)
                WHERE other != ?1",
            "UPDATE event SET profile_id = coalesce(profile_id,
                (SELECT profile_id FROM event WHERE id = ?2)) WHERE id = ?1",
            "UPDATE merged SET event_id = ?1 WHERE event_id = ?2",
            "INSERT OR REPLACE INTO merged (old_id, event_id) VALUES (?2, ?1)",
            "DELETE FROM event WHERE id = ?2 AND ?1 != ?2",
        ] {
            sqlx::query(sql)
                .bind(keep.id)
                .bind(gone.id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;

        let began = (keep.is_run() && gone.is_run()).then(|| keep.start_date.min(gone.start_date));
        self.refill(&keep, began).await?;
        // What was found out on the page the event links to now.
        let url = self.any_event(keep.id).await?.and_then(|e| e.url);
        let fits = read.into_iter().flatten();
        let mut fits = fits.filter(|r| r.state == "done" && Some(&r.url) == url.as_ref());
        if let Some(mut r) = fits.next() {
            r.event_id = keep.id;
            self.save_research(&r).await?;
            let names: Vec<String> = r.lineup.lines().map(str::to_owned).collect();
            self.learn_lineup(keep.id, &names).await?;
        }
        // The log shows the title it has now, so this is the other one.
        let now = self.any_event(keep.id).await?.map(|e| e.title);
        let other = [&gone.title, &keep.title]
            .into_iter()
            .find(|t| Some(*t) != now.as_ref());
        let other = other.unwrap_or(&gone.title);
        self.log_decision(keep.id, other, "same", who, why).await?;
        self.tidy_places().await?;
        Ok(Some(keep.id))
    }

    /// Takes one source out of an event and makes an event of its own of what it said. An event
    /// that was merged comes back under its old number. Returns the event that has the source
    /// now. `None`: there is no such source, or it is the only one.
    pub async fn split(&self, event: i64, observation: i64, who: &str) -> Result<Option<i64>> {
        #[derive(Clone, FromRow)]
        struct Told {
            id: i64,
            was: Option<i64>,
            extract_json: String,
            venue_id: String,
            kind: String,
        }
        let Some(old) = self.event(event).await? else {
            return Ok(None);
        };
        let all: Vec<Told> = sqlx::query_as(
            "SELECT o.id, o.was, o.extract_json, c.venue_id, c.kind
             FROM observation o JOIN channel c ON c.id = o.channel_id WHERE o.event_id = ?",
        )
        .bind(event)
        .fetch_all(&self.db)
        .await?;
        let (mut goes, mut stays): (Vec<Told>, Vec<Told>) =
            all.into_iter().partition(|t| t.id == observation);
        let (Some(told), Some(other)) = (goes.first().cloned(), stays.first().cloned()) else {
            return Ok(None);
        };
        // This source was here first and the others came with one merger: then they leave.
        let back = told.was.is_none() && other.was.is_some();
        // The number, and with it what people answered, stays with the day.
        let c: EventCandidate = serde_json::from_str(&told.extract_json)?;
        let day = matching::same_day((old.start_date, old.all_day), (c.start_date, c.all_day));
        let turned = back && day && stays.iter().all(|t| t.was == other.was);
        if turned {
            std::mem::swap(&mut goes, &mut stays);
        }
        let first = if turned { &other } else { &told };
        let number = first
            .was
            .filter(|_| stays.iter().all(|t| t.was != first.was));
        // Whoever entered it by hand keeps what they entered.
        let by_hand = |list: &[Told]| list.iter().any(|t| t.kind == crate::HAND);
        let owner = old
            .profile_id
            .filter(|_| by_hand(&goes) && !by_hand(&stays));
        let c: EventCandidate = serde_json::from_str(&first.extract_json)?;
        let new = self.create(number, &first.venue_id, &c, owner).await?;
        for t in &goes {
            sqlx::query("UPDATE observation SET event_id = ?, was = NULL WHERE id = ?")
                .bind(new)
                .bind(t.id)
                .execute(&self.db)
                .await?;
        }
        sqlx::query("DELETE FROM merged WHERE old_id = ?")
            .bind(new)
            .execute(&self.db)
            .await?;
        if owner.is_some() {
            sqlx::query("UPDATE event SET profile_id = NULL WHERE id = ?")
                .bind(event)
                .execute(&self.db)
                .await?;
        }
        for (id, before) in [(event, Some(old)), (new, self.any_event(new).await?)] {
            self.answer_for_echoes(id).await?;
            if let Some(before) = before {
                self.refill(&before, None).await?;
            }
        }
        let now = [self.any_event(event).await?, self.any_event(new).await?];
        if let [Some(a), Some(b)] = now {
            self.never_was_on(a.id, b.start_date).await?;
            self.never_was_on(b.id, a.start_date).await?;
        }
        self.set_apart(event, new, who, "").await?;
        let title = self.any_event(new).await?.map(|e| e.title);
        self.log_decision(event, &title.unwrap_or(c.title), "split", who, "")
            .await?;
        Ok(Some(if turned { event } else { new }))
    }

    /// If the entry of a source that had the say is gone, its next one has it.
    pub(crate) async fn answer_for_echoes(&self, event: i64) -> Result<()> {
        sqlx::query(
            "UPDATE observation SET echo = 0 WHERE event_id = ?1 AND id IN
                (SELECT min(id) FROM observation WHERE event_id = ?1
                 GROUP BY channel_id HAVING min(echo) = 1)",
        )
        .bind(event)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Writes an event anew from what its sources said last, as if they had come one after the
    /// other. `old` is how it was before; `began` the first day of a run.
    pub(crate) async fn refill(&self, old: &EventRow, began: Option<DateTime<Utc>>) -> Result<()> {
        let id = old.id;
        let told: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT c.id, c.venue_id, o.extract_json FROM observation o
             JOIN channel c ON c.id = o.channel_id WHERE o.event_id = ? AND NOT o.echo
             ORDER BY CASE c.kind WHEN 'peer' THEN 2 WHEN 'tour' THEN 1 WHEN 'hand' THEN 1 ELSE 0 END, o.id",
        )
        .bind(id)
        .fetch_all(&self.db)
        .await?;
        let mut told = told.into_iter();
        let Some((_, venue, json)) = told.next() else {
            return Ok(());
        };
        let lead: EventCandidate = serde_json::from_str(&json)?;
        // It is in a house of that venue already.
        let house = self.venue(&old.venue_id).await?;
        let housed = house.is_some_and(|h| h.part_of.as_ref() == Some(&venue));
        let venue = if housed { old.venue_id.clone() } else { venue };
        // Pages of exhibitions often say "from today", so what we knew counts.
        let run = old.is_run() && matching::is_run(lead.start_date, lead.end_date);
        let start = if run {
            began.unwrap_or(old.start_date)
        } else {
            lead.start_date
        };
        // Calendars hear of another time or place, but it is not a new date.
        let other = start != old.start_date || venue != old.venue_id;
        sqlx::query(
            "UPDATE event SET title = ?, schema_type = ?, start_date = ?, end_date = ?, all_day = ?,
                door_time = ?, status = ?, venue_id = ?, description = ?, url = ?, ticket_url = ?,
                price = ?, visibility = ?, sales = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&lead.title)
        .bind(lead.schema_type.as_str())
        .bind(start)
        .bind(lead.end_date)
        .bind(lead.all_day)
        .bind(lead.door_time)
        .bind(lead.status.as_str())
        .bind(&venue)
        .bind(&lead.description)
        .bind(&lead.url)
        .bind(&lead.ticket_url)
        .bind(&lead.price)
        .bind(lead.visibility.as_str())
        .bind(sales_json(&lead)?)
        .bind(Utc::now())
        .bind(id)
        .execute(&self.db)
        .await?;
        sqlx::query("DELETE FROM event_artist WHERE event_id = ?")
            .bind(id)
            .execute(&self.db)
            .await?;
        self.add_artists(id, &lead.performers).await?;
        for (channel, _, json) in told {
            let voice = self.voice(channel, id).await?;
            debug_assert!(voice != Voice::Lead);
            self.update(id, &serde_json::from_str(&json)?, voice)
                .await?;
        }
        let url = self.any_event(id).await?.and_then(|e| e.url);
        let read = self.research(id).await?;
        if let Some(r) = read.filter(|r| r.state == "done" && Some(&r.url) == url.as_ref()) {
            let names: Vec<String> = r.lineup.lines().map(str::to_owned).collect();
            self.learn_lineup(id, &names).await?;
        }
        sqlx::query(
            "UPDATE event SET sequence = ?1 + (?2 OR status != ?3), previous_start = ?4 WHERE id = ?5",
        )
        .bind(old.sequence)
        .bind(other)
        .bind(&old.status)
        .bind(old.previous_start)
        .bind(id)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Which event an old number leads to, if it went into another one.
    pub async fn merged_into(&self, old: i64) -> Result<Option<i64>> {
        Ok(
            sqlx::query_scalar("SELECT event_id FROM merged WHERE old_id = ?")
                .bind(old)
                .fetch_optional(&self.db)
                .await?,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Outcome, Venue};
    use happenings_core::{Answer, Visibility};

    /// Three sources of one venue, and one next door.
    async fn store() -> (Store, [i64; 4]) {
        let s = Store::in_memory().await.unwrap();
        for (id, lat) in [("hof", 51.2500), ("saal", 51.2505)] {
            let v = Venue {
                id: id.into(),
                name: id.into(),
                lat: Some(lat),
                lon: Some(7.15),
                ..Venue::default()
            };
            s.save_venue(&v).await.unwrap();
        }
        let mut channels = [0; 4];
        for (i, venue) in ["hof", "hof", "hof", "saal"].iter().enumerate() {
            let url = format!("https://{i}.example");
            channels[i] = s.add_channel(venue, &url, "web", 72).await.unwrap();
        }
        (s, channels)
    }

    fn told(uid: &str, title: &str, hours: i64) -> EventCandidate {
        let day = Utc::now().date_naive().and_hms_opt(18, 0, 0).unwrap();
        EventCandidate {
            source_uid: Some(uid.into()),
            ..EventCandidate::new(title, day.and_utc() + Duration::hours(hours))
        }
    }

    async fn titles(s: &Store) -> Vec<String> {
        let all = s.upcoming(Utc::now()).await.unwrap();
        all.into_iter().map(|e| e.title).collect()
    }

    #[tokio::test]
    async fn finds_what_may_be_one_and_forgets_what_is_not_any_more() {
        let (s, [a, b, _, next_door]) = store().await;
        s.observe(a, "hof", &told("1", "Quizabend", 48))
            .await
            .unwrap();
        s.observe(a, "hof", &told("2", "Quizabend Finale", 49))
            .await
            .unwrap();
        s.observe(b, "hof", &told("x", "Rateabend", 48))
            .await
            .unwrap();
        s.observe(next_door, "saal", &told("s", "Quizabend", 48))
            .await
            .unwrap();
        assert_eq!(s.find_pairs(Utc::now()).await.unwrap(), 2);
        assert_eq!(s.find_pairs(Utc::now()).await.unwrap(), 0, "only once");
        let pairs = s.open_pairs().await.unwrap();
        // One source told 1 and 2 apart, and 2 starts too late to be the other one's.
        let ids: Vec<_> = pairs.iter().map(|p| (p.a, p.b)).collect();
        assert_eq!(ids, [(1, 3), (1, 4)]);

        s.keep_apart(4, 1, PERSON, "").await.unwrap();
        s.observe(b, "hof", &told("x", "Rateabend", 51))
            .await
            .unwrap();
        s.find_pairs(Utc::now()).await.unwrap();
        assert!(s.open_pairs().await.unwrap().is_empty());
        assert_eq!(s.pair(1, 4).await.unwrap().unwrap().state, "two");
    }

    #[tokio::test]
    async fn one_of_two_and_two_again() {
        let (s, [a, b, ..]) = store().await;
        let me = s.create_profile("Ich", true).await.unwrap().id;
        let you = s.create_profile("Du", false).await.unwrap().id;
        let quiz = EventCandidate {
            performers: vec!["Quizmaster".into()],
            ..told("1", "Kneipenquiz", 48)
        };
        let guess = EventCandidate {
            price: Some("3 €".into()),
            performers: vec!["Ratefuchs".into()],
            ..told("x", "Großes Raten", 49)
        };
        s.observe(a, "hof", &quiz).await.unwrap();
        s.observe(b, "hof", &guess).await.unwrap();
        s.answer(me, 2, Answer::Yes, "web").await.unwrap();
        s.answer(you, 1, Answer::Maybe, "web").await.unwrap();
        s.record_invitation(me, 2, 0, false, false).await.unwrap();

        // Two is in a calendar, so it stays, but the first source leads.
        let kept = s.merge(1, 2, "m-8b", "dasselbe Quiz").await.unwrap();
        assert_eq!(kept, Some(2));
        let e = s.event(2).await.unwrap().unwrap();
        assert_eq!(
            (&*e.title, e.price.as_deref()),
            ("Kneipenquiz", Some("3 €"))
        );
        assert_eq!(e.artists.len(), 2);
        assert_eq!(s.answers(me).await.unwrap()[&2], Answer::Yes);
        assert_eq!(s.answers(you).await.unwrap()[&2], Answer::Maybe);
        assert_eq!(s.merged_into(1).await.unwrap(), Some(2));
        let log = &s.decisions(9).await.unwrap()[0];
        assert_eq!((&*log.decision, &*log.decided_by), ("same", "m-8b"));

        // Both are recognised when they are read again.
        for (c, told) in [(a, &quiz), (b, &guess)] {
            assert_eq!(s.observe(c, "hof", told).await.unwrap(), Outcome::Seen);
        }
        let seen = s.observations(2).await.unwrap();
        assert_eq!(seen.len(), 2);

        let other = seen.iter().find(|o| o.id != seen[0].id).unwrap().id;
        // The first one comes back under its number, and the second is what it was.
        let has = s.split(2, other, PERSON).await.unwrap().unwrap();
        assert_eq!(has, 2);
        assert_eq!(s.merged_into(1).await.unwrap(), None);
        let new = 1;
        let (e, n) = (
            s.event(2).await.unwrap().unwrap(),
            s.event(new).await.unwrap().unwrap(),
        );
        assert_eq!((&*e.title, &*n.title), ("Großes Raten", "Kneipenquiz"));
        assert_eq!((e.artists.len(), n.artists.len()), (1, 1));
        assert!(e.price.is_some() != n.price.is_some());
        assert_eq!(s.split(2, other, PERSON).await.unwrap(), None);
        s.find_pairs(Utc::now()).await.unwrap();
        assert!(
            s.open_pairs().await.unwrap().is_empty(),
            "nobody asks again"
        );
        for (c, told) in [(a, &quiz), (b, &guess)] {
            assert_eq!(s.observe(c, "hof", told).await.unwrap(), Outcome::Seen);
        }
        assert_eq!(s.upcoming(Utc::now()).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn sources_without_names_for_their_entries_know_a_merged_event() {
        let (s, [a, b, c, _]) = store().await;
        let nameless = |title: &str, hours| EventCandidate {
            source_uid: None,
            ..told("", title, hours)
        };
        let (quiz, guess) = (nameless("Kneipenquiz", 48), nameless("Großes Raten", 49));
        s.observe(a, "hof", &quiz).await.unwrap();
        s.observe(b, "hof", &guess).await.unwrap();
        s.merge(1, 2, PERSON, "").await.unwrap();
        s.observe(b, "hof", &guess).await.unwrap();
        s.observe(c, "hof", &nameless("Großes Raten!", 49))
            .await
            .unwrap();
        assert_eq!(titles(&s).await, ["Kneipenquiz"]);
        assert_eq!(s.observations(1).await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn a_source_that_lists_it_twice_keeps_its_first_entry() {
        for named in [true, false] {
            let (s, [a, ..]) = store().await;
            let mut highlight = told("h", "Lotte Fluss live!", 48);
            let mut programme = told("p", "Folk im Hof", 49);
            if !named {
                (highlight.source_uid, programme.source_uid) = (None, None);
            }
            for c in [&highlight, &programme] {
                s.observe(a, "hof", c).await.unwrap();
            }
            assert_eq!(s.find_pairs(Utc::now()).await.unwrap(), 0);
            s.merge(1, 2, PERSON, "").await.unwrap();
            for c in [&highlight, &programme, &highlight] {
                assert_ne!(s.observe(a, "hof", c).await.unwrap(), Outcome::New);
                assert_eq!(titles(&s).await, ["Lotte Fluss live!"], "named: {named}");
            }
            assert_eq!(s.event(1).await.unwrap().unwrap().sequence, 0);

            // Taking out the first one leaves the second in charge.
            let first = s.observations(1).await.unwrap()[0].id;
            s.split(1, first, PERSON).await.unwrap().unwrap();
            assert_eq!(titles(&s).await, ["Lotte Fluss live!", "Folk im Hof"]);
            for c in [&highlight, &programme] {
                s.observe(a, "hof", c).await.unwrap();
            }
            assert_eq!(titles(&s).await, ["Lotte Fluss live!", "Folk im Hof"]);
        }
    }

    #[tokio::test]
    async fn a_source_that_lists_a_night_twice_is_asked_about_and_read_again() {
        let (s, [a, b, ..]) = store().await;
        let night = |uid: &str, title: &str, who: &[&str]| EventCandidate {
            performers: who.iter().map(|w| w.to_string()).collect(),
            ..told(uid, title, 48)
        };
        let guest = night("/14", "Moiré im Hof", &["Moiré", "Kork", "Pia"]);
        let club = night("/16", "Extended Clubnight", &["Moiré", "Kork", "Jo"]);
        let floor = night("/17", "Kellerfloor", &["Mira", "Kork"]);
        for c in [&guest, &club, &floor] {
            s.observe(a, "hof", c).await.unwrap();
        }
        assert_eq!(s.find_pairs(Utc::now()).await.unwrap(), 1);
        let p = s.open_pairs().await.unwrap().remove(0);
        assert_eq!((p.a, p.b), (1, 2));
        s.merge(1, 2, "m-8b", "").await.unwrap();
        s.observe(b, "hof", &night("x", "Moiré im Hof", &[]))
            .await
            .unwrap();
        for c in [&guest, &club, &floor, &club, &guest] {
            assert_eq!(s.observe(a, "hof", c).await.unwrap(), Outcome::Seen);
        }
        s.find_pairs(Utc::now()).await.unwrap();
        assert_eq!(titles(&s).await, ["Moiré im Hof", "Kellerfloor"]);

        // Taken out again it has its old address, whatever else has come.
        let seen = s.observations(1).await.unwrap();
        let echo = seen.last().unwrap().id;
        assert_eq!(s.split(1, echo, PERSON).await.unwrap(), Some(2));
        assert_eq!(
            s.event(2).await.unwrap().unwrap().title,
            "Extended Clubnight"
        );
        assert_eq!(s.event(1).await.unwrap().unwrap().artists.len(), 3);
        for c in [&guest, &club] {
            assert_eq!(s.observe(a, "hof", c).await.unwrap(), Outcome::Seen);
        }
    }

    #[tokio::test]
    async fn the_entry_that_links_to_the_right_day_has_the_say() {
        let (s, [a, ..]) = store().await;
        let night = |days: i64, title: &str, price: &str, who: &str| {
            let c = told(title, title, 48);
            let day = (c.start_date + Duration::days(days)).format("%Y-%m-%d");
            EventCandidate {
                url: Some(format!("https://club.example/schedule/{day}")),
                price: Some(price.into()),
                performers: vec!["Kork".into(), who.into()],
                ..c
            }
        };
        let floor = night(-2, "Kellerfloor", "frei", "Von der Lobby");
        let club = night(0, "Clubnight", "25 €", "Mira");
        for c in [&floor, &club] {
            s.observe(a, "hof", c).await.unwrap();
        }
        assert_eq!(s.merge(1, 2, PERSON, "").await.unwrap(), Some(1));
        for _ in 0..2 {
            let e = s.event(1).await.unwrap().unwrap();
            assert_eq!((&*e.title, &e.url), ("Clubnight", &club.url));
            assert_eq!(e.price.as_deref(), Some("25 €"));
            assert_eq!(e.artists.len(), 2);
            for c in [&floor, &club] {
                assert_eq!(s.observe(a, "hof", c).await.unwrap(), Outcome::Seen);
            }
        }
        let log = &s.decisions(9).await.unwrap()[0];
        assert_eq!((&*log.title, &*log.candidate), ("Clubnight", "Kellerfloor"));
        // The first one keeps its number, and the other gets its own back.
        let echo = s.observations(1).await.unwrap()[1].id;
        assert_eq!(s.split(1, echo, PERSON).await.unwrap(), Some(1));
        assert_eq!(titles(&s).await, ["Kellerfloor", "Clubnight"]);
        assert_eq!(s.event(2).await.unwrap().unwrap().title, "Clubnight");
    }

    /// Open Ground, January 2027: the lobby of the 14th was read as a floor of the club night on
    /// the 16th, and somebody made one event of the two.
    #[tokio::test]
    async fn an_echo_that_names_another_day_is_an_event_again() {
        let night = |hours: i64, day: i64, title: &str| {
            let on = (Utc::now() + Duration::days(day)).format("%Y-%m-%d");
            let url = format!("https://club.example/schedule/{on}");
            let noon = Utc::now().date_naive().and_hms_opt(20, 0, 0).unwrap();
            let start = noon.and_utc() + Duration::hours(hours);
            EventCandidate {
                source_uid: Some(url.clone()),
                url: Some(url),
                ..EventCandidate::new(title, start)
            }
        };
        let floor = night(16 * 24, 14, "Hyper Real");
        let club = night(16 * 24, 16, "Clubnight");
        let lobby = night(14 * 24, 14, "Open Lobby");
        let merged = || async {
            let (s, [a, ..]) = store().await;
            let me = s.create_profile("Ich", true).await.unwrap().id;
            for c in [&floor, &club] {
                s.observe(a, "hof", c).await.unwrap();
            }
            assert_eq!(s.merge(1, 2, PERSON, "").await.unwrap(), Some(1));
            s.answer(me, 1, Answer::Yes, "web").await.unwrap();
            (s, a, me)
        };
        for order in [[&lobby, &club], [&club, &lobby]] {
            let (s, a, me) = merged().await;
            for _ in 0..2 {
                for c in order {
                    s.observe(a, "hof", c).await.unwrap();
                }
                assert_eq!(titles(&s).await, ["Open Lobby", "Clubnight"]);
                assert_eq!(s.event(1).await.unwrap().unwrap().title, "Clubnight");
                assert_eq!(s.answers(me).await.unwrap()[&1], Answer::Yes);
                assert_eq!(s.observations(1).await.unwrap().len(), 1);
                assert_eq!(s.merged_into(2).await.unwrap(), Some(1));
            }
            // As the version before left it: the club night was never on the day of the lobby.
            let day = day_of(&s, "Open Lobby").await;
            sqlx::query("UPDATE event SET previous_start = ? WHERE id = 1")
                .bind(day)
                .execute(&s.db)
                .await
                .unwrap();
            s.mend(|_| false).await.unwrap();
            assert_eq!(s.event(1).await.unwrap().unwrap().previous_start, None);
        }
        // By hand the evening keeps its number and answers, too.
        let (s, _, me) = merged().await;
        let echo = s.observations(1).await.unwrap();
        let echo = echo.iter().map(|o| o.id).min().unwrap();
        s.hear_echo(echo, &lobby).await.unwrap();
        assert_eq!(s.split(1, echo, PERSON).await.unwrap(), Some(3));
        assert_eq!(titles(&s).await, ["Open Lobby", "Clubnight"]);
        assert_eq!(s.event(1).await.unwrap().unwrap().title, "Clubnight");
        assert_eq!(s.answers(me).await.unwrap()[&1], Answer::Yes);
    }

    async fn day_of(s: &Store, title: &str) -> DateTime<Utc> {
        let all = s.upcoming(Utc::now()).await.unwrap();
        all.iter().find(|e| e.title == title).unwrap().start_date
    }

    /// The lobby was read right once, then as a floor of the club night: that looked as if it had
    /// been put off, and the club night kept it when the two became one.
    #[tokio::test]
    async fn an_event_was_never_on_the_day_of_the_one_it_was_mixed_up_with() {
        let at = |page: i64, title: &str, day: i64| {
            let on = (Utc::now() + Duration::days(page)).format("%Y-%m-%d");
            let url = format!("https://club.example/schedule/{on}");
            EventCandidate {
                url: Some(url.clone()),
                ..told(&url, title, day * 24)
            }
        };
        let lobby = at(14, "Open Lobby", 14);
        let club = at(16, "Clubnight", 16);
        for by_hand in [true, false] {
            let (s, [a, ..]) = store().await;
            for c in [&lobby, &at(14, "Hyper Real", 16), &club] {
                s.observe(a, "hof", c).await.unwrap();
            }
            s.merge(1, 2, PERSON, "").await.unwrap();
            let mixed = s.event(1).await.unwrap().unwrap();
            assert_eq!(mixed.title, "Clubnight");
            assert_eq!(mixed.previous_start, Some(lobby.start_date));
            if by_hand {
                let all = s.observations(1).await.unwrap();
                let echo = all.iter().map(|o| o.id).min().unwrap();
                s.hear_echo(echo, &lobby).await.unwrap();
                s.split(1, echo, PERSON).await.unwrap().unwrap();
            } else {
                s.observe(a, "hof", &lobby).await.unwrap();
            }
            let all = s.upcoming(Utc::now()).await.unwrap();
            let all: Vec<_> = all.iter().map(|e| (&*e.title, e.previous_start)).collect();
            assert_eq!(all, [("Open Lobby", None), ("Clubnight", None)]);
        }
    }

    #[tokio::test]
    async fn exhibitions_are_open_on_their_last_day() {
        let (s, [a, b, ..]) = store().await;
        let run = |by: &str, title: &str| {
            let mut c = told(title, title, -240);
            c.end_date = Some(c.start_date + Duration::days(30));
            c.provenance.extractor = by.into();
            c
        };
        let (page, file) = (run("llm", "Alte Farben"), run("ical", "Neue Welt"));
        s.observe(a, "hof", &page).await.unwrap();
        s.observe(b, "hof", &file).await.unwrap();
        let end = page.end_date.unwrap();
        for _ in 0..2 {
            s.mend(|t| t == end).await.unwrap();
            for (id, end) in [(1, end + Duration::minutes(1439)), (2, end)] {
                assert_eq!(s.event(id).await.unwrap().unwrap().end_date, Some(end));
            }
        }
    }

    #[tokio::test]
    async fn an_event_that_is_put_off_moves_with_its_echo() {
        let (s, [a, ..]) = store().await;
        let both = |hours: i64| {
            [
                told("1", "Hyper Real", hours),
                told("2", "Clubnight", hours),
            ]
        };
        for c in &both(48) {
            s.observe(a, "hof", c).await.unwrap();
        }
        s.merge(1, 2, PERSON, "").await.unwrap();
        let [first, echo] = both(48 + 7 * 24);
        for c in [&echo, &first, &echo] {
            s.observe(a, "hof", c).await.unwrap();
        }
        assert_eq!(titles(&s).await, ["Hyper Real"]);
        // Only the echo goes elsewhere, and says so twice.
        let alone = told("2", "Clubnight", 48);
        s.observe(a, "hof", &alone).await.unwrap();
        assert_eq!(titles(&s).await, ["Hyper Real"]);
        s.observe(a, "hof", &alone).await.unwrap();
        assert_eq!(titles(&s).await, ["Clubnight", "Hyper Real"]);
    }

    #[tokio::test]
    async fn what_a_model_read_before_the_recipe_is_asked_about() {
        let (s, [a, ..]) = store().await;
        let by = |extractor: &str, uid: &str, title: &str, hours: i64| {
            let mut c = told(uid, title, hours);
            c.provenance.extractor = extractor.into();
            c
        };
        let new = [
            by("recipe", "/16", "Extended Clubnight", 48),
            by("recipe", "/17", "Kellerfloor", 48),
        ];
        s.observe(a, "hof", &by("llm", "/14", "Hyper Real", 48))
            .await
            .unwrap();
        s.observe(a, "hof", &new[0]).await.unwrap();
        assert_eq!(s.find_pairs(Utc::now()).await.unwrap(), 1);
        // What the recipe itself tells apart stays apart.
        s.observe(a, "hof", &new[1]).await.unwrap();
        s.find_pairs(Utc::now()).await.unwrap();
        assert!(s.pair(2, 3).await.unwrap().is_none());
        // The recipe has the say, as nothing more comes from the model.
        assert_eq!(s.merge(1, 2, PERSON, "").await.unwrap(), Some(1));
        for c in &new {
            assert_eq!(s.observe(a, "hof", c).await.unwrap(), Outcome::Seen);
        }
        let e = s.event(1).await.unwrap().unwrap();
        assert_eq!(e.title, "Extended Clubnight");
        assert_eq!(titles(&s).await.len(), 2);
    }

    #[tokio::test]
    async fn what_was_only_for_us_is_so_again() {
        let (s, [a, ..]) = store().await;
        let me = s.create_profile("Ich", true).await.unwrap().id;
        let circle = EventCandidate {
            visibility: Visibility::Circle,
            ..told("hand:1", "Probe", 48)
        };
        let private = EventCandidate {
            visibility: Visibility::Private,
            ..told("hand:2", "Geheim", 48)
        };
        let ours = s.enter(me, "hof", &circle).await.unwrap();
        let mine = s.enter(me, "hof", &private).await.unwrap();
        s.observe(a, "hof", &told("1", "Offene Bühne", 48))
            .await
            .unwrap();
        assert_eq!(s.merge(ours, mine, PERSON, "").await.unwrap(), None);
        s.merge(ours, 3, PERSON, "").await.unwrap();
        assert_eq!(s.event(ours).await.unwrap().unwrap().visibility, "public");
        let hand = s.observations(ours).await.unwrap()[1].id;
        // It was here first, so it stays and the other source leaves.
        assert_eq!(s.split(ours, hand, PERSON).await.unwrap(), Some(ours));
        let (public, circle) = (
            s.event(3).await.unwrap().unwrap(),
            s.event(ours).await.unwrap().unwrap(),
        );
        assert_eq!((&*public.visibility, public.profile_id), ("public", None));
        assert_eq!(
            (&*circle.visibility, circle.profile_id),
            ("circle", Some(me))
        );
    }
}
