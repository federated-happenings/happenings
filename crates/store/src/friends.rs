//! Friends: who sees where somebody goes (ADR 0050). Both sides have to agree, and only the one
//! whose answers it is about decides whether they are shown.

use crate::{Result, Store};
use chrono::{DateTime, Duration, Utc};
use sqlx::FromRow;
use std::collections::HashSet;

/// Two people, seen by one of them.
#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Friend {
    pub id: i64,
    pub name: String,
    /// I want to see where they go.
    pub i_want: bool,
    /// They let me.
    pub shows_me: bool,
    /// They want to see where I go.
    pub they_want: bool,
    /// I let them. `None`: not decided.
    pub i_show: Option<bool>,
}

impl Friend {
    pub fn i_see(&self) -> bool {
        self.i_want && self.shows_me
    }

    pub fn sees_me(&self) -> bool {
        self.they_want && self.i_show == Some(true)
    }

    /// Waits for my answer.
    pub fn asks(&self) -> bool {
        self.they_want && self.i_show.is_none()
    }
}

/// Somebody goes to an event and lets this person know.
#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Goes {
    pub event_id: i64,
    pub friend_id: i64,
    pub name: String,
    pub answered_at: DateTime<Utc>,
}

impl Store {
    /// Everybody they have something to do with, by name.
    pub async fn friends(&self, profile: i64) -> Result<Vec<Friend>> {
        Ok(sqlx::query_as(
            "SELECT p.id, p.name, coalesce(o.wants, 0) AS i_want, coalesce(o.allowed, 0) AS shows_me,
                coalesce(i.wants, 0) AS they_want, i.allowed AS i_show
             FROM profile p
             LEFT JOIN friend o ON o.profile_id = ?1 AND o.friend_id = p.id
             LEFT JOIN friend i ON i.friend_id = ?1 AND i.profile_id = p.id
             WHERE coalesce(o.wants, 0) OR coalesce(o.allowed, 0)
                OR coalesce(i.wants, 0) OR coalesce(i.allowed, 0)
             ORDER BY lower(p.name), p.id",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?)
    }

    /// `profile` wants to see where `friend` goes, or no longer. What the other one said stays,
    /// so asking again does not help against a no.
    pub async fn want(&self, profile: i64, friend: i64, on: bool) -> Result<()> {
        sqlx::query(
            "INSERT INTO friend (profile_id, friend_id, wants, changed_at) VALUES (?, ?, ?, ?)
             ON CONFLICT DO UPDATE SET wants = excluded.wants, changed_at = excluded.changed_at",
        )
        .bind(profile)
        .bind(friend)
        .bind(on)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// `profile` lets `viewer` see where they go, or does not. Only ever called for whoever is
    /// asking: nobody decides this for somebody else.
    pub async fn show_to(&self, profile: i64, viewer: i64, on: bool) -> Result<()> {
        sqlx::query(
            "INSERT INTO friend (profile_id, friend_id, allowed, changed_at) VALUES (?, ?, ?, ?)
             ON CONFLICT DO UPDATE SET allowed = excluded.allowed, changed_at = excluded.changed_at",
        )
        .bind(viewer)
        .bind(profile)
        .bind(on)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Who goes where, of those who let them know: friends, circles that see where somebody goes,
    /// and at an event for a circle everybody in it. Only a yes to something that is not over,
    /// never a private event, nor what somebody keeps to themselves.
    pub async fn company(&self, profile: i64, now: DateTime<Utc>) -> Result<Vec<Goes>> {
        Ok(sqlx::query_as(
            "WITH shown AS (
                SELECT friend_id AS id FROM friend WHERE profile_id = ?1 AND wants AND allowed = 1
                UNION SELECT o.profile_id FROM circle_member me
                    JOIN circle_member o ON o.circle_id = me.circle_id AND o.shows
                    WHERE me.profile_id = ?1)
             SELECT f.event_id, p.id AS friend_id, p.name, f.answered_at
             FROM feedback f JOIN event e ON e.id = f.event_id JOIN profile p ON p.id = f.profile_id
             WHERE f.answer = 'yes' AND f.profile_id != ?1
                AND coalesce(e.end_date, e.start_date) >= ?2
                AND CASE e.visibility WHEN 'private' THEN
                    EXISTS (SELECT 1 FROM circle_member me JOIN circle_member o USING (circle_id)
                        WHERE me.circle_id = e.circle_id AND me.profile_id = ?1
                            AND o.profile_id = f.profile_id)
                    ELSE f.profile_id IN (SELECT id FROM shown) END
                AND NOT EXISTS (SELECT 1 FROM discreet d
                    WHERE d.profile_id = f.profile_id AND d.event_id = f.event_id)
             ORDER BY f.event_id, lower(p.name), p.id",
        )
        .bind(profile)
        .bind(now - Duration::hours(24))
        .fetch_all(&self.db)
        .await?)
    }

    /// Events they keep to themselves.
    pub async fn discreet(&self, profile: i64) -> Result<HashSet<i64>> {
        let ids: Vec<i64> =
            sqlx::query_scalar("SELECT event_id FROM discreet WHERE profile_id = ?")
                .bind(profile)
                .fetch_all(&self.db)
                .await?;
        Ok(ids.into_iter().collect())
    }

    pub async fn set_discreet(&self, profile: i64, event: i64, on: bool) -> Result<()> {
        let sql = match on {
            true => {
                "INSERT INTO discreet (profile_id, event_id) VALUES (?, ?) ON CONFLICT DO NOTHING"
            }
            false => "DELETE FROM discreet WHERE profile_id = ? AND event_id = ?",
        };
        sqlx::query(sql)
            .bind(profile)
            .bind(event)
            .execute(&self.db)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Venue;
    use happenings_core::{Answer, EventCandidate, Visibility};

    #[tokio::test]
    async fn both_have_to_agree() {
        let s = Store::in_memory().await.unwrap();
        let anna = s.create_profile("Anna", true).await.unwrap().id;
        let ben = s.create_profile("Ben", false).await.unwrap().id;
        let venue = Venue {
            id: "hof".into(),
            name: "Hof".into(),
            ..Venue::default()
        };
        s.save_venue(&venue).await.unwrap();
        let soon = Utc::now() + Duration::days(3);
        let public = EventCandidate::new("Konzert", soon);
        let private = EventCandidate {
            visibility: Visibility::Private,
            ..EventCandidate::new("Geburtstag", soon)
        };
        let public = s.enter(anna, "hof", &public).await.unwrap();
        let private = s.enter(anna, "hof", &private).await.unwrap();
        for e in [public, private] {
            s.answer(anna, e, Answer::Yes, "web").await.unwrap();
        }
        let sees = || async {
            let all = s.company(ben, Utc::now()).await.unwrap();
            all.into_iter().map(|g| g.event_id).collect::<Vec<_>>()
        };
        let none: Vec<i64> = Vec::new();
        assert_eq!(sees().await, none);
        s.want(ben, anna, true).await.unwrap();
        assert_eq!(sees().await, none, "asking is not enough");
        assert!(s.friends(anna).await.unwrap()[0].asks());
        s.show_to(anna, ben, true).await.unwrap();
        assert_eq!(sees().await, [public], "never the private one");
        assert!(s.company(anna, Utc::now()).await.unwrap().is_empty());

        s.set_discreet(anna, public, true).await.unwrap();
        assert_eq!(sees().await, none);
        s.answer(anna, public, Answer::Open, "web").await.unwrap();
        s.answer(anna, public, Answer::Yes, "web").await.unwrap();
        assert_eq!(sees().await, none, "outlives the answer");
        s.set_discreet(anna, public, false).await.unwrap();
        s.answer(anna, public, Answer::Maybe, "web").await.unwrap();
        assert_eq!(sees().await, none, "only a yes");
        s.answer(anna, public, Answer::Yes, "web").await.unwrap();
        assert_eq!(sees().await, [public]);

        // A no outlasts asking again.
        s.show_to(anna, ben, false).await.unwrap();
        s.want(ben, anna, false).await.unwrap();
        s.want(ben, anna, true).await.unwrap();
        assert_eq!(sees().await, none);
        assert!(!s.friends(anna).await.unwrap()[0].asks());

        // Offered before anybody asked.
        s.show_to(ben, anna, true).await.unwrap();
        let ben_to_anna = &s.friends(anna).await.unwrap()[0];
        assert!(ben_to_anna.shows_me && !ben_to_anna.i_see());
        s.delete_profile(ben).await.unwrap();
        assert!(s.friends(anna).await.unwrap().is_empty());
    }
}
