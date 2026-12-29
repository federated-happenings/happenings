//! Friends: two people who see where the other goes (ADR 0050, 0062). Nobody sees a name unless
//! both share with each other.

use crate::{Result, Store};
use chrono::{DateTime, Duration, Utc};
use sqlx::FromRow;
use std::collections::HashSet;

/// Two people, seen by one of them.
#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Friend {
    pub id: i64,
    pub name: String,
    /// I have asked them.
    pub i_want: bool,
    /// They want to share with me. Alone that shows nothing.
    pub shows_me: bool,
    /// They have asked me.
    pub they_want: bool,
    /// I want to share with them. `None`: not decided.
    pub i_show: Option<bool>,
}

impl Friend {
    /// Both share, so each sees where the other goes.
    pub fn together(&self) -> bool {
        self.shows_me && self.i_show == Some(true)
    }

    /// Waits for my answer.
    pub fn asks(&self) -> bool {
        (self.they_want || self.shows_me) && self.i_show.is_none()
    }

    /// Waits for theirs, or was told no without hearing of it.
    pub fn asked(&self) -> bool {
        !self.shows_me && self.i_show == Some(true)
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

    /// `profile` shares with `friend` and asks for the same.
    pub async fn befriend(&self, profile: i64, friend: i64) -> Result<()> {
        self.show_to(profile, friend, true).await?;
        self.want(profile, friend, true).await
    }

    /// As if `profile` had never asked. What the other one said stays.
    pub async fn take_back(&self, profile: i64, friend: i64) -> Result<()> {
        sqlx::query("UPDATE friend SET allowed = NULL WHERE profile_id = ? AND friend_id = ?")
            .bind(friend)
            .bind(profile)
            .execute(&self.db)
            .await?;
        self.want(profile, friend, false).await
    }

    /// `profile` asks `friend`, or no longer. What the other one said stays,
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

    /// `profile` shares with `viewer`, or does not. Only ever called for whoever is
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

    /// Who goes where, of those who share with them and they with those: friends, members of a
    /// circle who both show it where they go, and at an event for a circle everybody in it. Only a yes to something that is not over,
    /// never a private event, nor what somebody keeps to themselves.
    pub async fn company(&self, profile: i64, now: DateTime<Utc>) -> Result<Vec<Goes>> {
        Ok(sqlx::query_as(
            "WITH shown AS (
                SELECT o.friend_id AS id FROM friend o JOIN friend i
                    ON i.profile_id = o.friend_id AND i.friend_id = o.profile_id
                    WHERE o.profile_id = ?1 AND o.allowed = 1 AND i.allowed = 1
                UNION SELECT o.profile_id FROM circle_member me
                    JOIN circle_member o ON o.circle_id = me.circle_id AND o.shows
                    WHERE me.profile_id = ?1 AND me.shows)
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
        // What was agreed before ADR 0062 went one way. It shows nothing until Ben shares, too.
        s.show_to(anna, ben, true).await.unwrap();
        assert_eq!(sees().await, none);
        assert!(s.friends(ben).await.unwrap()[0].asks());
        assert!(s.friends(anna).await.unwrap()[0].asked());
        s.befriend(ben, anna).await.unwrap();
        assert!(s.friends(anna).await.unwrap()[0].together());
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

        // A no ends it for both and outlasts asking again.
        s.answer(ben, public, Answer::Yes, "web").await.unwrap();
        assert_eq!(s.company(anna, Utc::now()).await.unwrap().len(), 1);
        s.show_to(anna, ben, false).await.unwrap();
        assert!(s.company(anna, Utc::now()).await.unwrap().is_empty());
        s.take_back(ben, anna).await.unwrap();
        assert!(s.friends(ben).await.unwrap().is_empty());
        s.befriend(ben, anna).await.unwrap();
        assert_eq!(sees().await, none);
        assert!(!s.friends(anna).await.unwrap()[0].asks());
        assert!(s.friends(ben).await.unwrap()[0].asked());
        s.delete_profile(ben).await.unwrap();
        assert!(s.friends(anna).await.unwrap().is_empty());
    }
}
