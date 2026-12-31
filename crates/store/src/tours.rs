//! Artists' websites and the dates found there (ADR 0024).

use crate::{Artist, Result, Store};
use chrono::{DateTime, Duration, Utc};
use happenings_core::geo::Point;
use happenings_core::EventCandidate;
use sqlx::FromRow;

/// Kind of the channel through which a venue hears of a tour.
pub const TOUR: &str = "tour";
/// Kind of a channel somebody took away. It only says where kept events were from.
pub const GONE: &str = "gone";

const INTERVAL_HOURS: i64 = 72;
const RETRY_HOURS: i64 = 6;

#[derive(Debug, Clone, Default, PartialEq, FromRow)]
pub struct Tour {
    pub artist_id: i64,
    pub url: String,
    pub feed_url: Option<String>,
    pub extractor: Option<String>,
    pub raw_hash: Option<String>,
    pub pages: Option<String>,
    /// See [`Tour::dates`].
    pub found: String,
    /// For whom the dates were placed last time.
    pub reach: String,
    pub last_run: Option<DateTime<Utc>>,
    pub last_success: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

impl Tour {
    /// Everything found on the website, near or not.
    pub fn dates(&self) -> Vec<EventCandidate> {
        serde_json::from_str(&self.found).unwrap_or_default()
    }

    pub fn set_dates(&mut self, dates: &[EventCandidate]) -> Result<()> {
        self.found = serde_json::to_string(dates)?;
        Ok(())
    }

    pub fn is_due(&self, now: DateTime<Utc>) -> bool {
        self.last_run
            .is_none_or(|t| now - t >= Duration::hours(self.wait()))
    }

    fn wait(&self) -> i64 {
        match self.last_error {
            Some(_) => RETRY_HOURS,
            None => INTERVAL_HOURS,
        }
    }

    /// When the website will be read, if all goes well.
    pub fn runs(&self, now: DateTime<Utc>, until: DateTime<Utc>) -> Vec<DateTime<Utc>> {
        crate::joblog::times(self.last_run, self.wait(), INTERVAL_HOURS, now, until)
    }
}

/// Where a city is, as the map says. Empty: it does not say.
#[derive(Debug, Clone, PartialEq)]
pub struct Locality {
    pub at: Point,
    /// Its name, in the usual spelling.
    pub city: String,
    pub state: String,
    pub country: String,
    /// What it is at OpenStreetMap.
    pub osm_id: Option<String>,
}

impl Store {
    /// What a page of an artist said, blank if it was not read yet.
    pub async fn tour(&self, artist: i64, url: &str) -> Result<Tour> {
        let known: Option<Tour> =
            sqlx::query_as("SELECT * FROM tour WHERE artist_id = ? AND url = ?")
                .bind(artist)
                .bind(url)
                .fetch_optional(&self.db)
                .await?;
        Ok(known.unwrap_or_else(|| Tour {
            artist_id: artist,
            url: url.to_owned(),
            found: "[]".into(),
            ..Tour::default()
        }))
    }

    /// Artists with links whom somebody follows.
    pub async fn touring(&self) -> Result<Vec<Artist>> {
        Ok(sqlx::query_as(
            "SELECT id, name, url, paper, ink, face, links FROM artist WHERE (url IS NOT NULL OR links != '')
                AND EXISTS (SELECT 1 FROM follow f WHERE f.target_type = 'artist'
                    AND f.target_id = CAST(artist.id AS TEXT)) ORDER BY id",
        )
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn save_tour(&self, t: &Tour) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO tour (artist_id, url, feed_url, extractor, raw_hash, pages,
                found, reach, last_run, last_success, last_error)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(t.artist_id)
        .bind(&t.url)
        .bind(&t.feed_url)
        .bind(&t.extractor)
        .bind(&t.raw_hash)
        .bind(&t.pages)
        .bind(&t.found)
        .bind(&t.reach)
        .bind(t.last_run)
        .bind(t.last_success)
        .bind(&t.last_error)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Reads their pages again soon, also if nothing seems to have changed.
    pub async fn hurry_tour(&self, artist: i64) -> Result<()> {
        sqlx::query("UPDATE tour SET last_run = NULL, raw_hash = NULL WHERE artist_id = ?")
            .bind(artist)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// The channel through which a venue hears of a tour. Never shared: the artist speaks
    /// there, not the venue.
    pub async fn tour_channel(&self, venue: &str, url: &str) -> Result<i64> {
        // The venue may be read from the same address. Then that channel stays what it is.
        let id = self.add_channel(venue, url, TOUR, INTERVAL_HOURS).await?;
        sqlx::query(
            "UPDATE channel SET share = 0, kind = 'tour' WHERE id = ? AND kind IN ('tour', 'gone')",
        )
        .bind(id)
        .execute(&self.db)
        .await?;
        Ok(id)
    }

    /// `None`: never asked, or not found some days ago. `Some(None)`: not found.
    pub async fn locality(&self, name: &str) -> Result<Option<Option<Locality>>> {
        type Row = (
            Option<f64>,
            Option<f64>,
            String,
            String,
            String,
            Option<String>,
            DateTime<Utc>,
        );
        let row: Option<Row> = sqlx::query_as(
            "SELECT lat, lon, city, state, country, osm_id, asked_at FROM locality WHERE name = ?",
        )
        .bind(name.to_lowercase())
        .fetch_optional(&self.db)
        .await?;
        Ok(match row {
            Some((Some(lat), Some(lon), city, state, country, osm_id, _)) => Some(Some(Locality {
                at: Point { lat, lon },
                city,
                state,
                country,
                osm_id,
            })),
            Some((.., asked)) if Utc::now() - asked < Duration::hours(20) => Some(None),
            _ => None,
        })
    }

    pub async fn set_locality(&self, name: &str, found: Option<&Locality>) -> Result<()> {
        let text = |of: fn(&Locality) -> &String| found.map(of).cloned().unwrap_or_default();
        sqlx::query(
            "INSERT OR REPLACE INTO locality (name, lat, lon, city, state, country, osm_id, asked_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(name.to_lowercase())
        .bind(found.map(|l| l.at.lat))
        .bind(found.map(|l| l.at.lon))
        .bind(text(|l| &l.city))
        .bind(text(|l| &l.state))
        .bind(text(|l| &l.country))
        .bind(found.and_then(|l| l.osm_id.as_ref()))
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Forgets venues only a tour or a person brought here, once all is over and nobody follows them.
    pub(crate) async fn tidy_tours(&self) -> Result<()> {
        sqlx::query(
            "DELETE FROM venue WHERE part_of IS NULL
                AND EXISTS (SELECT 1 FROM channel c WHERE c.venue_id = venue.id)
                AND NOT EXISTS (SELECT 1 FROM channel c WHERE c.venue_id = venue.id AND c.kind NOT IN ('tour', 'hand'))
                AND NOT EXISTS (SELECT 1 FROM event e WHERE e.venue_id = venue.id)
                AND NOT EXISTS (SELECT 1 FROM follow f WHERE f.target_type = 'venue'
                    AND f.target_id = venue.id)
                AND NOT EXISTS (SELECT 1 FROM follow_series f WHERE f.venue_id = venue.id)",
        )
        .execute(&self.db)
        .await?;
        Ok(())
    }
}
