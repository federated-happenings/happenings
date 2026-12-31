//! Who may come in and how: devices, passkeys, links by mail, invitations, suggestions
//! (ADR 0021). Secrets arrive here as digests.

use crate::{Profile, Result, Role, Store};
use chrono::{DateTime, Duration, Utc};
use sqlx::FromRow;

/// A device nobody used for this long has to sign in again.
const FORGET_DEVICE: i64 = 400;

#[derive(Debug, Clone, FromRow)]
pub struct Session {
    pub digest: String,
    pub device: String,
    pub created_at: DateTime<Utc>,
    pub seen_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct Passkey {
    pub id: String,
    pub profile_id: i64,
    pub public_key: Vec<u8>,
    pub counter: i64,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub used_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow)]
pub struct Ticket {
    pub kind: String,
    pub email: String,
    pub profile_id: Option<i64>,
    pub name: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct Invite {
    pub code: String,
    #[sqlx(try_from = "String")]
    pub role: Role,
    pub uses_left: i64,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct Suggestion {
    pub id: i64,
    pub profile_id: i64,
    /// Who suggested it.
    pub name: String,
    pub url: String,
    pub note: String,
    pub state: String,
    pub venue_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl Store {
    // Devices

    /// `since`: when this person last proved who they are.
    pub async fn open_session(
        &self,
        profile: i64,
        digest: &str,
        app: &str,
        device: &str,
        since: DateTime<Utc>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO session (digest, app, profile_id, device, created_at, seen_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(digest)
        .bind(app)
        .bind(profile)
        .bind(device)
        .bind(since)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Who this device belongs to. Remembers now and then that it is still in use.
    pub async fn profile_by_session(&self, digest: &str) -> Result<Option<Profile>> {
        let seen: Option<DateTime<Utc>> =
            sqlx::query_scalar("SELECT seen_at FROM session WHERE digest = ?")
                .bind(digest)
                .fetch_optional(&self.db)
                .await?;
        let Some(seen) = seen else {
            return Ok(None);
        };
        if Utc::now() - seen > Duration::minutes(10) {
            sqlx::query("UPDATE session SET seen_at = ? WHERE digest = ?")
                .bind(Utc::now())
                .bind(digest)
                .execute(&self.db)
                .await?;
        }
        self.profile_where(
            "id = (SELECT profile_id FROM session WHERE digest = ?)",
            digest,
        )
        .await
    }

    pub async fn profile_by_app(&self, digest: &str) -> Result<Option<Profile>> {
        self.profile_where(
            "id = (SELECT profile_id FROM session WHERE app = ?)",
            digest,
        )
        .await
    }

    /// When whoever has this cookie, or an app that was installed with it, proved who they are.
    pub async fn session_since(&self, digest: &str) -> Result<Option<DateTime<Utc>>> {
        Ok(
            sqlx::query_scalar("SELECT created_at FROM session WHERE digest = ?1 OR app = ?1")
                .bind(digest)
                .fetch_optional(&self.db)
                .await?,
        )
    }

    pub async fn sessions(&self, profile: i64) -> Result<Vec<Session>> {
        Ok(sqlx::query_as(
            "SELECT digest, device, created_at, seen_at FROM session WHERE profile_id = ? ORDER BY seen_at DESC",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn close_session(&self, profile: i64, digest: &str) -> Result<()> {
        sqlx::query("DELETE FROM session WHERE profile_id = ? AND digest = ?")
            .bind(profile)
            .bind(digest)
            .execute(&self.db)
            .await?;
        // A personal link has no session that would take them along.
        sqlx::query("DELETE FROM push_device WHERE profile_id = ? AND cookie = ?")
            .bind(profile)
            .bind(digest)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Signs out everywhere. The secret changes, too, so old cookies, personal links and
    /// calendar addresses stop working.
    pub async fn close_all_sessions(&self, profile: i64) -> Result<()> {
        for sql in [
            "DELETE FROM session WHERE profile_id = ?",
            "DELETE FROM push_device WHERE profile_id = ?",
        ] {
            sqlx::query(sql).bind(profile).execute(&self.db).await?;
        }
        sqlx::query("UPDATE profile SET secret = lower(hex(randomblob(32))) WHERE id = ?")
            .bind(profile)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    // People

    pub async fn profile_by_email(&self, email: &str) -> Result<Option<Profile>> {
        self.profile_where("email = ?", email).await
    }

    pub async fn rename_profile(&self, id: i64, name: &str) -> Result<()> {
        sqlx::query("UPDATE profile SET name = ? WHERE id = ?")
            .bind(name)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// `false` if somebody else has this address.
    pub async fn set_email(&self, id: i64, email: Option<&str>) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE profile SET email = ?1 WHERE id = ?2
                AND NOT EXISTS (SELECT 1 FROM profile WHERE email = ?1 AND id != ?2)",
        )
        .bind(email)
        .bind(id)
        .execute(&self.db)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// The owner stays an admin, or nobody could open the door again.
    pub async fn set_role(&self, id: i64, role: Role) -> Result<()> {
        sqlx::query("UPDATE profile SET role = ? WHERE id = ? AND is_owner = 0")
            .bind(role.as_str())
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Whether anybody has a passkey, and whether anybody has a confirmed address.
    pub async fn ways_in(&self) -> Result<(bool, bool)> {
        Ok(sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM passkey), EXISTS (SELECT 1 FROM profile WHERE email IS NOT NULL)",
        )
        .fetch_one(&self.db)
        .await?)
    }

    // Passkeys

    /// Everybody with a passkey, for lists.
    pub async fn passkey_people(&self) -> Result<Vec<i64>> {
        Ok(
            sqlx::query_scalar("SELECT DISTINCT profile_id FROM passkey")
                .fetch_all(&self.db)
                .await?,
        )
    }

    pub async fn passkeys(&self, profile: i64) -> Result<Vec<Passkey>> {
        Ok(
            sqlx::query_as("SELECT * FROM passkey WHERE profile_id = ? ORDER BY created_at")
                .bind(profile)
                .fetch_all(&self.db)
                .await?,
        )
    }

    pub async fn passkey(&self, id: &str) -> Result<Option<Passkey>> {
        Ok(sqlx::query_as("SELECT * FROM passkey WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.db)
            .await?)
    }

    /// `false` if this passkey is known already.
    pub async fn add_passkey(
        &self,
        profile: i64,
        id: &str,
        public_key: &[u8],
        counter: u32,
        name: &str,
    ) -> Result<bool> {
        let done = sqlx::query(
            "INSERT INTO passkey (id, profile_id, public_key, counter, name, created_at)
             VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(profile)
        .bind(public_key)
        .bind(i64::from(counter))
        .bind(name)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    pub async fn use_passkey(&self, id: &str, counter: u32) -> Result<()> {
        sqlx::query("UPDATE passkey SET counter = ?, used_at = ? WHERE id = ?")
            .bind(i64::from(counter))
            .bind(Utc::now())
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn remove_passkey(&self, profile: i64, id: &str) -> Result<()> {
        sqlx::query("DELETE FROM passkey WHERE profile_id = ? AND id = ?")
            .bind(profile)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    // Links by mail

    pub async fn add_ticket(&self, digest: &str, t: &Ticket) -> Result<()> {
        sqlx::query(
            "INSERT INTO ticket (digest, kind, email, profile_id, name, expires_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(digest)
        .bind(&t.kind)
        .bind(&t.email)
        .bind(t.profile_id)
        .bind(&t.name)
        .bind(t.expires_at)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn ticket(&self, digest: &str) -> Result<Option<Ticket>> {
        Ok(
            sqlx::query_as("SELECT * FROM ticket WHERE digest = ? AND expires_at > ?")
                .bind(digest)
                .bind(Utc::now())
                .fetch_optional(&self.db)
                .await?,
        )
    }

    /// Only one of two simultaneous uses gets the ticket.
    pub async fn take_ticket(&self, digest: &str) -> Result<Option<Ticket>> {
        Ok(
            sqlx::query_as("DELETE FROM ticket WHERE digest = ? AND expires_at > ? RETURNING *")
                .bind(digest)
                .bind(Utc::now())
                .fetch_optional(&self.db)
                .await?,
        )
    }

    // Invitations to join

    pub async fn add_invite(&self, role: Role, uses: i64, days: i64) -> Result<()> {
        sqlx::query(
            "INSERT INTO invite (code, role, uses_left, created_at, expires_at)
             VALUES (lower(hex(randomblob(12))), ?, ?, ?, ?)",
        )
        .bind(role.as_str())
        .bind(uses)
        .bind(Utc::now())
        .bind(Utc::now() + Duration::days(days))
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn invites(&self) -> Result<Vec<Invite>> {
        Ok(sqlx::query_as(
            "SELECT code, role, uses_left, expires_at FROM invite
             WHERE uses_left > 0 AND expires_at > ? ORDER BY created_at DESC",
        )
        .bind(Utc::now())
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn invite(&self, code: &str) -> Result<Option<Invite>> {
        Ok(self.invites().await?.into_iter().find(|i| i.code == code))
    }

    /// Uses it once. `None` if it was used up in the meantime.
    pub async fn take_invite(&self, code: &str) -> Result<Option<Role>> {
        let role: Option<String> = sqlx::query_scalar(
            "UPDATE invite SET uses_left = uses_left - 1
             WHERE code = ? AND uses_left > 0 AND expires_at > ? RETURNING role",
        )
        .bind(code)
        .bind(Utc::now())
        .fetch_optional(&self.db)
        .await?;
        Ok(role.map(Role::from))
    }

    pub async fn remove_invite(&self, code: &str) -> Result<()> {
        sqlx::query("DELETE FROM invite WHERE code = ?")
            .bind(code)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    // Suggestions

    pub async fn suggest(&self, profile: i64, url: &str, note: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO suggestion (profile_id, url, note, created_at) VALUES (?, ?, ?, ?)",
        )
        .bind(profile)
        .bind(url)
        .bind(note)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// All open ones, or everything one person suggested.
    pub async fn suggestions(&self, by: Option<i64>) -> Result<Vec<Suggestion>> {
        Ok(sqlx::query_as(
            "SELECT s.id, s.profile_id, p.name, s.url, s.note, s.state, s.venue_id, s.created_at
             FROM suggestion s JOIN profile p ON p.id = s.profile_id
             WHERE (?1 IS NULL AND s.state = 'open') OR s.profile_id = ?1 ORDER BY s.id DESC LIMIT 200",
        )
        .bind(by)
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn decline_suggestion(&self, id: i64) -> Result<()> {
        sqlx::query("UPDATE suggestion SET state = 'declined' WHERE id = ? AND state = 'open'")
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// The venue is here now: whoever asked for this address follows it.
    pub async fn fulfil_suggestion(&self, id: i64, venue: &str) -> Result<()> {
        let people: Vec<i64> = sqlx::query_scalar(
            "UPDATE suggestion SET state = 'added', venue_id = ?1 WHERE state = 'open'
                AND url = (SELECT url FROM suggestion WHERE id = ?2) RETURNING profile_id",
        )
        .bind(venue)
        .bind(id)
        .fetch_all(&self.db)
        .await?;
        for p in people {
            self.set_follow(p, "venue", venue, true).await?;
        }
        Ok(())
    }

    /// Answers with the facts that make them recognisable elsewhere, to take along.
    pub async fn answers_to_take(&self, profile: i64) -> Result<Vec<Taken>> {
        Ok(sqlx::query_as(
            "SELECT e.title, e.start_date, v.name AS venue, f.answer,
                EXISTS (SELECT 1 FROM purchase p
                    WHERE p.event_id = e.id AND p.profile_id = f.profile_id) AS bought, s.liked FROM feedback f
             JOIN event e ON e.id = f.event_id JOIN venue v ON v.id = e.venue_id
             LEFT JOIN seen s ON s.event_id = f.event_id AND s.profile_id = f.profile_id
             WHERE f.profile_id = ? ORDER BY e.start_date",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?)
    }

    /// An artist by name, added if nobody here has heard of them: people may follow somebody
    /// who plays nowhere near at the moment. A name somebody removed is back, too.
    pub async fn artist_named(&self, name: &str) -> Result<i64> {
        self.allow_name(name).await?;
        if let Some(id) = self.artist_called(name).await? {
            return Ok(id);
        }
        sqlx::query("INSERT INTO artist (name) VALUES (?) ON CONFLICT DO NOTHING")
            .bind(name)
            .execute(&self.db)
            .await?;
        Ok(
            sqlx::query_scalar("SELECT id FROM artist WHERE name = ? COLLATE NOCASE")
                .bind(name)
                .fetch_one(&self.db)
                .await?,
        )
    }

    /// Part of the daily tidying.
    pub(crate) async fn tidy_accounts(&self, now: DateTime<Utc>) -> Result<()> {
        for sql in [
            "DELETE FROM ticket WHERE expires_at < ?",
            "DELETE FROM invite WHERE expires_at < ? OR uses_left < 1",
        ] {
            sqlx::query(sql).bind(now).execute(&self.db).await?;
        }
        sqlx::query("DELETE FROM session WHERE seen_at < ?")
            .bind(now - Duration::days(FORGET_DEVICE))
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM suggestion WHERE state != 'open' AND created_at < ?")
            .bind(now - Duration::days(180))
            .execute(&self.db)
            .await?;
        Ok(())
    }
}

#[derive(Debug, Clone, FromRow, serde::Serialize, serde::Deserialize)]
pub struct Taken {
    pub title: String,
    pub start_date: DateTime<Utc>,
    pub venue: String,
    pub answer: String,
    #[serde(default)]
    pub bought: bool,
    /// How it was, if they said so.
    #[serde(default)]
    pub liked: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn invitations_are_used_up_and_tickets_work_once() {
        let s = Store::in_memory().await.unwrap();
        s.add_invite(Role::Curator, 1, 14).await.unwrap();
        let code = s.invites().await.unwrap()[0].code.clone();
        assert_eq!(s.take_invite(&code).await.unwrap(), Some(Role::Curator));
        assert_eq!(s.take_invite(&code).await.unwrap(), None);
        let t = |minutes| Ticket {
            kind: "login".into(),
            email: "a@b.example".into(),
            profile_id: None,
            name: String::new(),
            expires_at: Utc::now() + Duration::minutes(minutes),
        };
        s.add_ticket("x", &t(5)).await.unwrap();
        s.add_ticket("late", &t(-1)).await.unwrap();
        assert!(s.take_ticket("x").await.unwrap().is_some());
        assert!(s.take_ticket("x").await.unwrap().is_none());
        assert!(s.take_ticket("late").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn roles_addresses_and_devices() {
        let s = Store::in_memory().await.unwrap();
        let owner = s.create_profile("Ich", true).await.unwrap();
        let jana = s.create_profile("Jana", false).await.unwrap();
        assert_eq!((owner.role, jana.role), (Role::Admin, Role::Member));
        s.set_role(owner.id, Role::Member).await.unwrap();
        assert_eq!(s.owner().await.unwrap().unwrap().role, Role::Admin);
        assert!(s.set_email(owner.id, Some("a@b.example")).await.unwrap());
        assert!(!s.set_email(jana.id, Some("a@b.example")).await.unwrap());

        s.open_session(jana.id, "d", "a", "Telefon", Utc::now())
            .await
            .unwrap();
        let who = s.profile_by_session("d").await.unwrap().unwrap();
        assert_eq!(who.id, jana.id);
        s.close_all_sessions(jana.id).await.unwrap();
        assert!(s.profile_by_session("d").await.unwrap().is_none());
        assert!(s.profile_by_secret(&jana.secret).await.unwrap().is_none());
    }
}
