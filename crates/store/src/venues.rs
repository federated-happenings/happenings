//! Venues and the channels they are read from.

use crate::{Result, Store, GONE, HAND, PEER, TOUR};
use chrono::{DateTime, Duration, Utc};
use happenings_core::geo::Point;
use happenings_core::quiet::Quiet;
use happenings_core::{choice, classify, EventCandidate};
use sqlx::FromRow;
use std::collections::HashSet;

#[derive(Debug, Clone, Default, PartialEq, FromRow)]
pub struct Venue {
    pub id: String,
    pub name: String,
    pub address: String,
    pub city: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub url: Option<String>,
    pub paper: Option<String>,
    pub ink: Option<String>,
    /// See happenings_core::look::Face.
    pub face: Option<String>,
    /// Version of the mark, if there is one.
    pub mark: Option<String>,
    pub mark_ratio: Option<f64>,
    /// District around the city, state and country, as the map names them.
    pub region: String,
    pub state: String,
    pub country: String,
    /// Where we found the address, if nobody entered it.
    pub address_source: Option<String>,
    /// A private place: only this profile sees it.
    pub profile_id: Option<i64>,
    /// The venue whose website speaks for this house, too (ADR 0038).
    pub part_of: Option<String>,
    /// Not a house but a floor of it: same address, and one event may be on several (ADR 0072).
    pub floor: bool,
    /// At OpenStreetMap, as `way/123` (ADR 0043).
    pub osm_id: Option<String>,
    /// At Wikidata, as `Q42`.
    pub wikidata_id: Option<String>,
    /// As OpenStreetMap writes them (ADR 0044), see `happenings_core::hours`.
    pub opening_hours: Option<String>,
}

/// What a look at a website and the map told about a venue. Empty: unknown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Whereabouts {
    pub address: String,
    pub address_source: String,
    pub city: String,
    pub region: String,
    pub state: String,
    pub country: String,
    pub at: Option<Point>,
    pub url: Option<String>,
    pub osm_id: Option<String>,
    pub wikidata_id: Option<String>,
}

impl Venue {
    pub fn point(&self) -> Option<Point> {
        Some(Point {
            lat: self.lat?,
            lon: self.lon?,
        })
    }

    /// The map or Wikidata says it is the same house, whatever the names.
    pub fn is_same_as(&self, other: &Venue) -> bool {
        let same = |a: &Option<String>, b: &Option<String>| a.is_some() && a == b;
        same(&self.osm_id, &other.osm_id) || same(&self.wikidata_id, &other.wikidata_id)
    }
}

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Channel {
    pub id: i64,
    pub venue_id: String,
    pub url: String,
    pub kind: String,
    pub feed_url: Option<String>,
    pub interval_hours: i64,
    pub enabled: bool,
    pub share: bool,
    pub extractor: Option<String>,
    pub raw_hash: Option<String>,
    pub last_run: Option<DateTime<Utc>>,
    pub last_success: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    /// Pages a language model found events on, one per line.
    pub pages: Option<String>,
    /// It became an organiser on the road, or a house, and was not read since. Its events are
    /// still where they were.
    pub unsorted: bool,
    /// Why nothing of its first reading was kept: it waits for a person (ADR 0063).
    pub doubt: Option<String>,
    /// Somebody said that all of it belongs to this venue.
    pub trusted: bool,
    /// It was here before there was the choice to read exhibitions only, and nobody was asked yet.
    pub unasked: bool,
    /// See [`Channel::silence`].
    pub quiet: Option<String>,
    /// So many upcoming events were known when all of them were gone from the page at once.
    pub gone: i64,
    #[sqlx(flatten)]
    pub rules: Rules,
}

impl Channel {
    /// Why nothing is on there, as its own website says (ADR 0075).
    pub fn silence(&self) -> Option<Quiet> {
        serde_json::from_str(self.quiet.as_deref()?).ok()
    }

    fn is_read(&self) -> bool {
        self.enabled && self.is_own() && self.doubt.is_none()
    }

