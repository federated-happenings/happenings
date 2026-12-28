//! Questions to the language model: how many were asked, what for, and how many are left.

use crate::{Result, Store};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use sqlx::FromRow;

/// Questions for other instances. They have a limit of their own.
pub const LENT: &str = "lent";
/// Days the numbers are kept.
const KEPT: i64 = 60;

/// What may be asked at most.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub day: u32,
    pub week: Option<u32>,
    /// A day, for others. Only counts if the question is for others.
    pub lent: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, FromRow)]
pub struct Asked {
    pub today: u32,
    pub week: u32,
    pub lent: u32,
}

/// What one source has cost.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct Usage {
    pub what: String,
    /// `venue:<id>`, `artist:<id>` or empty.
    pub source: String,
    /// Of the venue or artist. Empty if it is gone.
    pub name: String,
    pub week: u32,
    pub week_before: u32,
}

impl Store {
    /// Counts one question, unless a limit is reached. One statement, so that two questions at
    /// once cannot both be the last one. `monday`: when the week began.
    pub async fn count_question(
        &self,
        today: NaiveDate,
        monday: NaiveDate,
        what: &str,
        source: &str,
        limits: Limits,
    ) -> Result<bool> {
        let done = sqlx::query(
            "INSERT INTO question (day, what, source, n) SELECT ?1, ?3, ?4, 1
             WHERE (SELECT coalesce(sum(n), 0) FROM question WHERE day = ?1) < ?5
                AND (?6 IS NULL OR (SELECT coalesce(sum(n), 0) FROM question WHERE day >= ?2) < ?6)
                AND (?7 IS NULL OR (SELECT coalesce(sum(n), 0) FROM question WHERE day = ?1 AND what = ?8) < ?7)
             ON CONFLICT (day, what, source) DO UPDATE SET n = n + 1",
        )
        .bind(today)
        .bind(monday)
        .bind(what)
        .bind(source)
        .bind(limits.day)
        .bind(limits.week)
        .bind(limits.lent)
        .bind(LENT)
        .execute(&self.db)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Takes one question back that was counted, but never reached the model.
    pub async fn uncount_question(&self, day: NaiveDate, what: &str, source: &str) -> Result<()> {
        sqlx::query(
            "UPDATE question SET n = n - 1 WHERE day = ? AND what = ? AND source = ? AND n > 0",
        )
        .bind(day)
        .bind(what)
        .bind(source)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn asked(&self, today: NaiveDate, monday: NaiveDate) -> Result<Asked> {
        Ok(sqlx::query_as(
            "SELECT coalesce(sum(n) FILTER (WHERE day = ?1), 0) AS today,
                coalesce(sum(n), 0) AS week,
                coalesce(sum(n) FILTER (WHERE day = ?1 AND what = ?3), 0) AS lent
             FROM question WHERE day >= ?2",
        )
        .bind(today)
        .bind(monday)
        .bind(LENT)
        .fetch_one(&self.db)
        .await?)
    }

    /// This week and the one before, by source and by what was asked.
    pub async fn usage(&self, monday: NaiveDate) -> Result<Vec<Usage>> {
        Ok(sqlx::query_as(
            "SELECT q.what, q.source, coalesce(v.name, a.name, '') AS name,
                coalesce(sum(q.n) FILTER (WHERE q.day >= ?1), 0) AS week,
                coalesce(sum(q.n) FILTER (WHERE q.day < ?1), 0) AS week_before
             FROM question q
                LEFT JOIN venue v ON q.source = 'venue:' || v.id AND v.profile_id IS NULL
                LEFT JOIN artist a ON q.source = 'artist:' || a.id
             WHERE q.day >= ?2 AND q.n > 0 GROUP BY q.what, q.source ORDER BY q.source, q.what",
        )
        .bind(monday)
        .bind(monday - Duration::days(7))
        .fetch_all(&self.db)
        .await?)
    }

    /// There are questions again. Whatever was put off until one of these moments, because there
    /// were none, has its turn now.
    pub async fn wake(&self, put_off: [DateTime<Utc>; 2], now: DateTime<Utc>) -> Result<()> {
        for sql in [
            "UPDATE research SET next_at = ?3, note = CASE state WHEN 'waiting' THEN '' ELSE note END
                WHERE next_at IN (?1, ?2)",
            "UPDATE artist_profile SET next_at = ?3, note = '' WHERE next_at IN (?1, ?2)",
            "UPDATE pair SET next_at = ?3 WHERE next_at IN (?1, ?2)",
        ] {
            sqlx::query(sql)
                .bind(put_off[0])
                .bind(put_off[1])
                .bind(now)
                .execute(&self.db)
                .await?;
        }
        Ok(())
    }

    pub(crate) async fn tidy_questions(&self, now: DateTime<Utc>) -> Result<()> {
        sqlx::query("DELETE FROM question WHERE day < ?")
            .bind((now - Duration::days(KEPT)).date_naive())
            .execute(&self.db)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).unwrap()
    }

    #[tokio::test]
    async fn day_and_week_have_their_limits_and_sources_their_numbers() {
        let s = Store::in_memory().await.unwrap();
        let limits = Limits {
            day: 2,
            week: Some(3),
            lent: None,
        };
        // Monday is the 4th. The Sunday before belongs to the other week.
        let ask = |d, m, what: &'static str, source: &'static str, limits| {
            let s = s.clone();
            async move {
                s.count_question(day(d), day(m), what, source, limits)
                    .await
                    .unwrap()
            }
        };
        assert!(s
            .count_question(day(3), day(1), "event", "venue:hof", limits)
            .await
            .unwrap());
        assert!(ask(4, 4, "event", "venue:hof", limits).await);
        assert!(ask(4, 4, "event", "venue:hof", limits).await);
        assert!(!ask(4, 4, "event", "venue:hof", limits).await, "the day");
        let others = Limits {
            lent: Some(1),
            ..limits
        };
        assert!(ask(5, 4, LENT, "", others).await);
        assert!(!ask(5, 4, "event", "venue:hof", limits).await, "the week");
        let more = Limits {
            week: None,
            ..others
        };
        assert!(!ask(5, 4, LENT, "", more).await, "those for others");
        assert_eq!(
            s.asked(day(5), day(4)).await.unwrap(),
            Asked {
                today: 1,
                week: 3,
                lent: 1
            }
        );
        let usage = s.usage(day(4)).await.unwrap();
        let hof = usage.iter().find(|u| u.source == "venue:hof").unwrap();
        assert_eq!((hof.week, hof.week_before), (2, 1));
    }

    #[tokio::test]
    async fn questions_of_the_day_survive_the_update() {
        let s = Store::in_memory().await.unwrap();
        let sql = include_str!("../migrations/0030_questions.sql");
        sqlx::query("DROP TABLE question")
            .execute(&s.db)
            .await
            .unwrap();
        s.set_instance("model_day", "2027-01-05 12").await.unwrap();
        s.set_instance("lent_day", "2027-01-05 4").await.unwrap();
        sqlx::raw_sql(sql).execute(&s.db).await.unwrap();
        let asked = s.asked(day(5), day(4)).await.unwrap();
        assert_eq!((asked.today, asked.week, asked.lent), (12, 12, 4));
        assert_eq!(s.instance("model_day").await.unwrap(), None);
    }
}
