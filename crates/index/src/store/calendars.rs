//! Calendars, and what other networks have been told (ADR 0049).

use super::{Result, Store};
use chrono::{DateTime, Duration, Utc};
use happenings_network::Venue;
use sqlx::FromRow;

/// New events a calendar tells within a day. A season's programme that is published in one go
/// would fill everybody's timeline otherwise.
pub const PER_DAY: i64 = 5;
/// After a disappearance, before it is told. Readers lose an event for a day now and then, and
/// what was deleted elsewhere may not come back under its old address.
const GRACE: Duration = Duration::hours(24);
/// Ends every name, because the name is all that some apps show. The plain one is left to the
/// venue itself.
const UNOFFICIAL: &str = "inoffiziell";

#[derive(Debug, Clone, FromRow)]
pub struct Calendar {
    pub handle: String,
    pub author: String,
    pub venue: String,
    pub created_at: i64,
    pub closed_at: Option<i64>,
}

/// An event whose record is another one than last time.
#[derive(Debug, Clone, FromRow)]
pub struct News {
    pub author: String,
    pub id: String,
    pub venue: String,
    pub seq: i64,
    pub ends: i64,
}

#[derive(Debug, Clone, FromRow)]
pub struct Told {
    pub network: String,
    pub author: String,
    pub id: String,
    pub handle: String,
    pub seq: i64,
    pub digest: String,
    pub first: i64,
    pub changed: i64,
    pub ends: i64,
    pub loud: bool,
    pub gone: bool,
}

fn ms(t: DateTime<Utc>) -> i64 {
    t.timestamp_millis()
}

/// "Café Ada & Söhne" → "cafe_ada_soehne". Only what every network accepts in a name.
fn plain(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        let plain = match c {
            'ä' => "ae",
            'ö' => "oe",
            'ü' => "ue",
            'ß' => "ss",
            'à' | 'á' | 'â' | 'ã' | 'å' => "a",
            'è' | 'é' | 'ê' | 'ë' => "e",
            'ì' | 'í' | 'î' | 'ï' => "i",
            'ò' | 'ó' | 'ô' | 'õ' | 'ø' => "o",
            'ù' | 'ú' | 'û' => "u",
            'ç' => "c",
            'ñ' => "n",
            c if c.is_ascii_alphanumeric() => {
                out.push(c);
                continue;
            }
            _ if out.ends_with('_') || out.is_empty() => continue,
            _ => "_",
        };
        out.push_str(plain);
    }
    let short: String = out.chars().take(26).collect();
    match short.trim_matches('_') {
        "" => "ort".into(),
        s => s.to_owned(),
    }
}

impl Store {
    /// The venue's calendar, made if it has none yet. It starts closed if the same place did
    /// not want to be there with another instance.
    pub async fn calendar_for(&self, author: &str, id: &str, venue: &Venue) -> Result<String> {
        let wish = format!("{}_{UNOFFICIAL}", plain(&venue.name));
        let place = format!("{}/{}", plain(&venue.name), plain(&venue.city));
        for n in 1.. {
            let handle = match n {
                1 => wish.clone(),
                n => format!("{wish}_{n}"),
            };
            sqlx::query(
                "INSERT INTO calendar (handle, author, venue, place, created_at, closed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, (SELECT min(closed_at) FROM calendar WHERE place = ?4))
                 ON CONFLICT DO NOTHING",
            )
            .bind(&handle)
            .bind(author)
            .bind(id)
            .bind(&place)
            .bind(ms(Utc::now()))
            .execute(&self.db)
            .await?;
            let ours: Option<String> =
                sqlx::query_scalar("SELECT handle FROM calendar WHERE author = ? AND venue = ?")
                    .bind(author)
                    .bind(id)
                    .fetch_optional(&self.db)
                    .await?;
            if let Some(handle) = ours {
                return Ok(handle);
            }
        }
        unreachable!("numbers do not end")
    }