    /// Hours to its next reading.
    fn wait(&self) -> i64 {
        // Where the model saw nothing, six hours change little and may cost questions.
        let unseen = self.extractor.as_deref() == Some("llm") && self.pages.is_none();
        match self.last_error.is_some() && !unseen && self.gone == 0 {
            true => self.interval_hours.min(6),
            false => self.interval_hours,
        }
    }

    /// When it will be read, if all goes well.
    pub fn runs(&self, now: DateTime<Utc>, until: DateTime<Utc>) -> Vec<DateTime<Utc>> {
        match self.is_read() {
            true => {
                crate::joblog::times(self.last_run, self.wait(), self.interval_hours, now, until)
            }
            false => Vec::new(),
        }
    }
}

/// What people tell us about a source, so that we read it well (ADR 0029).
#[derive(Debug, Clone, Default, PartialEq, FromRow)]
pub struct Rules {
    /// See `happenings_core::choice::wanted`.
    pub only_with: String,
    /// Separated by commas. Empty: any city.
    pub cities: String,
    /// A remark for the language model.
    pub hint: String,
    /// An organiser whose events are at changing places.
    pub roams: bool,
    /// The programme is in pictures.
    pub pictures: bool,
    /// A museum of which only the exhibitions are wanted (ADR 0067).
    pub exhibitions: bool,
}

impl Rules {
    pub fn any(&self) -> bool {
        *self != Rules::default()
    }

    pub fn fit(&self, e: &EventCandidate) -> bool {
        (!self.exhibitions || classify::is_exhibition(e))
            && choice::wanted(e, &self.only_with)
            && (self.cities.is_empty() || choice::city(e, &self.cities).is_some())
    }
}

impl Channel {
    /// We read the venue here, rather than being told by a peer, a tour or a person.
    pub fn is_own(&self) -> bool {
        ![PEER, TOUR, HAND, GONE].contains(&self.kind.as_str())
    }
}

/// What a run of a channel found out about the channel itself.
#[derive(Debug, Clone)]
pub enum RunResult {
    Read {
        extractor: String,
        raw_hash: String,
        feed_url: Option<String>,
        pages: Option<String>,
    },
    Failed(String),
    /// A model read the page and found no event, now or ever. The hash saves asking again.
    Unseen {
        message: String,
        raw_hash: String,
    },
    /// It lists the events of many places, and nothing of it was kept.
    Doubtful(String),
    /// Somebody else reads it for us. Only a problem while there is nothing yet.
    Asked(String),
}

const VENUE: &str = "SELECT id, name, address, city, lat, lon, url, paper, ink, face,
    region, state, country, address_source, profile_id, part_of, floor, osm_id, wikidata_id,
    opening_hours, m.hash AS mark, m.ratio AS mark_ratio FROM venue LEFT JOIN mark m ON m.venue_id = venue.id";

/// Where an event for one of the circles of profile `?1` takes place.
const OF_CIRCLES: &str = "EXISTS (SELECT 1 FROM event e JOIN circle_member cm
    ON cm.circle_id = e.circle_id AND cm.profile_id = ?1
    WHERE e.venue_id = venue.id AND e.visibility = 'private')";

/// Where a mark is from that no website offers (ADR 0066).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The name of a house, drawn by us.
    Name,
    /// A picture somebody chose.
    Own,
}

impl Origin {
    fn as_str(self) -> &'static str {
        match self {
            Origin::Name => "name",
            Origin::Own => "own",
        }
    }

    /// Before those of the website.
    fn place(self) -> i64 {
        match self {
            Origin::Name => -2,
            Origin::Own => -1,
        }
    }
}

impl Store {
    /// All venues, without private places.
    pub async fn venues(&self) -> Result<Vec<Venue>> {
        self.venues_for(None).await
    }

