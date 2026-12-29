//! What was on at a venue, also long ago (ADR 0053): the ground for what venues and artists are
//! known for.

use crate::{DbType, Result, Store};
use chrono::{DateTime, Duration, Utc};
use sqlx::FromRow;

/// Events are forgotten after so many days, unless somebody went there.
pub(crate) const EVENT_DAYS: i64 = 90;
/// What they said about genres stays longer. Venues change.
const EVENING_DAYS: i64 = 3 * 365;

/// One public event, coming or past.
#[derive(Debug, Clone, FromRow)]
pub struct EveningRow {
    /// Of the event, as long as there is one.
    pub event_id: Option<i64>,
    pub venue_id: String,
    pub title: String,
    #[sqlx(try_from = "String")]
    pub schema_type: DbType,
    /// The last one, for what is on for longer: an exhibition is as new as its last day.
    pub day: DateTime<Utc>,
    /// Who organises it and has no place of their own.
    pub organiser: Option<String>,
    pub description: Option<String>,
    /// As its page named them, one per line.
    pub genres: String,
    /// A person said so, and nobody else is asked (ADR 0055).
    pub by_hand: bool,
    artist_ids: String,
}

impl EveningRow {
    /// The venue and the organiser.
    pub fn houses(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.venue_id.as_str()).chain(self.organiser.as_deref())
    }

    pub fn artists(&self) -> impl Iterator<Item = i64> + '_ {
        self.artist_ids.split(',').filter_map(|a| a.parse().ok())
    }
}

/// An event `e`, as an [`EveningRow`].
const COMING: &str = "SELECT e.id AS event_id, e.venue_id, e.title, e.schema_type,
        coalesce(e.end_date, e.start_date) AS day, own.id AS organiser, e.description, coalesce(g.genres, r.genres, '') AS genres,
        g.event_id IS NOT NULL AS by_hand,
        coalesce((SELECT group_concat(artist_id) FROM event_artist WHERE event_id = e.id), '') AS artist_ids
    FROM event e LEFT JOIN research r ON r.event_id = e.id AND r.state = 'done'
        LEFT JOIN event_genres g ON g.event_id = e.id
        LEFT JOIN (SELECT o.event_id, min(c.venue_id) AS id FROM channel c
            JOIN channel t ON t.url = c.url AND t.kind = 'tour'
            JOIN observation o ON o.channel_id = t.id
            WHERE c.roams GROUP BY o.event_id) own ON own.event_id = e.id
    WHERE e.visibility != 'private' AND e.status != 'cancelled'";

impl Store {
    /// Everything we know to be or have been on, at one venue and its houses, by one
    /// organiser, or everywhere.
    pub async fn evenings(&self, venue: Option<&str>) -> Result<Vec<EveningRow>> {
        let there = "(?1 IS NULL OR venue_id = ?1 OR organiser = ?1
            OR venue_id IN (SELECT id FROM venue WHERE part_of = ?1))";
        let past = there.replace("organiser", "organiser_id");
        let sql = format!(
            "SELECT * FROM ({COMING}) WHERE {there}
             UNION ALL
             SELECT NULL, venue_id, title, schema_type, day, organiser_id AS organiser, NULL, genres, by_hand,
                coalesce((SELECT group_concat(artist_id) FROM past_act WHERE evening_id = p.id), '')
             FROM past_evening p WHERE {past}"
        );
        Ok(sqlx::query_as(&sql).bind(venue).fetch_all(&self.db).await?)
    }

    /// Lets go of events that ended long ago, and keeps what they said about genres. `own` tells
    /// the genres an event names itself, one per line. The rest is for [`Store::tidy`].
    pub async fn retire(
        &self,
        now: DateTime<Utc>,
        own: impl Fn(&EveningRow) -> String,
    ) -> Result<()> {
        let sql = format!(
            "{COMING} AND coalesce(e.end_date, e.start_date) < ?
                AND e.id NOT IN (SELECT event_id FROM feedback WHERE answer = 'yes'
                    UNION SELECT event_id FROM seen UNION SELECT event_id FROM purchase)"
        );
        let old: Vec<EveningRow> = sqlx::query_as(&sql)
            .bind(now - Duration::days(EVENT_DAYS))
            .fetch_all(&self.db)
            .await?;
        for e in old {
            let genres = own(&e);
            let mut tx = self.db.begin().await?;
            // An evening that names neither genres nor people has nothing to tell.
            if !genres.is_empty() || !e.artist_ids.is_empty() {
                let id = sqlx::query(
                    "INSERT INTO past_evening (venue_id, title, schema_type, day, genres, organiser_id, by_hand, source)
                     SELECT venue_id, title, schema_type, coalesce(end_date, start_date), ?2, ?3, ?4, coalesce(url,
                        (SELECT c.url FROM observation o JOIN channel c ON c.id = o.channel_id
                         WHERE o.event_id = event.id ORDER BY o.echo, o.id LIMIT 1), '')
                     FROM event WHERE id = ?1",
                )
                .bind(e.event_id)
                .bind(genres)
                .bind(&e.organiser)
                .bind(e.by_hand)
                .execute(&mut *tx)
                .await?
                .last_insert_rowid();
                sqlx::query(
                    "INSERT INTO past_act (evening_id, artist_id)
                     SELECT ?2, artist_id FROM event_artist WHERE event_id = ?1",
                )
                .bind(e.event_id)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("DELETE FROM event WHERE id = ?")
                .bind(e.event_id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
        }
        sqlx::query("DELETE FROM past_evening WHERE day < ?")
            .bind(now - Duration::days(EVENING_DAYS))
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Somebody looks at an artist nobody has been asked about: next in line. Only for those who
    /// were on a public programme here.
    pub async fn wonder(&self, artist: i64, now: DateTime<Utc>) -> Result<bool> {
        let done = sqlx::query(
            "INSERT OR IGNORE INTO artist_profile (artist_id, state, next_at, changed_at)
             SELECT ?1, 'waiting', ?2, ?2 WHERE EXISTS (SELECT 1 FROM past_act WHERE artist_id = ?1)
                OR EXISTS (SELECT 1 FROM event_artist ea JOIN event e ON e.id = ea.event_id
                    JOIN observation o ON o.event_id = e.id
                    WHERE ea.artist_id = ?1 AND e.visibility != 'private' AND o.extractor != 'demo')",
        )
        .bind(artist)
        .bind(now)
        .execute(&self.db)
        .await?;
        Ok(done.rows_affected() > 0)
    }
}
