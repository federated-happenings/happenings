//! How many jobs ran on which day, and which ones have a time to begin.

use crate::{Result, Store};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use sqlx::FromRow;

/// Days to look back on, with some to spare.
const KEPT_DAYS: i64 = 30;

/// The page of an event that is read again.
#[derive(Debug, Clone, FromRow)]
pub struct Planned {
    pub event_id: i64,
    pub title: String,
    pub venue: String,
    /// It could not be read yet.
    pub waits: bool,
    pub next_at: DateTime<Utc>,
}

/// When something is due that is read every so many hours, the first one not before now.
pub(crate) fn times(
    last: Option<DateTime<Utc>>,
    first: i64,
    then: i64,
    now: DateTime<Utc>,
    until: DateTime<Utc>,
) -> Vec<DateTime<Utc>> {
    let mut at = last.map_or(now, |t| t + Duration::hours(first)).max(now);
    let mut all = Vec::new();
    while at < until {
        all.push(at);
        at += Duration::hours(then.max(1));
    }
    all
}

impl Store {
    pub async fn count_job(&self, day: NaiveDate, kind: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO job_log (day, kind, n) VALUES (?1, ?2, 1)
             ON CONFLICT (day, kind) DO UPDATE SET n = n + 1",
        )
        .bind(day.to_string())
        .bind(kind)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Day, kind and number, the most frequent kind first.
    pub async fn jobs_since(&self, day: NaiveDate) -> Result<Vec<(NaiveDate, String, i64)>> {
        let rows: Vec<(String, String, i64)> = sqlx::query_as(
            "SELECT day, kind, n FROM job_log WHERE day >= ? ORDER BY day, n DESC, kind",
        )
        .bind(day.to_string())
        .fetch_all(&self.db)
        .await?;
        let rows = rows.into_iter();
        Ok(rows
            .filter_map(|(day, kind, n)| Some((day.parse().ok()?, kind, n)))
            .collect())
    }

    pub(crate) async fn tidy_jobs(&self, now: DateTime<Utc>) -> Result<()> {
        sqlx::query("DELETE FROM job_log WHERE day < ?")
            .bind((now - Duration::days(KEPT_DAYS)).date_naive().to_string())
            .execute(&self.db)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_time_is_not_in_the_past() {
        let now = Utc::now();
        let day = |n: i64| now + Duration::days(n);
        assert_eq!(times(None, 72, 72, now, day(7)), [day(0), day(3), day(6)]);
        assert_eq!(times(Some(day(-1)), 72, 72, now, day(7)), [day(2), day(5)]);
        assert_eq!(times(Some(day(-9)), 72, 72, now, day(2)), [day(0)]);
    }

    #[tokio::test]
    async fn jobs_are_counted_by_day_and_kind() {
        let store = Store::in_memory().await.unwrap();
        let today = Utc::now().date_naive();
        for kind in ["seiten", "programme", "seiten"] {
            store.count_job(today, kind).await.unwrap();
        }
        let old = today - Duration::days(40);
        store.count_job(old, "seiten").await.unwrap();
        store.tidy_jobs(Utc::now()).await.unwrap();
        let all = store.jobs_since(old).await.unwrap();
        assert_eq!(
            all,
            [(today, "seiten".into(), 2), (today, "programme".into(), 1)]
        );
    }
}