    /// Closes a calendar, or opens it again, together with those other instances have of the
    /// same place.
    pub async fn close(&self, handle: &str, closed: bool) -> Result<()> {
        const SAME: &str = "SELECT handle FROM calendar
            WHERE place = (SELECT place FROM calendar WHERE handle = ?1)";
        let mut tx = self.db.begin().await?;
        sqlx::query(&format!(
            "UPDATE calendar SET closed_at = ?2 WHERE handle IN ({SAME})"
        ))
        .bind(handle)
        .bind(closed.then(|| ms(Utc::now())))
        .execute(&mut *tx)
        .await?;
        let farewell = match closed {
            true => format!(
                "INSERT INTO farewell (network, handle)
                 SELECT DISTINCT network, handle FROM told WHERE handle IN ({SAME})
                 ON CONFLICT DO NOTHING"
            ),
            false => format!("DELETE FROM farewell WHERE handle IN ({SAME})"),
        };
        sqlx::query(&farewell)
            .bind(handle)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    /// Closed calendars the network should forget, once all their events are withdrawn.
    pub async fn farewells(&self, network: &str, now: DateTime<Utc>) -> Result<Vec<String>> {
        sqlx::query_scalar(
            "SELECT handle FROM farewell f WHERE network = ? AND NOT EXISTS
                (SELECT 1 FROM told t WHERE t.handle = f.handle AND t.network = f.network
                    AND t.gone = 0 AND t.ends > ?)",
        )
        .bind(network)
        .bind(ms(now))
        .fetch_all(&self.db)
        .await
    }

    pub async fn farewell_said(&self, network: &str, handle: &str) -> Result<()> {
        sqlx::query("DELETE FROM farewell WHERE network = ? AND handle = ?")
            .bind(network)
            .bind(handle)
            .execute(&self.db)
            .await
            .map(|_| ())
    }

    /// Only while its author is let in and agrees to the network, and the venue is not against it.
    pub async fn calendar(&self, network: &str, handle: &str) -> Result<Option<Calendar>> {
        sqlx::query_as(
            "SELECT c.handle, c.author, c.venue, c.created_at, c.closed_at FROM calendar c JOIN author a ON a.key = c.author
             JOIN agreed g ON g.author = a.key AND g.network = ?
             WHERE c.handle = ? AND a.state = 'open' AND c.closed_at IS NULL",
        )
        .bind(network)
        .bind(handle)
        .fetch_optional(&self.db)
        .await
    }

    /// The same for people, who need no network and are told if it is closed.
    pub async fn any_calendar(&self, handle: &str) -> Result<Option<Calendar>> {
        sqlx::query_as(
            "SELECT c.handle, c.author, c.venue, c.created_at, c.closed_at FROM calendar c JOIN author a ON a.key = c.author
             WHERE c.handle = ? AND a.state = 'open' AND EXISTS (SELECT 1 FROM agreed g WHERE g.author = a.key)",
        )
        .bind(handle)
        .fetch_optional(&self.db)
        .await
    }

    /// Calendars of an author that a network has something to say about, with its name.
    pub async fn calendars(&self, author: &str) -> Result<Vec<(String, String)>> {
        sqlx::query_as(
            "SELECT c.handle, g.network FROM calendar c JOIN author a ON a.key = c.author
             JOIN agreed g ON g.author = a.key
             WHERE c.author = ?1 AND a.state = 'open' AND c.closed_at IS NULL
                AND EXISTS (SELECT 1 FROM told t WHERE t.handle = c.handle AND t.network = g.network
                    AND t.gone = 0 AND t.ends > ?2)
             ORDER BY c.handle, g.network LIMIT 500",
        )
        .bind(author)
        .bind(ms(Utc::now()))
        .fetch_all(&self.db)
        .await
    }

    /// Soonest first. Calendars that have said enough today are left out, unless it is about
    /// something they have told already.
    pub async fn news(&self, network: &str, now: DateTime<Utc>, limit: i64) -> Result<Vec<News>> {
        sqlx::query_as(
            "SELECT r.author, r.id, r.venue, r.seq, r.ends FROM agreed g
             JOIN author a ON a.key = g.author AND a.state = 'open'
             JOIN record r ON r.author = a.key AND r.kind = 'event' AND r.ends > ?1 AND r.venue IS NOT NULL
             LEFT JOIN told t ON t.network = g.network AND t.author = r.author AND t.id = r.id
             LEFT JOIN calendar c ON c.author = r.author AND c.venue = r.venue
             WHERE g.network = ?5 AND c.closed_at IS NULL AND (t.seq IS NULL OR t.seq != r.seq)
                AND (t.seq IS NOT NULL OR c.handle IS NULL
                    OR (SELECT count(*) FROM told d WHERE d.handle = c.handle AND d.network = g.network
                        AND d.loud = 1 AND d.first > ?2) < ?3)
             ORDER BY r.ends LIMIT ?4",
        )
        .bind(ms(now))
        .bind(ms(now - Duration::days(1)))
        .bind(PER_DAY)
        .bind(limit)
        .bind(network)
        .fetch_all(&self.db)
        .await
    }

    /// How many new events a calendar has told within a day.
    pub async fn told_today(&self, network: &str, handle: &str, now: DateTime<Utc>) -> Result<i64> {
        sqlx::query_scalar(
            "SELECT count(*) FROM told WHERE handle = ? AND network = ? AND loud = 1 AND first > ?",
        )
        .bind(handle)
        .bind(network)
        .bind(ms(now - Duration::days(1)))
        .fetch_one(&self.db)
        .await
    }

    pub async fn told(&self, network: &str, author: &str, id: &str) -> Result<Option<Told>> {
        sqlx::query_as("SELECT * FROM told WHERE network = ? AND author = ? AND id = ?")
            .bind(network)
            .bind(author)
            .bind(id)
            .fetch_optional(&self.db)
            .await
    }

    pub async fn remember(&self, t: &Told) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO told (network, author, id, handle, seq, digest, first, changed, ends, loud, gone)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&t.network)
        .bind(&t.author)
        .bind(&t.id)
        .bind(&t.handle)
        .bind(t.seq)
        .bind(&t.digest)
        .bind(t.first)
        .bind(t.changed)
        .bind(t.ends)
        .bind(t.loud)
        .bind(t.gone)
        .execute(&self.db)
        .await
        .map(|_| ())
    }

    /// Upcoming events of a calendar that a network has been told, soonest first.
    pub async fn programme(&self, network: &str, handle: &str, limit: i64) -> Result<Vec<Told>> {
        sqlx::query_as(
            "SELECT * FROM told WHERE handle = ? AND network = ? AND gone = 0 AND ends > ?
             ORDER BY ends LIMIT ?",
        )
        .bind(handle)
        .bind(network)
        .bind(ms(Utc::now()))
        .bind(limit)
        .fetch_all(&self.db)
        .await
    }

    /// Upcoming events of a venue, whoever has been told.
    pub async fn at_venue(&self, author: &str, venue: &str, limit: i64) -> Result<Vec<String>> {
        sqlx::query_scalar(
            "SELECT id FROM record WHERE kind = 'event' AND author = ? AND venue = ? AND ends > ?
             ORDER BY ends LIMIT ?",
        )
        .bind(author)
        .bind(venue)
        .bind(ms(Utc::now()))
        .bind(limit)
        .fetch_all(&self.db)
        .await
    }

    /// Events that are not over, but no longer ours to tell. At once if the author takes them
    /// back, or a whole venue, or the calendar is closed; after a while if one event is missing.
    pub async fn withdrawn(
        &self,
        network: &str,
        now: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<Told>> {
        sqlx::query_as(
            "SELECT t.* FROM told t
             LEFT JOIN author a ON a.key = t.author
             LEFT JOIN agreed g ON g.author = t.author AND g.network = t.network
             LEFT JOIN record r ON r.author = t.author AND r.id = t.id
             LEFT JOIN calendar c ON c.handle = t.handle
             LEFT JOIN record v ON v.author = t.author AND v.id = c.venue
             WHERE t.network = ?4 AND t.gone = 0 AND t.ends > ?1
                AND (g.author IS NULL OR a.state != 'open' OR c.closed_at IS NOT NULL OR r.id IS NULL
                    OR v.id IS NULL OR v.kind = 'gone' OR (r.kind = 'gone' AND r.at < ?2))
             LIMIT ?3",
        )
        .bind(ms(now))
        .bind(ms(now - GRACE))
        .bind(limit)
        .bind(network)
        .fetch_all(&self.db)
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn handles_are_plain() {
        assert_eq!(plain("Café Ada & Söhne"), "cafe_ada_soehne");
        assert_eq!(plain("  LOCH!  "), "loch");
        assert_eq!(plain("東京"), "ort");
        assert!(plain(&"lang ".repeat(20)).len() <= 26);
    }
}
