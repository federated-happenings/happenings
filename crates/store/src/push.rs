//! Browsers that show notifications, and what their people were told (ADR 0060).

use crate::{Result, Store};
use chrono::{DateTime, Duration, Utc};
use sqlx::FromRow;
use std::collections::HashMap;

/// A browser that has not taken anything for this long is gone.
const GIVE_UP: i64 = 14;

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct PushDevice {
    pub id: i64,
    pub profile_id: i64,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    pub device: String,
    pub created_at: DateTime<Utc>,
    pub failing_since: Option<DateTime<Utc>>,
}

/// An event as somebody knows it who wants to go.
#[derive(Debug, Clone, Copy, PartialEq, FromRow)]
pub struct CountedOn {
    pub start_date: DateTime<Utc>,
    pub all_day: bool,
    pub cancelled: bool,
}

const DEVICE: &str = "SELECT id, profile_id, endpoint, p256dh, auth, device, created_at,
    failing_since FROM push_device";

impl Store {
    /// Of one person, or everybody's.
    pub async fn push_devices(&self, profile: Option<i64>) -> Result<Vec<PushDevice>> {
        let sql = format!("{DEVICE} WHERE ?1 IS NULL OR profile_id = ?1 ORDER BY id");
        Ok(sqlx::query_as(&sql)
            .bind(profile)
            .fetch_all(&self.db)
            .await?)
    }

