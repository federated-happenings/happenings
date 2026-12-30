//! Profiles and everything personal: settings, follows, answers, weights, invitations.

use crate::{DbType, EventRow, Result, Store};
use chrono::{DateTime, NaiveDate, Utc};
use happenings_core::choice::plain;
use happenings_core::repeats::{key, names};
use happenings_core::scoring::Weights;
use happenings_core::Answer;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use std::collections::{HashMap, HashSet};

/// Personal settings, stored as JSON. New fields need a default and no migration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// First run finished.
    pub started: bool,
    pub place: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub radius_km: f64,
    /// `auto`, `tag` or `nacht`.
    pub theme: String,
    /// `s`, `m` or `l`.
    pub text: String,
    /// Show every event as a house poster, without guest colours.
    pub quiet: bool,
    /// Calendar address for invitations; empty means none.
    pub invite_to: String,
    /// Also invite to the best events nobody answered yet.
    pub suggest: bool,
    pub weekly_cap: i64,
    /// Say when an exhibition closes, tickets go on sale or an artist has a new date: on the
    /// wall, in the calendar feed and by mail.
    pub remind: bool,
    /// Cities they look at now and then, for a holiday or because friends live there.
    pub elsewhere: Vec<City>,
    /// Suggested venues they do not want to see again, see `pages/tips.rs`.
    pub not_these: Vec<String>,
    /// How far they look around: a key of the server's `area::Area`. Empty: the radius.
    pub area: String,
    /// Where `lat` and `lon` are, as the map says. `country` is `-` if it says nothing.
    pub city: String,
    pub state: String,
    pub country: String,
    /// Others on this instance find them by their whole name and may ask to be friends.
    pub findable: bool,
    /// Their yes counts for how many go, without their name (ADR 0061). `None`: it does, and
    /// they have not said yet that they know.
    pub counted: Option<bool>,
    /// What they want notifications about, on all their devices.
    pub push: PushAbout,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PushAbout {
    pub sales: bool,
    /// Cancelled, or on another day.
    pub changes: bool,
    pub friends: bool,
    /// Exhibitions that close, new dates of artists and series.
    pub more: bool,
}

impl Default for PushAbout {
    fn default() -> Self {
        PushAbout {
            sales: true,
            changes: true,
            friends: true,
            more: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct City {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub radius_km: f64,
    /// First and last day there. Without them it is always of interest.
    pub from: Option<NaiveDate>,
    pub until: Option<NaiveDate>,
}

impl City {
    pub const MOST: usize = 12;

    pub fn over(&self, today: NaiveDate) -> bool {
        self.until.is_some_and(|d| d < today)
    }

    /// The days they are there, as far as these are still to come.
    pub fn trip(&self, today: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
        let (from, until) = (self.from?, self.until?);
        (!self.over(today)).then_some((from.max(today), until))
    }

    /// As careful as if somebody had typed it.
    pub fn checked(self) -> Option<City> {
        let name: String = self.name.trim().chars().take(80).collect();
        if name.is_empty() || self.lat.abs() > 90.0 || self.lon.abs() > 180.0 {
            return None;
        }
        let days = self.from.or(self.until).zip(self.until.or(self.from));
        let days = days.map(|(a, b)| (a.min(b), a.max(b)));
        Some(City {
            name,
            radius_km: self.radius_km.clamp(1.0, 100.0),
            from: days.map(|d| d.0),
            until: days.map(|d| d.1),
            ..self
        })
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            started: false,
            place: String::new(),
            lat: None,
            lon: None,
            radius_km: 10.0,
            theme: "auto".into(),
            text: "m".into(),
            quiet: false,
            invite_to: String::new(),
            suggest: false,
            weekly_cap: 5,
            remind: true,
            elsewhere: Vec::new(),
            not_these: Vec::new(),
            area: String::new(),
            city: String::new(),
            state: String::new(),
            country: String::new(),
            findable: false,
            counted: None,
            push: PushAbout::default(),
        }
    }
}

/// What somebody may do on an instance (ADR 0021). Every role may do what those before may.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Role {
    /// Own wall, own answers; may suggest venues.
    #[default]
    Member,
    /// Looks after venues and their looks.
    Curator,
    /// Looks after people, network, agents.
    Admin,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::Member, Role::Curator, Role::Admin];

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Member => "member",
            Role::Curator => "curator",
            Role::Admin => "admin",
        }
    }
}

impl From<String> for Role {
    /// Unknown means: as little as possible.
    fn from(s: String) -> Self {
        let known = Role::ALL.into_iter().find(|r| r.as_str() == s);
        known.unwrap_or_default()
    }
}

