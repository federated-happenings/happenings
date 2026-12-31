//! Websites that speak for several houses (ADR 0038).
//!
//! The channel belongs to the venue with the website, and its events are at the houses. What
//! nobody could place yet stays with the venue that has the website.

use crate::{Result, Store, Venue};
use chrono::{DateTime, Duration, Utc};
use happenings_core::houses::{House, Where};
use happenings_core::EventCandidate;
use sqlx::FromRow;

/// A page is read again after so many days if it did not name a house.
const AGAIN_DAYS: i64 = 7;

/// An upcoming event whose house nobody knows.
#[derive(Debug, Clone, FromRow)]
pub struct Unplaced {
    pub id: i64,
    /// The venue with the website.
    pub venue: String,
    pub title: String,
    pub url: String,
}

/// An event whose house is known.
#[derive(Debug, Clone, FromRow)]
pub struct Placed {
    pub title: String,
    pub url: String,
    house: String,
    houses: String,
}

impl Placed {
    pub fn at(&self) -> Where {
        match self.houses.is_empty() {
            true => Where::In(self.house.clone()),
            false => Where::Several(self.houses.clone()),
        }
    }
}

/// Observations of its own channels say that an event belongs to the family of `?1`.
const TOLD: &str = "SELECT o.event_id FROM observation o JOIN channel c ON c.id = o.channel_id
    WHERE c.venue_id = ?1";

/// An event `e` to come that nobody could place, although its page was looked at. `?1`: now.
const HOUSELESS: &str = "e.house_from = '' AND e.houses = ''
    AND e.visibility = 'public' AND e.status != 'cancelled'
    AND (e.start_date >= ?1 OR e.end_date >= ?1)
    AND (e.house_at IS NOT NULL OR coalesce(e.url, '') = '')
    AND EXISTS (SELECT 1 FROM venue h WHERE h.part_of = e.venue_id AND NOT h.floor)";

impl Store {
    /// The houses that belong to this venue.
    pub async fn houses(&self, venue: &str) -> Result<Vec<House>> {
        let all = self.venues().await?;
        let ours = all
            .into_iter()
            .filter(|v| v.part_of.as_deref() == Some(venue) && !v.floor);
        Ok(ours
            .map(|v| House {
                id: v.id,
                name: v.name,
                street: v.address,
            })
            .collect())
    }

    /// What the venue's website declared for machines about events to come, as it was read.
    pub async fn declared(&self, venue: &str) -> Result<Vec<EventCandidate>> {
        let all: Vec<String> = sqlx::query_scalar(
            "SELECT o.extract_json FROM observation o JOIN channel c ON c.id = o.channel_id
             JOIN event e ON e.id = o.event_id
             WHERE c.venue_id = ? AND o.extractor = 'jsonld' AND e.start_date > ?",
        )
        .bind(venue)
        .bind(Utc::now())
        .fetch_all(&self.db)
        .await?;
        let read = all.iter().map(|json| Ok(serde_json::from_str(json)?));
        read.collect()
    }

