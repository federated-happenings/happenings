//! How many go to an event, without names (ADR 0061). People are counted once a night, so that
//! nobody can watch the number move while somebody answers.

use crate::{Result, Store};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use std::collections::HashMap;

/// So many people nobody named have to go, and so many others have to be around who are not
/// counted. Else a number would say who it is.
pub const CROWD: i64 = 3;
/// Whoever answered nothing for so long does not count as being around.
const AROUND_DAYS: i64 = 90;

impl Store {
    /// Counts, unless that was done on this day. Says whether it did.
    pub async fn count_heads(&self, today: NaiveDate) -> Result<bool> {
        let mut tx = self.db.begin().await?;
        let new = sqlx::query("UPDATE headcount_state SET day = ?1 WHERE day != ?1")
            .bind(today.to_string())
            .execute(&mut *tx)
            .await?;
        if new.rows_affected() == 0 {
            return Ok(false);
        }
        for sql in [
            "DELETE FROM headcount",
            "INSERT INTO headcount (event_id, profile_id)
                SELECT f.event_id, f.profile_id FROM feedback f JOIN event e ON e.id = f.event_id
                WHERE f.answer = 'yes' AND e.visibility != 'private'
                    AND f.answered_at >= (SELECT since FROM headcount_state)",
        ] {
            sqlx::query(sql).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// The date has moved: whoever wanted to go has not said so for the new one.
    pub(crate) async fn uncount(&self, event: i64) -> Result<()> {
        sqlx::query("DELETE FROM headcount WHERE event_id = ?")
            .bind(event)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Event → how many more go there than this person and those [`Store::company`] names. Only
    /// where nobody can tell who they are. Whoever switches counting off or keeps an event to
    /// themselves is out at once.
    pub async fn crowds(&self, profile: i64, now: DateTime<Utc>) -> Result<HashMap<i64, i64>> {
        // `known` would let this person see where they go. Whether that is mutual makes no
        // difference: else accepting and ending it would get around the limit.
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "WITH known AS (
                SELECT friend_id AS id FROM friend WHERE profile_id = ?1 AND allowed = 1
                UNION SELECT o.profile_id FROM circle_member me
                    JOIN circle_member o ON o.circle_id = me.circle_id AND o.shows
                    WHERE me.profile_id = ?1),
             named AS (
                SELECT o.friend_id AS id FROM friend o JOIN friend i
                    ON i.profile_id = o.friend_id AND i.friend_id = o.profile_id
                    WHERE o.profile_id = ?1 AND o.allowed = 1 AND i.allowed = 1
                UNION SELECT o.profile_id FROM circle_member me
                    JOIN circle_member o ON o.circle_id = me.circle_id AND o.shows
                    WHERE me.profile_id = ?1 AND me.shows),
             around AS (
                SELECT DISTINCT profile_id AS id FROM feedback
                WHERE answered_at >= ?3 AND profile_id != ?1
                    AND profile_id NOT IN (SELECT id FROM known)),
             counted AS (
                SELECT h.event_id, h.profile_id AS id,
                    h.profile_id NOT IN (SELECT id FROM known) AS stranger,
                    h.profile_id IN (SELECT id FROM around) AS near,
                    h.profile_id IN (SELECT id FROM named) AND EXISTS (SELECT 1 FROM feedback f
                        WHERE f.profile_id = h.profile_id AND f.event_id = h.event_id
                            AND f.answer = 'yes') AS seen
                FROM headcount h JOIN event e ON e.id = h.event_id
                    JOIN profile p ON p.id = h.profile_id
                WHERE h.profile_id != ?1 AND e.visibility != 'private'
                    AND coalesce(e.end_date, e.start_date) >= ?2
                    AND json_extract(p.settings, '$.counted') IS NOT 0
                    AND NOT EXISTS (SELECT 1 FROM discreet d
                        WHERE d.profile_id = h.profile_id AND d.event_id = h.event_id))
             SELECT event_id, sum(NOT seen) FROM counted GROUP BY event_id
             HAVING sum(stranger) >= ?4 AND (SELECT count(*) FROM around) - sum(near) >= ?4",
        )
        .bind(profile)
        .bind(now - Duration::hours(24))
        .bind(now - Duration::days(AROUND_DAYS))
        .bind(CROWD)
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Venue;
    use happenings_core::{Answer, EventCandidate, Visibility};

    struct Town {
        s: Store,
        people: Vec<i64>,
        /// Everybody said maybe to this one, so all are around.
        other: i64,
        event: i64,
        day: NaiveDate,
    }

    impl Town {
        async fn of(people: usize) -> Town {
            let s = Store::in_memory().await.unwrap();
            let venue = Venue {
                id: "hof".into(),
                name: "Hof".into(),
                ..Venue::default()
            };
            s.save_venue(&venue).await.unwrap();
            let mut ids = Vec::new();
            for i in 0..people {
                let name = format!("P{i}");
                ids.push(s.create_profile(&name, i == 0).await.unwrap().id);
            }
            let soon = Utc::now() + Duration::days(3);
            let enter = |title: &'static str| EventCandidate::new(title, soon);
            let event = s.enter(ids[0], "hof", &enter("Konzert")).await.unwrap();
            let other = s.enter(ids[0], "hof", &enter("Lesung")).await.unwrap();
            for p in &ids {
                s.answer(*p, other, Answer::Maybe, "web").await.unwrap();
            }
            let day = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
            Town {
                s,
                people: ids,
                other,
                event,
                day,
            }
        }

        async fn go(&self, who: std::ops::Range<usize>) {
            for p in &self.people[who] {
                let yes = self.s.answer(*p, self.event, Answer::Yes, "web");
                yes.await.unwrap();
            }
        }

        async fn night(&mut self) {
            self.day += Duration::days(1);
            assert!(self.s.count_heads(self.day).await.unwrap());
            assert!(!self.s.count_heads(self.day).await.unwrap());
        }

        /// What the first one reads.
        async fn sees(&self) -> Option<i64> {
            let all = self.s.crowds(self.people[0], Utc::now()).await.unwrap();
            assert!(!all.contains_key(&self.other), "maybe is no yes");
            all.get(&self.event).copied()
        }

        async fn off(&self, who: usize) {
            let all = self.s.profiles().await.unwrap();
            let mut p = all
                .into_iter()
                .find(|p| p.id == self.people[who])
                .unwrap()
                .settings;
            p.counted = Some(false);
            self.s.save_settings(self.people[who], &p).await.unwrap();
        }
    }

    #[tokio::test]
    async fn three_on_either_side() {
        let mut t = Town::of(8).await;
        // The one who looks and two others.
        t.go(0..3).await;
        t.night().await;
        assert_eq!(t.sees().await, None);
        t.go(3..4).await;
        assert_eq!(t.sees().await, None, "not before the night");
        t.night().await;
        assert_eq!(t.sees().await, Some(3));
        t.go(4..5).await;
        t.night().await;
        assert_eq!(t.sees().await, Some(4));
        // Of seven others five go: the two left would be told apart too easily.
        t.go(5..6).await;
        t.night().await;
        assert_eq!(t.sees().await, None);
    }

    #[tokio::test]
    async fn friends_do_not_make_a_crowd() {
        let mut t = Town::of(9).await;
        let (me, jana) = (t.people[0], t.people[1]);
        t.s.show_to(jana, me, true).await.unwrap();
        t.go(1..4).await;
        t.night().await;
        // Jana and two others. Neither accepting her nor ending it gives that away.
        for on in [true, false] {
            t.s.show_to(me, jana, on).await.unwrap();
            assert_eq!(t.sees().await, None);
        }
        t.go(4..5).await;
        t.night().await;
        assert_eq!(t.sees().await, Some(4), "not named, so she is one of them");
        t.s.show_to(me, jana, true).await.unwrap();
        assert_eq!(t.sees().await, Some(3), "besides Jana");
    }

    #[tokio::test]
    async fn whoever_does_not_want_to_is_out_at_once() {
        let mut t = Town::of(10).await;
        t.go(1..7).await;
        t.night().await;
        assert_eq!(t.sees().await, Some(6));
        t.off(1).await;
        assert_eq!(t.sees().await, Some(5));
        let quiet = t.people[2];
        t.s.set_discreet(quiet, t.event, true).await.unwrap();
        assert_eq!(t.sees().await, Some(4));
        t.s.delete_profile(t.people[3]).await.unwrap();
        assert_eq!(t.sees().await, Some(3));
        // Changing one's mind waits for the night like a yes does.
        let no = t.s.answer(t.people[4], t.event, Answer::No, "web");
        no.await.unwrap();
        assert_eq!(t.sees().await, Some(3));
        t.night().await;
        assert_eq!(t.sees().await, None);
    }

    #[tokio::test]
    async fn old_answers_and_private_events_are_not_counted() {
        let mut t = Town::of(9).await;
        t.go(1..5).await;
        sqlx::query("UPDATE headcount_state SET since = ?")
            .bind(Utc::now() + Duration::seconds(1))
            .execute(&t.s.db)
            .await
            .unwrap();
        t.night().await;
        assert_eq!(t.sees().await, None, "answered before anybody counted");

        let mut t = Town::of(9).await;
        t.go(1..5).await;
        t.night().await;
        assert_eq!(t.sees().await, Some(4));
        sqlx::query("UPDATE event SET visibility = ? WHERE id = ?")
            .bind(Visibility::Private.as_str())
            .bind(t.event)
            .execute(&t.s.db)
            .await
            .unwrap();
        assert_eq!(t.sees().await, None);
        t.night().await;
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM headcount")
            .fetch_one(&t.s.db)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }
}