#[derive(Debug, Clone)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub secret: String,
    /// Has the admin token. There is exactly one.
    pub is_owner: bool,
    pub role: Role,
    /// Confirmed address for signing in.
    pub email: Option<String>,
    pub settings: Settings,
    pub seen_at: Option<DateTime<Utc>>,
}

#[derive(FromRow)]
struct ProfileRow {
    id: i64,
    name: String,
    secret: String,
    is_owner: bool,
    role: String,
    email: Option<String>,
    settings: String,
    seen_at: Option<DateTime<Utc>>,
}

impl From<ProfileRow> for Profile {
    fn from(r: ProfileRow) -> Self {
        Profile {
            id: r.id,
            name: r.name,
            secret: r.secret,
            is_owner: r.is_owner,
            role: r.role.into(),
            email: r.email,
            settings: serde_json::from_str(&r.settings).unwrap_or_default(),
            seen_at: r.seen_at,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Follows {
    pub venues: HashSet<String>,
    pub artists: HashSet<i64>,
    pub series: Vec<FollowedSeries>,
}

/// What titles of one venue or organiser share (`core/src/repeats.rs`), followed by one person.
#[derive(Debug, Clone, FromRow)]
pub struct FollowedSeries {
    pub id: i64,
    pub venue_id: String,
    pub words: String,
}

impl FollowedSeries {
    pub fn has(&self, e: &EventRow) -> bool {
        e.belongs_to(&self.venue_id) && names(&e.title, &self.words)
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct Invitation {
    pub event_id: i64,
    pub sequence: i64,
    pub suggested: bool,
    pub cancelled: bool,
    pub sent_at: DateTime<Utc>,
}

/// An answer and the event it was about.
#[derive(Debug, Clone, FromRow)]
pub struct Answered {
    pub event_id: i64,
    pub answer: String,
    pub answered_at: DateTime<Utc>,
    /// How it was, if they said so.
    pub liked: Option<bool>,
    pub title: String,
    #[sqlx(try_from = "String")]
    pub schema_type: DbType,
    pub description: Option<String>,
    pub venue_id: String,
    pub venue: String,
}

/// Titles with these words are hidden from one person.
#[derive(Debug, Clone, FromRow)]
pub struct Mute {
    pub id: i64,
    /// `None`: everywhere.
    pub venue_id: Option<String>,
    pub words: String,
}

impl Mute {
    pub fn hides(&self, e: &EventRow) -> bool {
        self.venue_id.as_ref().is_none_or(|v| *v == e.venue_id) && names(&e.title, &self.words)
    }
}

const PROFILE: &str =
    "SELECT id, name, secret, is_owner, role, email, settings, seen_at FROM profile";

impl Store {
    pub async fn profiles(&self) -> Result<Vec<Profile>> {
        let rows: Vec<ProfileRow> = sqlx::query_as(&format!("{PROFILE} ORDER BY id"))
            .fetch_all(&self.db)
            .await?;
        Ok(rows.into_iter().map(Profile::from).collect())
    }

    pub async fn owner(&self) -> Result<Option<Profile>> {
        Ok(self.profiles().await?.into_iter().find(|p| p.is_owner))
    }

    pub async fn profile_by_secret(&self, secret: &str) -> Result<Option<Profile>> {
        self.profile_where("secret = ?", secret).await
    }

    /// `condition` is one of ours, never something typed.
    pub(crate) async fn profile_where(
        &self,
        condition: &str,
        value: &str,
    ) -> Result<Option<Profile>> {
        let row: Option<ProfileRow> = sqlx::query_as(&format!("{PROFILE} WHERE {condition}"))
            .bind(value)
            .fetch_optional(&self.db)
            .await?;
        Ok(row.map(Profile::from))
    }

    /// The secret is drawn by SQLite: 32 random bytes as hex.
    pub async fn create_profile(&self, name: &str, is_owner: bool) -> Result<Profile> {
        let row: ProfileRow = sqlx::query_as(
            "INSERT INTO profile (name, secret, is_owner, role, created_at)
             VALUES (?, lower(hex(randomblob(32))), ?, ?, ?)
             RETURNING id, name, secret, is_owner, role, email, settings, seen_at",
        )
        .bind(name)
        .bind(is_owner)
        .bind(if is_owner { Role::Admin } else { Role::Member }.as_str())
        .bind(Utc::now())
        .fetch_one(&self.db)
        .await?;
        Ok(row.into())
    }

    pub async fn delete_profile(&self, id: i64) -> Result<()> {
        // Circles go on without them.
        if self.owner().await?.is_none_or(|o| o.id != id) {
            for c in self.circles(id).await? {
                self.leave_circle(c.id, id).await?;
            }
        }
        // Private events go with their person. What they entered for all stays.
        sqlx::query(
            "DELETE FROM event WHERE visibility = 'private'
                AND profile_id IN (SELECT id FROM profile WHERE id = ? AND is_owner = 0)",
        )
        .bind(id)
        .execute(&self.db)
        .await?;
        sqlx::query("DELETE FROM profile WHERE id = ? AND is_owner = 0")
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn save_settings(&self, profile: i64, s: &Settings) -> Result<()> {
        sqlx::query("UPDATE profile SET settings = ? WHERE id = ?")
            .bind(serde_json::to_string(s)?)
            .bind(profile)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn touch_profile(&self, id: i64) -> Result<()> {
        sqlx::query("UPDATE profile SET seen_at = ? WHERE id = ?")
            .bind(Utc::now())
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn follows(&self, profile: i64) -> Result<Follows> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT target_type, target_id FROM follow WHERE profile_id = ?")
                .bind(profile)
                .fetch_all(&self.db)
                .await?;
        let mut f = Follows::default();
        for (kind, id) in rows {
            match (kind.as_str(), id.parse()) {
                ("artist", Ok(id)) => drop(f.artists.insert(id)),
                ("venue", _) => drop(f.venues.insert(id)),
                _ => {}
            }
        }
        f.series = sqlx::query_as(
            "SELECT id, venue_id, words FROM follow_series WHERE profile_id = ? ORDER BY plain",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?;
        Ok(f)
    }

    /// Following and hiding the same words at one venue exclude each other: the last word counts.
    pub async fn follow_series(
        &self,
        profile: i64,
        venue: &str,
        words: &str,
        on: bool,
    ) -> Result<()> {
        if !on {
            sqlx::query(
                "DELETE FROM follow_series WHERE profile_id = ? AND venue_id = ? AND plain IN (?, ?)",
            )
            .bind(profile)
            .bind(venue)
            .bind(key(words))
            // As it was kept before "und" and "&" were the same.
            .bind(plain(words))
            .execute(&self.db)
            .await?;
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO follow_series (profile_id, venue_id, words, plain)
             SELECT ?1, ?2, ?3, ?4 WHERE NOT EXISTS (SELECT 1 FROM follow_series
                WHERE profile_id = ?1 AND venue_id = ?2 AND plain IN (?4, ?5))
             ON CONFLICT DO NOTHING",
        )
        .bind(profile)
        .bind(venue)
        .bind(words)
        .bind(key(words))
        .bind(plain(words))
        .execute(&self.db)
        .await?;
        for m in self.mutes(profile).await? {
            if m.venue_id.as_deref() == Some(venue) && key(&m.words) == key(words) {
                self.unmute(profile, m.id).await?;
            }
        }
        Ok(())
    }

    pub async fn set_follow(&self, profile: i64, kind: &str, id: &str, on: bool) -> Result<()> {
        let sql = if on {
            "INSERT INTO follow (profile_id, target_type, target_id) VALUES (?, ?, ?) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM follow WHERE profile_id = ? AND target_type = ? AND target_id = ?"
        };
        sqlx::query(sql)
            .bind(profile)
            .bind(kind)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn mutes(&self, profile: i64) -> Result<Vec<Mute>> {
        Ok(sqlx::query_as(
            "SELECT id, venue_id, words FROM mute WHERE profile_id = ? ORDER BY lower(words)",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?)
    }

    /// The same words twice are one entry.
    pub async fn mute(&self, profile: i64, venue: Option<&str>, words: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO mute (profile_id, venue_id, words, created_at) SELECT ?1, ?2, ?3, ?4
             WHERE NOT EXISTS (SELECT 1 FROM mute WHERE profile_id = ?1
                AND (venue_id IS NULL OR venue_id = ?2) AND lower(words) = lower(?3))",
        )
        .bind(profile)
        .bind(venue)
        .bind(words)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        if let Some(venue) = venue {
            self.follow_series(profile, venue, words, false).await?;
        }
        Ok(())
    }

    pub async fn mute_everywhere(&self, profile: i64, id: i64) -> Result<()> {
        sqlx::query("UPDATE mute SET venue_id = NULL WHERE profile_id = ? AND id = ?")
            .bind(profile)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn unmute(&self, profile: i64, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM mute WHERE profile_id = ? AND id = ?")
            .bind(profile)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Answers to events that have not ended yet.
    pub async fn answers(&self, profile: i64) -> Result<HashMap<i64, Answer>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT f.event_id, f.answer FROM feedback f JOIN event e ON e.id = f.event_id
                 WHERE f.profile_id = ? AND coalesce(e.end_date, e.start_date) >= ?",
        )
        .bind(profile)
        .bind(Utc::now() - chrono::Duration::hours(24))
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(id, a)| Some((id, a.parse().ok()?)))
            .collect())
    }

    pub async fn answer(
        &self,
        profile: i64,
        event: i64,
        answer: Answer,
        channel: &str,
    ) -> Result<()> {
        if answer == Answer::Open {
            sqlx::query("DELETE FROM feedback WHERE profile_id = ? AND event_id = ?")
                .bind(profile)
                .bind(event)
                .execute(&self.db)
                .await?;
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO feedback (profile_id, event_id, answer, channel, answered_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (profile_id, event_id) DO UPDATE SET answer = excluded.answer,
                channel = excluded.channel, answered_at = excluded.answered_at",
        )
        .bind(profile)
        .bind(event)
        .bind(answer.as_str())
        .bind(channel)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Events this person has a ticket for.
    pub async fn purchases(&self, profile: i64) -> Result<HashSet<i64>> {
        let ids: Vec<i64> =
            sqlx::query_scalar("SELECT event_id FROM purchase WHERE profile_id = ?")
                .bind(profile)
                .fetch_all(&self.db)
                .await?;
        Ok(ids.into_iter().collect())
    }

    pub async fn set_purchase(&self, profile: i64, event: i64, on: bool) -> Result<()> {
        if !on {
            sqlx::query("DELETE FROM purchase WHERE profile_id = ? AND event_id = ?")
                .bind(profile)
                .bind(event)
                .execute(&self.db)
                .await?;
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO purchase (profile_id, event_id, bought_at) VALUES (?, ?, ?)
             ON CONFLICT DO NOTHING",
        )
        .bind(profile)
        .bind(event)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// What they were reminded of: event, what, when, and whether by a notification.
    pub async fn reminded(&self, profile: i64) -> Result<Vec<(i64, String, DateTime<Utc>, bool)>> {
        Ok(sqlx::query_as(
            "SELECT event_id, what, sent_at, push FROM reminded WHERE profile_id = ?",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?)
    }

    /// A notification said it, so no mail has to.
    pub async fn remind_by_push(
        &self,
        profile: i64,
        event: i64,
        what: &str,
        now: DateTime<Utc>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO reminded (profile_id, event_id, what, sent_at, push)
             VALUES (?, ?, ?, ?, 1) ON CONFLICT DO NOTHING",
        )
        .bind(profile)
        .bind(event)
        .bind(what)
        .bind(now)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn remind(
        &self,
        profile: i64,
        event: i64,
        what: &str,
        now: DateTime<Utc>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO reminded (profile_id, event_id, what, sent_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(profile)
        .bind(event)
        .bind(what)
        .bind(now)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Where this person was, and whether they liked it: exhibitions and evenings (ADR 0064).
    pub async fn seen(&self, profile: i64) -> Result<HashMap<i64, Option<bool>>> {
        let rows: Vec<(i64, Option<bool>)> =
            sqlx::query_as("SELECT event_id, liked FROM seen WHERE profile_id = ?")
                .bind(profile)
                .fetch_all(&self.db)
                .await?;
        Ok(rows.into_iter().collect())
    }

    /// Whom this person has seen on stage: (event, artist).
    pub async fn saw(&self, profile: i64) -> Result<HashSet<(i64, i64)>> {
        let rows: Vec<(i64, i64)> =
            sqlx::query_as("SELECT event_id, artist_id FROM saw WHERE profile_id = ?")
                .bind(profile)
                .fetch_all(&self.db)
                .await?;
        Ok(rows.into_iter().collect())
    }

    /// Replaces the list for this event. Only who played there counts.
    pub async fn set_saw(&self, profile: i64, event: i64, artists: &[i64]) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query("DELETE FROM saw WHERE profile_id = ? AND event_id = ?")
            .bind(profile)
            .bind(event)
            .execute(&mut *tx)
            .await?;
        for artist in artists {
            sqlx::query(
                "INSERT OR IGNORE INTO saw (profile_id, event_id, artist_id)
                 SELECT ?1, event_id, artist_id FROM event_artist WHERE event_id = ?2 AND artist_id = ?3",
            )
            .bind(profile)
            .bind(event)
            .bind(artist)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Per venue: exhibitions they liked minus those they did not.
    pub async fn liked_places(&self, profile: i64) -> Result<HashMap<String, i64>> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT e.venue_id, sum(CASE s.liked WHEN 1 THEN 1 ELSE -1 END)
             FROM seen s JOIN event e ON e.id = s.event_id
             WHERE s.profile_id = ? AND s.liked IS NOT NULL
                AND e.schema_type = 'ExhibitionEvent' GROUP BY 1",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// `None`: not seen after all.
    pub async fn set_seen(
        &self,
        profile: i64,
        event: i64,
        liked: Option<Option<bool>>,
    ) -> Result<()> {
        let Some(liked) = liked else {
            sqlx::query("DELETE FROM seen WHERE profile_id = ? AND event_id = ?")
                .bind(profile)
                .bind(event)
                .execute(&self.db)
                .await?;
            return Ok(());
        };
        sqlx::query(
            "INSERT INTO seen (profile_id, event_id, liked, seen_at) VALUES (?, ?, ?, ?)
             ON CONFLICT (profile_id, event_id) DO UPDATE SET liked = excluded.liked",
        )
        .bind(profile)
        .bind(event)
        .bind(liked)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Their latest answers, with what the events were. Everything learned comes from here.
    pub async fn answered(&self, profile: i64, most: i64) -> Result<Vec<Answered>> {
        Ok(sqlx::query_as(
            "SELECT f.event_id, f.answer, f.answered_at, s.liked, e.title, e.schema_type, e.description,
                e.venue_id, v.name AS venue
             FROM feedback f JOIN event e ON e.id = f.event_id JOIN venue v ON v.id = e.venue_id
             LEFT JOIN seen s ON s.event_id = f.event_id AND s.profile_id = f.profile_id
             WHERE f.profile_id = ? ORDER BY f.answered_at DESC LIMIT ?",
        )
        .bind(profile)
        .bind(most)
        .fetch_all(&self.db)
        .await?)
    }

    /// Who was on at the events they answered: event, artist, name.
    pub async fn answered_artists(&self, profile: i64) -> Result<Vec<(i64, i64, String)>> {
        Ok(sqlx::query_as(
            "SELECT ea.event_id, a.id, a.name FROM feedback f
             JOIN event_artist ea ON ea.event_id = f.event_id JOIN artist a ON a.id = ea.artist_id
             WHERE f.profile_id = ? ORDER BY ea.event_id, ea.position",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn weights(&self, profile: i64) -> Result<Weights> {
        let rows: Vec<(String, f64)> =
            sqlx::query_as("SELECT key, value FROM weight WHERE profile_id = ?")
                .bind(profile)
                .fetch_all(&self.db)
                .await?;
        Ok(rows.into_iter().collect())
    }

    pub async fn set_weight(&self, profile: i64, key: &str, value: f64) -> Result<()> {
        sqlx::query(
            "INSERT INTO weight (profile_id, key, value) VALUES (?, ?, ?)
             ON CONFLICT (profile_id, key) DO UPDATE SET value = excluded.value",
        )
        .bind(profile)
        .bind(key)
        .bind(value)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn invitations(&self, profile: i64) -> Result<HashMap<i64, Invitation>> {
        let rows: Vec<Invitation> = sqlx::query_as(
            "SELECT event_id, sequence, suggested, cancelled, sent_at FROM invitation WHERE profile_id = ?",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().map(|i| (i.event_id, i)).collect())
    }

    pub async fn record_invitation(
        &self,
        profile: i64,
        event: i64,
        sequence: i64,
        suggested: bool,
        cancelled: bool,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO invitation (profile_id, event_id, sequence, suggested, cancelled, sent_at)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT (profile_id, event_id) DO UPDATE SET sequence = excluded.sequence,
                cancelled = excluded.cancelled",
        )
        .bind(profile)
        .bind(event)
        .bind(sequence)
        .bind(suggested)
        .bind(cancelled)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn settings_survive_and_old_ones_get_defaults() {
        let s = Store::in_memory().await.unwrap();
        let p = s.create_profile("Ich", true).await.unwrap();
        assert_eq!(p.secret.len(), 64);
        let mut settings = p.settings.clone();
        settings.radius_km = 7.0;
        s.save_settings(p.id, &settings).await.unwrap();
        assert_eq!(s.owner().await.unwrap().unwrap().settings.radius_km, 7.0);
        let old: Settings = serde_json::from_str(r#"{"radius_km": 3, "unknown": 1}"#).unwrap();
        assert_eq!(old.weekly_cap, 5);
    }

    #[tokio::test]
    async fn the_owner_cannot_be_deleted() {
        let s = Store::in_memory().await.unwrap();
        let p = s.create_profile("Ich", true).await.unwrap();
        s.delete_profile(p.id).await.unwrap();
        assert!(s.owner().await.unwrap().is_some());
    }
}