    /// `house` belongs to `venue` from now on. The pages of its events are looked at again, and
    /// so is the website. One level only: a house has no houses. What the map said about `venue`
    /// was about one of its houses, if anything.
    pub async fn add_house(&self, venue: &str, house: &str) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query(
            "UPDATE venue SET part_of = ?1 WHERE id = ?2 AND id != ?1 AND profile_id IS NULL
                AND NOT EXISTS (SELECT 1 FROM venue v WHERE v.part_of = ?2)
                AND EXISTS (SELECT 1 FROM venue v WHERE v.id = ?1 AND v.part_of IS NULL)",
        )
        .bind(venue)
        .bind(house)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE venue SET osm_id = NULL, wikidata_id = NULL, opening_hours = NULL
             WHERE id = ?1 AND EXISTS (SELECT 1 FROM venue h WHERE h.part_of = ?1 AND NOT h.floor)",
        )
        .bind(venue)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE event SET house_at = NULL, house_from = CASE house_from WHEN 'person' THEN 'person' ELSE '' END,
                houses = CASE house_from WHEN 'person' THEN houses ELSE '' END WHERE venue_id = ?",
        )
        .bind(venue)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE channel SET raw_hash = NULL WHERE venue_id = ?")
            .bind(venue)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// A floor of this venue with an entry of its own (ADR 0072). It is where the venue is, and its
    /// events are those whose pages name it. A floor has none itself, nor has a house.
    pub async fn add_floor(&self, venue: &str, floor: &Venue) -> Result<()> {
        self.save_venue(floor).await?;
        sqlx::query(
            "UPDATE venue SET part_of = w.id, floor = 1, address = w.address, address_source = w.address_source,
                city = w.city, lat = w.lat, lon = w.lon, region = w.region, state = w.state,
                country = w.country, located_at = ?1
             FROM (SELECT * FROM venue WHERE id = ?2 AND NOT floor) w WHERE venue.id = ?3",
        )
        .bind(Utc::now())
        .bind(venue)
        .bind(&floor.id)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Says where an event is, if it belongs to this family. What a person said or took back
    /// stays, unless a person says something else. `Unknown` changes nothing.
    pub async fn put_in(&self, event: i64, venue: &str, at: &Where, person: bool) -> Result<()> {
        let (to, names, from) = match at {
            Where::In(house) => (house.as_str(), "", "found"),
            Where::Several(names) => (venue, names.as_str(), "several"),
            Where::Unknown => return Ok(()),
        };
        let from = if person { "person" } else { from };
        sqlx::query(
            "UPDATE event SET sequence = sequence + (venue_id != ?1),
                updated_at = CASE WHEN venue_id != ?1 OR houses != ?2 THEN ?3 ELSE updated_at END,
                venue_id = ?1, houses = ?2, house_from = ?4
             WHERE id = ?5 AND (?6 OR (house_from != 'person' AND NOT EXISTS (SELECT 1 FROM verdict d
                    WHERE d.kind = 'house' AND d.about = event.id AND d.state = 'undone')))
                AND EXISTS (SELECT 1 FROM venue f WHERE f.id = event.venue_id AND ?7 IN (f.id, f.part_of))
                AND EXISTS (SELECT 1 FROM venue t WHERE t.id = ?1 AND ?7 IN (t.id, t.part_of))",
        )
        .bind(to)
        .bind(names)
        .bind(Utc::now())
        .bind(from)
        .bind(event)
        .bind(person)
        .bind(venue)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// An upcoming event whose house nobody knows, and whose own page may name it.
    pub async fn unhoused(&self, now: DateTime<Utc>) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT e.id FROM event e WHERE e.house_from = '' AND coalesce(e.url, '') != ''
                AND e.visibility = 'public' AND (e.start_date >= ?1 OR e.end_date >= ?1)
                AND (e.house_at IS NULL OR e.house_at < ?2)
                AND EXISTS (SELECT 1 FROM venue h WHERE h.part_of = e.venue_id AND NOT h.floor)
             ORDER BY e.house_at IS NOT NULL, e.house_at, e.start_date LIMIT 1",
        )
        .bind(now)
        .bind(now - Duration::days(AGAIN_DAYS))
        .fetch_optional(&self.db)
        .await?)
    }

    /// Upcoming events only a person can place: nothing names their house. Event and the venue
    /// with the website, the soonest first.
    pub async fn house_questions(&self, now: DateTime<Utc>) -> Result<Vec<(i64, String)>> {
        let sql = format!(
            "SELECT e.id, e.venue_id FROM event e WHERE {HOUSELESS} ORDER BY e.start_date, e.id"
        );
        Ok(sqlx::query_as(&sql).bind(now).fetch_all(&self.db).await?)
    }

    /// The [house questions](Store::house_questions) nobody took back an answer to.
    pub async fn unplaced(&self, now: DateTime<Utc>) -> Result<Vec<Unplaced>> {
        let sql = format!(
            "SELECT e.id, e.venue_id AS venue, e.title, coalesce(e.url, '') AS url FROM event e
             WHERE {HOUSELESS} AND NOT EXISTS (SELECT 1 FROM verdict d
                WHERE d.kind = 'house' AND d.about = e.id AND d.state = 'undone')"
        );
        Ok(sqlx::query_as(&sql).bind(now).fetch_all(&self.db).await?)
    }

    /// Events of this family with a page and a known house. What a person said comes first.
    pub async fn housed(&self, venue: &str) -> Result<Vec<Placed>> {
        Ok(sqlx::query_as(
            "SELECT e.title, e.url, e.venue_id AS house, e.houses FROM event e
                JOIN venue v ON v.id = e.venue_id
             WHERE ?1 IN (v.id, v.part_of) AND NOT v.floor AND e.house_from != '' AND coalesce(e.url, '') != ''
                AND (e.venue_id != ?1 OR e.houses != '') AND e.visibility = 'public'
             ORDER BY e.house_from = 'person' DESC, e.start_date DESC, e.id",
        )
        .bind(venue)
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn looked_for_house(&self, event: i64) -> Result<()> {
        sqlx::query("UPDATE event SET house_at = ? WHERE id = ?")
            .bind(Utc::now())
            .bind(event)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// The house no longer belongs to its venue. One that has a website or a reader of its own
    /// stays with what it says itself, any other goes.
    pub async fn let_house_go(&self, house: &str) -> Result<()> {
        let Some(v) = self.venue(house).await?.filter(|v| v.part_of.is_some()) else {
            return Ok(());
        };
        if !self.channels().await?.iter().any(|c| c.venue_id == house) {
            return self.delete_venue(house).await;
        }
        let sql = format!(
            "UPDATE event SET venue_id = ?1, house_from = '', houses = '', house_at = NULL
             WHERE venue_id = ?2 AND id IN ({TOLD}) AND NOT EXISTS (SELECT 1 FROM observation p
                JOIN channel d ON d.id = p.channel_id WHERE p.event_id = event.id AND d.venue_id = ?2)"
        );
        sqlx::query(&sql)
            .bind(&v.part_of)
            .bind(house)
            .execute(&self.db)
            .await?;
        sqlx::query("UPDATE venue SET part_of = NULL WHERE id = ?")
            .bind(house)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Before a venue goes. The events of a house go back to the website they come from. With
    /// the website its houses go, unless somebody else speaks of them, and no event stays
    /// without a source.
    pub(crate) async fn leave_family(&self, v: &Venue) -> Result<()> {
        if let Some(whole) = &v.part_of {
            let sql = format!(
                "UPDATE event SET venue_id = ?1, house_from = '', houses = '', house_at = NULL
                 WHERE venue_id = ?2 AND id IN ({TOLD})"
            );
            sqlx::query(&sql)
                .bind(whole)
                .bind(&v.id)
                .execute(&self.db)
                .await?;
            return Ok(());
        }
        let sql = format!(
            "DELETE FROM event WHERE venue_id IN (SELECT id FROM venue WHERE part_of = ?1) AND id IN ({TOLD})
                AND NOT EXISTS (SELECT 1 FROM observation p JOIN channel d ON d.id = p.channel_id
                    WHERE p.event_id = event.id AND d.venue_id != ?1)"
        );
        sqlx::query(&sql).bind(&v.id).execute(&self.db).await?;
        sqlx::query(
            "DELETE FROM follow WHERE target_type = 'venue' AND target_id IN (SELECT id FROM venue h
                WHERE h.part_of = ?1 AND NOT EXISTS (SELECT 1 FROM channel c WHERE c.venue_id = h.id)
                    AND NOT EXISTS (SELECT 1 FROM event e WHERE e.venue_id = h.id))",
        )
        .bind(&v.id)
        .execute(&self.db)
        .await?;
        sqlx::query(
            "DELETE FROM venue WHERE part_of = ?1
                AND NOT EXISTS (SELECT 1 FROM channel c WHERE c.venue_id = venue.id)
                AND NOT EXISTS (SELECT 1 FROM event e WHERE e.venue_id = venue.id)",
        )
        .bind(&v.id)
        .execute(&self.db)
        .await?;
        Ok(())
    }
}