    /// The same with the private places of this profile, and those of events for its circles.
    pub async fn venues_for(&self, profile: Option<i64>) -> Result<Vec<Venue>> {
        let sql = format!(
            "{VENUE} WHERE profile_id IS NULL OR profile_id = ?1 OR {OF_CIRCLES} ORDER BY name COLLATE NOCASE"
        );
        Ok(sqlx::query_as(&sql)
            .bind(profile)
            .fetch_all(&self.db)
            .await?)
    }

    /// How many public venues and series there are, and pages we read. A museum counts as its
    /// houses. Pages ask this in passing, so it must not load them all.
    pub async fn how_many(&self) -> Result<(i64, i64, i64)> {
        let sql = format!(
            "SELECT count(*) FILTER (WHERE NOT roams AND NOT whole AND NOT floor), count(*) FILTER (WHERE roams),
                (SELECT count(*) FROM channel WHERE kind NOT IN ('{PEER}', '{TOUR}', '{HAND}', '{GONE}'))
             FROM (SELECT id IN (SELECT venue_id FROM channel WHERE roams) AS roams,
                id IN (SELECT part_of FROM venue WHERE part_of IS NOT NULL AND NOT floor) AS whole, floor
                FROM venue WHERE profile_id IS NULL)"
        );
        Ok(sqlx::query_as(&sql).fetch_one(&self.db).await?)
    }

    pub async fn venue_for(&self, id: &str, profile: i64) -> Result<Option<Venue>> {
        let sql = format!(
            "{VENUE} WHERE id = ?2 AND (profile_id IS NULL OR profile_id = ?1 OR {OF_CIRCLES})"
        );
        Ok(sqlx::query_as(&sql)
            .bind(profile)
            .bind(id)
            .fetch_optional(&self.db)
            .await?)
    }