    /// `cookie` is the digest of what this browser is signed in with. A browser belongs to
    /// whoever asked last.
    pub async fn add_push_device(&self, cookie: &str, d: &PushDevice) -> Result<()> {
        if self.push_devices(Some(d.profile_id)).await?.is_empty() {
            // Nobody kept this up to date, and old news is no news.
            sqlx::query("DELETE FROM counted_on WHERE profile_id = ?")
                .bind(d.profile_id)
                .execute(&self.db)
                .await?;
        }
        sqlx::query(
            "INSERT INTO push_device (profile_id, cookie, endpoint, p256dh, auth, device, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (endpoint) DO UPDATE SET profile_id = excluded.profile_id,
                cookie = excluded.cookie, p256dh = excluded.p256dh, auth = excluded.auth,
                device = excluded.device, created_at = excluded.created_at, failing_since = NULL",
        )
        .bind(d.profile_id)
        .bind(cookie)
        .bind(&d.endpoint)
        .bind(&d.p256dh)
        .bind(&d.auth)
        .bind(&d.device)
        .bind(d.created_at)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn remove_push_device(&self, profile: i64, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM push_device WHERE profile_id = ? AND id = ?")
            .bind(profile)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// The push service gave this browser a new address.
    pub async fn forget_push_address(&self, profile: i64, endpoint: &str) -> Result<()> {
        sqlx::query("DELETE FROM push_device WHERE profile_id = ? AND endpoint = ?")
            .bind(profile)
            .bind(endpoint)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Somebody signs in where `old` was signed in before. The same person goes on hearing
    /// news there, anybody else must not hear theirs.
    pub async fn push_changes_hands(&self, old: &str, new: &str, profile: i64) -> Result<()> {
        sqlx::query("DELETE FROM push_device WHERE cookie = ? AND profile_id != ?")
            .bind(old)
            .bind(profile)
            .execute(&self.db)
            .await?;
        sqlx::query("UPDATE push_device SET cookie = ? WHERE cookie = ?")
            .bind(new)
            .bind(old)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn push_went(&self, id: i64, well: bool, now: DateTime<Utc>) -> Result<()> {
        let sql = match well {
            true => "UPDATE push_device SET failing_since = NULL WHERE id = ?2 AND ?1 IS NOT NULL",
            false => {
                "UPDATE push_device SET failing_since = coalesce(failing_since, ?1) WHERE id = ?2"
            }
        };
        sqlx::query(sql)
            .bind(now)
            .bind(id)
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM push_device WHERE failing_since < ?")
            .bind(now - Duration::days(GIVE_UP))
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn counted_on(&self, profile: i64) -> Result<HashMap<i64, CountedOn>> {
        #[derive(FromRow)]
        struct Row {
            event_id: i64,
            #[sqlx(flatten)]
            known: CountedOn,
        }
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT event_id, start_date, all_day, cancelled FROM counted_on WHERE profile_id = ?",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().map(|r| (r.event_id, r.known)).collect())
    }

    /// `None`: they do not want to go any more.
    pub async fn count_on(&self, profile: i64, event: i64, known: Option<CountedOn>) -> Result<()> {
        let Some(k) = known else {
            sqlx::query("DELETE FROM counted_on WHERE profile_id = ? AND event_id = ?")
                .bind(profile)
                .bind(event)
                .execute(&self.db)
                .await?;
            return Ok(());
        };
        sqlx::query(
            "INSERT OR REPLACE INTO counted_on (profile_id, event_id, start_date, all_day, cancelled)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(profile)
        .bind(event)
        .bind(k.start_date)
        .bind(k.all_day)
        .bind(k.cancelled)
        .execute(&self.db)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browser(profile_id: i64, name: &str) -> PushDevice {
        PushDevice {
            id: 0,
            profile_id,
            endpoint: format!("https://push.example/{name}"),
            p256dh: "p".into(),
            auth: "a".into(),
            device: name.into(),
            created_at: Utc::now(),
            failing_since: None,
        }
    }

    #[tokio::test]
    async fn signed_out_means_silent() {
        let s = Store::in_memory().await.unwrap();
        let anna = s.create_profile("Anna", true).await.unwrap().id;
        let ben = s.create_profile("Ben", false).await.unwrap().id;
        let all = |who| {
            let s = s.clone();
            async move {
                let all = s.push_devices(Some(who)).await.unwrap();
                all.into_iter().map(|d| d.device).collect::<Vec<_>>()
            }
        };
        for (cookie, name) in [("one", "phone"), ("two", "laptop"), ("link", "tablet")] {
            if cookie != "link" {
                s.open_session(anna, cookie, cookie, name, Utc::now())
                    .await
                    .unwrap();
            }
            let d = browser(anna, name);
            s.add_push_device(cookie, &d).await.unwrap();
            s.add_push_device(cookie, &d).await.unwrap();
        }
        assert_eq!(all(anna).await, ["phone", "laptop", "tablet"]);
        s.close_session(anna, "one").await.unwrap();
        assert_eq!(all(anna).await, ["laptop", "tablet"]);

        // Anna signs in anew on the laptop, then Ben does.
        s.push_changes_hands("two", "three", anna).await.unwrap();
        assert_eq!(all(anna).await, ["laptop", "tablet"]);
        s.push_changes_hands("three", "four", ben).await.unwrap();
        assert_eq!(all(anna).await, ["tablet"]);
        assert!(all(ben).await.is_empty(), "nobody is signed up unasked");

        // The tablet came with a personal link and has no session of its own.
        s.close_all_sessions(anna).await.unwrap();
        assert!(all(anna).await.is_empty());
    }

    #[tokio::test]
    async fn a_browser_that_is_gone_is_forgotten() {
        let s = Store::in_memory().await.unwrap();
        let anna = s.create_profile("Anna", true).await.unwrap().id;
        s.add_push_device("one", &browser(anna, "phone"))
            .await
            .unwrap();
        let id = s.push_devices(None).await.unwrap()[0].id;
        let now = Utc::now();
        s.push_went(id, false, now).await.unwrap();
        s.push_went(id, false, now + Duration::days(13))
            .await
            .unwrap();
        s.push_went(id, true, now + Duration::days(13))
            .await
            .unwrap();
        s.push_went(id, false, now + Duration::days(15))
            .await
            .unwrap();
        assert_eq!(s.push_devices(None).await.unwrap().len(), 1);
        s.push_went(id, false, now + Duration::days(30))
            .await
            .unwrap();
        assert!(s.push_devices(None).await.unwrap().is_empty());
    }
}