    /// A place only this profile sees. Its id must be one nobody can guess or type.
    pub async fn save_place(&self, profile: i64, v: &Venue) -> Result<()> {
        self.save_venue(v).await?;
        sqlx::query("UPDATE venue SET profile_id = ? WHERE id = ?")
            .bind(profile)
            .bind(&v.id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn venue(&self, id: &str) -> Result<Option<Venue>> {
        let sql = format!("{VENUE} WHERE id = ? AND profile_id IS NULL");
        Ok(sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&self.db)
            .await?)
    }

    /// Creates the venue or updates its facts. Colours have their own method.
    pub async fn save_venue(&self, v: &Venue) -> Result<()> {
        sqlx::query(
            "INSERT INTO venue (id, name, address, city, lat, lon, url, paper, ink, face, osm_id,
                wikidata_id, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, address = excluded.address,
                city = excluded.city, lat = coalesce(excluded.lat, lat),
                lon = coalesce(excluded.lon, lon), url = coalesce(excluded.url, url),
                osm_id = coalesce(excluded.osm_id, osm_id),
                wikidata_id = coalesce(excluded.wikidata_id, wikidata_id)",
        )
        .bind(&v.id)
        .bind(&v.name)
        .bind(&v.address)
        .bind(&v.city)
        .bind(v.lat)
        .bind(v.lon)
        .bind(&v.url)
        .bind(&v.paper)
        .bind(&v.ink)
        .bind(&v.face)
        .bind(&v.osm_id)
        .bind(&v.wikidata_id)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// A venue nobody has looked up lately: its address may be missing, and hours change. Places with
    /// events only for people here are not looked up: it may be somebody's home. Those being
    /// added have their turn after their first reading.
    pub async fn placeless(&self, now: DateTime<Utc>) -> Result<Option<Venue>> {
        let sql = format!(
            "{VENUE} WHERE profile_id IS NULL AND NOT floor
                AND (EXISTS (SELECT 1 FROM event e WHERE e.venue_id = venue.id AND e.visibility = 'public')
                    OR NOT EXISTS (SELECT 1 FROM channel c WHERE c.venue_id = venue.id AND c.kind = 'hand'))
                AND (located_at IS NULL OR located_at < ?)
                AND NOT EXISTS (SELECT 1 FROM channel c WHERE c.venue_id = venue.id
                    AND (c.kind = 'demo' OR (c.kind = 'web' AND c.enabled AND c.last_run IS NULL)))
             ORDER BY located_at IS NOT NULL, located_at LIMIT 1"
        );
        Ok(sqlx::query_as(&sql)
            .bind(now - Duration::days(30))
            .fetch_optional(&self.db)
            .await?)
    }

    /// A venue with a website and without a look, whose turn it is. Those being added get theirs
    /// with their first reading.
    pub async fn undressed(&self, now: DateTime<Utc>) -> Result<Option<Venue>> {
        let sql = format!(
            "{VENUE} WHERE profile_id IS NULL AND part_of IS NULL AND url IS NOT NULL
                AND look_due <= ? AND paper IS NULL AND m.hash IS NULL
                AND NOT EXISTS (SELECT 1 FROM mark_found f WHERE f.venue_id = venue.id)
                AND NOT EXISTS (SELECT 1 FROM channel c WHERE c.venue_id = venue.id
                    AND (c.kind = 'demo' OR (c.kind = 'web' AND c.enabled AND c.last_run IS NULL)))
             ORDER BY look_due, venue.created_at LIMIT 1"
        );
        Ok(sqlx::query_as(&sql)
            .bind(now)
            .fetch_optional(&self.db)
            .await?)
    }

    /// When to look at its website for colours again. `None`: never.
    pub async fn look_again(&self, id: &str, at: Option<DateTime<Utc>>) -> Result<()> {
        sqlx::query("UPDATE venue SET look_due = ? WHERE id = ?")
            .bind(at)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Fills in what nobody has said yet. What people entered stays.
    pub async fn set_whereabouts(&self, id: &str, w: &Whereabouts) -> Result<()> {
        sqlx::query(
            "UPDATE venue SET
                address_source = CASE WHEN address = '' AND ?1 != '' THEN ?2 ELSE address_source END,
                address = CASE WHEN address = '' THEN ?1 ELSE address END,
                city = CASE WHEN city = '' THEN ?3 ELSE city END,
                region = CASE WHEN ?4 = '' THEN region ELSE ?4 END,
                state = CASE WHEN ?5 = '' THEN state ELSE ?5 END,
                country = CASE WHEN ?6 = '' THEN country ELSE ?6 END,
                lat = coalesce(lat, ?7), lon = coalesce(lon, ?8), url = coalesce(url, ?9),
                osm_id = coalesce(osm_id, ?10), wikidata_id = coalesce(wikidata_id, ?11),
                located_at = ?12 WHERE id = ?13",
        )
        .bind(&w.address)
        .bind(&w.address_source)
        .bind(&w.city)
        .bind(&w.region)
        .bind(&w.state)
        .bind(&w.country)
        .bind(w.at.map(|p| p.lat))
        .bind(w.at.map(|p| p.lon))
        .bind(&w.url)
        .bind(&w.osm_id)
        .bind(&w.wikidata_id)
        .bind(Utc::now())
        .bind(id)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// What the map says today. `None`: nothing.
    pub async fn set_hours(&self, id: &str, hours: Option<&str>) -> Result<()> {
        sqlx::query("UPDATE venue SET opening_hours = ? WHERE id = ?")
            .bind(hours)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Somebody corrected the name: it may be another house than the map said.
    pub async fn forget_identity(&self, id: &str) -> Result<()> {
        sqlx::query(
            "UPDATE venue SET osm_id = NULL, wikidata_id = NULL, opening_hours = NULL WHERE id = ?",
        )
        .bind(id)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Somebody corrected the address: what the map said about the old one is wrong.
    pub async fn forget_whereabouts(&self, id: &str) -> Result<()> {
        sqlx::query(
            "UPDATE venue SET region = '', state = '', country = '', address_source = NULL,
                lat = NULL, lon = NULL, osm_id = NULL, wikidata_id = NULL,
                opening_hours = NULL, located_at = NULL
             WHERE id = ?",
        )
        .bind(id)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn set_look(&self, id: &str, look: Option<(&str, &str, &str)>) -> Result<()> {
        sqlx::query("UPDATE venue SET paper = ?, ink = ?, face = ?, look_due = NULL WHERE id = ?")
            .bind(look.map(|l| l.0))
            .bind(look.map(|l| l.1))
            .bind(look.map(|l| l.2))
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Replaces what a website offers as marks: picture, shape and version, the likeliest first.
    /// The chosen mark stays as it is, and so do those that are not from the website.
    pub async fn keep_marks(&self, venue: &str, found: &[(&[u8], f64, String)]) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query("DELETE FROM mark_found WHERE venue_id = ? AND origin = ''")
            .bind(venue)
            .execute(&mut *tx)
            .await?;
        for (place, (png, ratio, hash)) in found.iter().enumerate() {
            sqlx::query(
                "INSERT OR IGNORE INTO mark_found (venue_id, hash, png, ratio, place)
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(venue)
            .bind(hash)
            .bind(*png)
            .bind(ratio)
            .bind(place as i64)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Keeps a mark that is not from the website, instead of the last one of this origin. If that
    /// one was printed, the new one is. `print`: in any case.
    pub async fn make_mark(
        &self,
        venue: &str,
        origin: Origin,
        (png, ratio, hash): (&[u8], f64, &str),
        print: bool,
    ) -> Result<()> {
        // It reads before it writes. Without the lock from the start SQLite does not wait for
        // others in between, it gives up at once.
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let printed: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM mark m JOIN mark_found f USING (venue_id, hash)
             WHERE venue_id = ? AND f.origin = ?)",
        )
        .bind(venue)
        .bind(origin.as_str())
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM mark_found WHERE venue_id = ? AND origin = ?")
            .bind(venue)
            .bind(origin.as_str())
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT OR REPLACE INTO mark_found (venue_id, hash, png, ratio, place, origin)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(venue)
        .bind(hash)
        .bind(png)
        .bind(ratio)
        .bind(origin.place())
        .bind(origin.as_str())
        .execute(&mut *tx)
        .await?;
        if print || printed {
            sqlx::query(
                "INSERT OR REPLACE INTO mark (venue_id, png, ratio, hash) VALUES (?, ?, ?, ?)",
            )
            .bind(venue)
            .bind(png)
            .bind(ratio)
            .bind(hash)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Does this house print its own name as its mark?
    pub async fn prints_name(&self, venue: &str) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM mark JOIN mark_found f USING (venue_id, hash)
             WHERE venue_id = ? AND f.origin = 'name')",
        )
        .bind(venue)
        .fetch_one(&self.db)
        .await?)
    }

    /// Houses whose name was never drawn.
    pub async fn unlettered(&self) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM venue WHERE part_of IS NOT NULL AND NOT EXISTS (
                SELECT 1 FROM mark_found f WHERE f.venue_id = venue.id AND f.origin = 'name')",
        )
        .fetch_all(&self.db)
        .await?)
    }

    /// Version and shape of the marks to choose from. A house may also print those of its venue.
    pub async fn marks(&self, venue: &str) -> Result<Vec<(String, f64)>> {
        Ok(sqlx::query_as(
            "SELECT hash, ratio FROM mark_found WHERE venue_id = ?1
                OR venue_id = (SELECT part_of FROM venue WHERE id = ?1)
             GROUP BY hash ORDER BY min(venue_id <> ?1), min(place)",
        )
        .bind(venue)
        .fetch_all(&self.db)
        .await?)
    }

    /// Prints one of [`Store::marks`]. `None`: the name instead. A version that is not among them
    /// changes nothing.
    pub async fn choose_mark(&self, venue: &str, hash: Option<&str>) -> Result<()> {
        match hash {
            Some(hash) => sqlx::query(
                "INSERT OR REPLACE INTO mark (venue_id, png, ratio, hash)
                 SELECT ?1, png, ratio, hash FROM mark_found
                 WHERE hash = ?2 AND (venue_id = ?1
                    OR venue_id = (SELECT part_of FROM venue WHERE id = ?1)) LIMIT 1",
            )
            .bind(venue)
            .bind(hash),
            None => sqlx::query("DELETE FROM mark WHERE venue_id = ?").bind(venue),
        }
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// The picture of this version, or else of the chosen mark.
    pub async fn mark(&self, venue: &str, hash: &str) -> Result<Option<Vec<u8>>> {
        let found = sqlx::query_scalar(
            "SELECT png FROM mark_found WHERE hash = ?2 AND (venue_id = ?1
                OR venue_id = (SELECT part_of FROM venue WHERE id = ?1)) LIMIT 1",
        )
        .bind(venue)
        .bind(hash)
        .fetch_optional(&self.db)
        .await?;
        if found.is_some() {
            return Ok(found);
        }
        Ok(
            sqlx::query_scalar("SELECT png FROM mark WHERE venue_id = ?")
                .bind(venue)
                .fetch_optional(&self.db)
                .await?,
        )
    }

    /// Removes the venue with its channels, events and observations.
    pub async fn delete_venue(&self, id: &str) -> Result<()> {
        if let Some(v) = self.venue(id).await? {
            self.leave_family(&v).await?;
        }
        sqlx::query("DELETE FROM follow WHERE target_type = 'venue' AND target_id = ?")
            .bind(id)
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM venue WHERE id = ?")
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn channels(&self) -> Result<Vec<Channel>> {
        Ok(
            sqlx::query_as("SELECT * FROM channel ORDER BY venue_id, id")
                .fetch_all(&self.db)
                .await?,
        )
    }

    pub async fn channel(&self, id: i64) -> Result<Option<Channel>> {
        Ok(sqlx::query_as("SELECT * FROM channel WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.db)
            .await?)
    }

    /// Of a new museum only the exhibitions are read, until somebody says otherwise.
    pub async fn add_channel(&self, venue: &str, url: &str, kind: &str, hours: i64) -> Result<i64> {
        let name = self.venue(venue).await?.map(|v| v.name).unwrap_or_default();
        sqlx::query(
            "INSERT INTO channel (venue_id, url, kind, interval_hours, exhibitions)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (venue_id, url) DO UPDATE SET interval_hours = excluded.interval_hours",
        )
        .bind(venue)
        .bind(url)
        .bind(kind)
        .bind(hours)
        .bind(kind == "web" && classify::is_museum(&name))
        .execute(&self.db)
        .await?;
        let id = sqlx::query_scalar("SELECT id FROM channel WHERE venue_id = ? AND url = ?")
            .bind(venue)
            .bind(url)
            .fetch_one(&self.db)
            .await?;
        Ok(id)
    }

    pub async fn configure_channel(&self, id: i64, hours: i64, enabled: bool) -> Result<()> {
        sqlx::query("UPDATE channel SET interval_hours = ?, enabled = ? WHERE id = ?")
            .bind(hours)
            .bind(enabled)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// The next reading looks at everything again. Between a house and none every event finds its
    /// place anew then, unless somebody changes their mind before.
    pub async fn set_rules(&self, id: i64, r: &Rules) -> Result<()> {
        sqlx::query(
            "UPDATE channel SET unsorted = (unsorted != (roams != ?4)), only_with = ?1, cities = ?2,
                hint = ?3, roams = ?4, pictures = ?5, exhibitions = ?6, raw_hash = NULL,
                unasked = 0, doubt = NULL WHERE id = ?7",
        )
        .bind(&r.only_with)
        .bind(&r.cities)
        .bind(&r.hint)
        .bind(r.roams)
        .bind(r.pictures)
        .bind(r.exhibitions)
        .bind(id)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Upcoming events only this source told of and nobody answered go, if they do not fit
    /// its rules any more. `unseen`: also those it did not tell of again since then.
    pub async fn sort_out(&self, channel: &Channel, unseen: Option<DateTime<Utc>>) -> Result<()> {
        for (event, held) in self.misfits(channel, unseen).await? {
            if !held {
                sqlx::query("DELETE FROM event WHERE id = ?")
                    .bind(event)
                    .execute(&self.db)
                    .await?;
            }
        }
        Ok(())
    }

    /// Upcoming events of this source that do not fit its rules, and whether something holds them:
    /// an answer, or another source.
    pub async fn misfits(
        &self,
        channel: &Channel,
        unseen: Option<DateTime<Utc>>,
    ) -> Result<Vec<(i64, bool)>> {
        let told: Vec<(i64, String, bool, bool)> = sqlx::query_as(
            "SELECT o.event_id, o.extract_json, NOT EXISTS (SELECT 1 FROM observation n
                JOIN channel d ON d.id = n.channel_id
                WHERE n.event_id = e.id AND d.url = ?1 AND n.observed_at >= ?4) AND ?4 IS NOT NULL,
                EXISTS (SELECT 1 FROM feedback f WHERE f.event_id = e.id)
                OR EXISTS (SELECT 1 FROM observation p JOIN channel d ON d.id = p.channel_id
                    WHERE p.event_id = e.id AND d.url != ?1)
             FROM observation o JOIN channel c ON c.id = o.channel_id
             JOIN event e ON e.id = o.event_id
             WHERE c.url = ?1 AND (c.id = ?2 OR c.kind = 'tour') AND e.start_date > ?3
             ORDER BY o.event_id",
        )
        .bind(&channel.url)
        .bind(channel.id)
        .bind(Utc::now())
        .bind(unseen)
        .fetch_all(&self.db)
        .await?;
        let mut all: Vec<(i64, bool)> = Vec::new();
        // Two entries may have become one event. One that fits is enough.
        for entries in told.chunk_by(|a, b| a.0 == b.0) {
            let (event, _, gone, held) = entries[0];
            let mut fits = false;
            for (_, json, ..) in entries {
                fits |= channel.rules.fit(&serde_json::from_str(json)?);
            }
            if gone || !fits {
                all.push((event, held));
            }
        }
        Ok(all)
    }

    /// Sources that have an exhibition on or ahead.
    pub async fn exhibiting(&self) -> Result<HashSet<i64>> {
        let all: Vec<i64> = sqlx::query_scalar(
            "SELECT DISTINCT o.channel_id FROM observation o JOIN event e ON e.id = o.event_id
             WHERE e.schema_type = 'ExhibitionEvent' AND e.end_date > ?",
        )
        .bind(Utc::now())
        .fetch_all(&self.db)
        .await?;
        Ok(all.into_iter().collect())
    }

    /// Somebody was asked which of them are read for exhibitions only.
    pub async fn asked_all(&self) -> Result<()> {
        sqlx::query("UPDATE channel SET unasked = 0")
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// As if every source had been here before the choice, for tests.
    #[doc(hidden)]
    pub async fn ask_again(&self) -> Result<()> {
        sqlx::query("UPDATE channel SET unasked = 1")
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Every event of this source is where it belongs.
    pub async fn sorted(&self, channel: i64) -> Result<()> {
        sqlx::query("UPDATE channel SET unsorted = 0 WHERE id = ?")
            .bind(channel)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Somebody said that all of its events belong to this venue.
    pub async fn trust(&self, channel: i64) -> Result<()> {
        sqlx::query("UPDATE channel SET trusted = 1, doubt = NULL, raw_hash = NULL WHERE id = ?")
            .bind(channel)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Forgets a link that was the wrong one, unless it brought events already.
    pub async fn drop_doubtful(&self, channel: i64) -> Result<()> {
        sqlx::query("DELETE FROM channel WHERE id = ? AND doubt IS NOT NULL")
            .bind(channel)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn set_share(&self, id: i64, share: bool) -> Result<()> {
        sqlx::query("UPDATE channel SET share = ? WHERE id = ?")
            .bind(share)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Channels whose interval has passed. Peers and tours bring their readings themselves. A failed channel is tried again after six hours.
    pub async fn due_channels(&self, now: DateTime<Utc>) -> Result<Vec<Channel>> {
        Ok(self
            .channels()
            .await?
            .into_iter()
            .filter(|c| {
                c.is_read()
                    && c.last_run
                        .is_none_or(|t| now - t >= Duration::hours(c.wait()))
            })
            .collect())
    }

    /// Everything that went wrong is due again.
    pub async fn hurry_failed(&self) -> Result<()> {
        sqlx::query("UPDATE channel SET last_run = NULL WHERE last_error IS NOT NULL")
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// When we asked another instance to read this, if there is no answer yet.
    pub async fn wish(&self, channel: i64) -> Result<Option<DateTime<Utc>>> {
        Ok(
            sqlx::query_scalar("SELECT asked_at FROM wish WHERE channel_id = ?")
                .bind(channel)
                .fetch_optional(&self.db)
                .await?,
        )
    }

    pub async fn wishes(&self) -> Result<Vec<(i64, DateTime<Utc>)>> {
        Ok(sqlx::query_as("SELECT channel_id, asked_at FROM wish")
            .fetch_all(&self.db)
            .await?)
    }

    pub async fn set_wish(&self, channel: i64, asked: Option<DateTime<Utc>>) -> Result<()> {
        match asked {
            Some(at) => {
                sqlx::query("INSERT OR REPLACE INTO wish (channel_id, asked_at) VALUES (?, ?)")
                    .bind(channel)
                    .bind(at)
            }
            None => sqlx::query("DELETE FROM wish WHERE channel_id = ?").bind(channel),
        }
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// After a good reading: nothing is on, and the website says why.
    pub async fn fell_quiet(&self, id: i64, quiet: &Quiet) -> Result<()> {
        sqlx::query("UPDATE channel SET quiet = ? WHERE id = ?")
            .bind(serde_json::to_string(quiet)?)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// After a good reading: the page listed nothing at all any more, and does not say why.
    pub async fn went_missing(&self, id: i64, events: i64, message: &str) -> Result<()> {
        sqlx::query("UPDATE channel SET gone = ?, last_error = ? WHERE id = ?")
            .bind(events)
            .bind(message)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn finish_run(&self, id: i64, result: &RunResult) -> Result<()> {
        let now = Utc::now();
        match result {
            RunResult::Read {
                extractor,
                raw_hash,
                feed_url,
                pages,
            } => sqlx::query(
                "UPDATE channel SET last_run = ?, last_success = ?, last_error = NULL,
                        doubt = NULL, quiet = NULL, gone = 0,
                        extractor = ?, raw_hash = ?, feed_url = ?, pages = ? WHERE id = ?",
            )
            .bind(now)
            .bind(now)
            .bind(extractor)
            .bind(raw_hash)
            .bind(feed_url)
            .bind(pages)
            .bind(id),
            RunResult::Failed(message) => {
                sqlx::query("UPDATE channel SET last_run = ?, last_error = ? WHERE id = ?")
                    .bind(now)
                    .bind(message)
                    .bind(id)
            }
            RunResult::Unseen { message, raw_hash } => sqlx::query(
                // Pages that only said why nothing is on are no programme.
                "UPDATE channel SET last_run = ?, last_error = ?, extractor = 'llm', raw_hash = ?, gone = 0,
                        pages = CASE WHEN quiet IS NULL THEN pages END, quiet = NULL WHERE id = ?",
            )
            .bind(now)
            .bind(message)
            .bind(raw_hash)
            .bind(id),
            RunResult::Doubtful(message) => sqlx::query(
                "UPDATE channel SET last_run = ?, last_error = NULL, doubt = ? WHERE id = ?",
            )
            .bind(now)
            .bind(message)
            .bind(id),
            RunResult::Asked(message) => sqlx::query(
                "UPDATE channel SET last_run = ?, last_error = CASE WHEN last_success IS NULL THEN ? END WHERE id = ?",
            )
            .bind(now)
            .bind(message)
            .bind(id),
        }
        .execute(&self.db)
        .await?;
        Ok(())
    }
}
