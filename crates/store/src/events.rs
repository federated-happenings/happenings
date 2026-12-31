//! Events, and the matching stage that is their only writer (AGENTS.md, rule 3).

use crate::{Locality, Result, Store, Venue};
use chrono::{DateTime, Duration, Utc};
use happenings_core::geo::Point;
use happenings_core::houses::Where;
use happenings_core::look::Look;
use happenings_core::matching::{self, Decision, Known};
use happenings_core::motif::Print;
use happenings_core::{EventCandidate, EventStatus, Sale, SchemaType, Visibility};
use sqlx::FromRow;
use std::collections::HashMap;

#[derive(Debug, Clone, FromRow)]
pub struct EventRow {
    pub id: i64,
    pub title: String,
    #[sqlx(try_from = "String")]
    pub schema_type: DbType,
    pub start_date: DateTime<Utc>,
    pub end_date: Option<DateTime<Utc>>,
    pub all_day: bool,
    pub door_time: Option<DateTime<Utc>>,
    pub status: String,
    pub venue_id: String,
    pub description: Option<String>,
    pub url: Option<String>,
    pub ticket_url: Option<String>,
    pub price: Option<String>,
    pub previous_start: Option<DateTime<Utc>>,
    pub sequence: i64,
    /// `public`, `circle` or `private`, see happenings_core::Visibility.
    pub visibility: String,
    /// Who entered it by hand.
    pub profile_id: Option<i64>,
    /// A private event for a circle: its number and name (ADR 0051).
    pub circle_id: Option<i64>,
    pub circle: Option<String>,
    /// When it became known here.
    pub created_at: DateTime<Utc>,
    sales_json: String,
    /// When tickets go on sale. The event's own page knows best.
    #[sqlx(skip)]
    pub sales: Vec<Sale>,
    /// A look of its own, from `event_look`. Use [`EventRow::look`].
    paper: Option<String>,
    ink: Option<String>,
    face: Option<String>,
    /// Which motif a curator wants: `-` for none, or the number of one we make up.
    pub motif: Option<String>,
    /// Made after its own poster. Use [`EventRow::print`].
    #[sqlx(skip)]
    print: Option<Print>,
    /// The colour that leads in the picture its page offers (ADR 0035).
    #[sqlx(skip)]
    tint: Option<String>,
    #[sqlx(skip)]
    pub artists: Vec<Artist>,
    /// Whoever organises it at this place, and the venue its house belongs to: id and name of
    /// their entry among the venues.
    #[sqlx(skip)]
    pub organisers: Vec<(String, String)>,
    /// The floors it is on, if they have entries of their own (ADR 0072): id and name.
    #[sqlx(skip)]
    pub floors: Vec<(String, String)>,
    /// "K20 und K21", if it is in several houses of its venue.
    pub houses: String,
    /// The city, if that is all its organiser says about the place. Use [`EventRow::spot`].
    city: Option<String>,
    city_lat: Option<f64>,
    city_lon: Option<f64>,
    city_state: Option<String>,
    city_country: Option<String>,
    roams: bool,
}

/// Lets unknown types from a newer version fall back to a plain event instead of failing.
#[derive(Debug, Clone, Copy)]
pub struct DbType(pub SchemaType);

impl From<String> for DbType {
    fn from(s: String) -> Self {
        DbType(s.parse().unwrap_or_default())
    }
}

/// Paper, ink and typeface.
pub type Colours<'a> = (&'a str, Option<&'a str>, Option<&'a str>);

/// Whose colours a sheet wears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wears<'a> {
    Own,
    /// After the event's own poster.
    Poster,
    /// After the picture its page offers.
    Picture,
    Artist(&'a str),
    Venue,
}

impl EventRow {
    /// Is it at this venue or on this floor, or organised by it?
    pub fn belongs_to(&self, venue: &str) -> bool {
        let mut others = self.organisers.iter().chain(&self.floors);
        self.venue_id == venue || others.any(|(o, _)| o == venue)
    }

    /// Made after its own poster, unless somebody wants another motif. The colours stay then.
    pub fn print(&self) -> Option<&Print> {
        self.print.as_ref().filter(|_| self.motif.is_none())
    }

    /// Is there anything made after its own poster, wanted or not?
    pub fn printed(&self) -> bool {
        self.print.is_some()
    }

    /// The event's own look, then its poster's, its picture's, the artist's, then the venue's (DESIGN.md, Guests). `None`: the
    /// house poster. `host` is the artist on whose page this hangs; their colours are the wall.
    pub fn look<'a>(
        &'a self,
        venue: Option<&'a Venue>,
        host: Option<i64>,
    ) -> Option<(Wears<'a>, Colours<'a>)> {
        fn of<'a>(
            who: Wears<'a>,
            paper: &'a Option<String>,
            ink: &'a Option<String>,
            face: &'a Option<String>,
        ) -> Option<(Wears<'a>, Colours<'a>)> {
            Some((who, (paper.as_deref()?, ink.as_deref(), face.as_deref())))
        }
        of(Wears::Own, &self.paper, &self.ink, &self.face)
            .or_else(|| {
                let l = &self.print.as_ref()?.look;
                let colours = (l.paper.as_str(), Some(l.ink.as_str()), l.face.as_deref());
                Some((Wears::Poster, colours))
            })
            .or_else(|| {
                let face = venue.and_then(|v| v.face.as_deref());
                Some((Wears::Picture, (self.tint.as_deref()?, None, face)))
            })
            .or_else(|| {
                self.artists
                    .iter()
                    .filter(|a| Some(a.id) != host)
                    .find_map(|a| of(Wears::Artist(&a.name), &a.paper, &a.ink, &a.face))
            })
            .or_else(|| venue.and_then(|v| of(Wears::Venue, &v.paper, &v.ink, &v.face)))
    }

    /// Where it is, if its venue is an organiser and only the city is known.
    pub fn spot(&self) -> Option<Locality> {
        let or = |s: &Option<String>| s.clone().unwrap_or_default();
        Some(Locality {
            at: Point {
                lat: self.city_lat?,
                lon: self.city_lon?,
            },
            city: or(&self.city),
            state: or(&self.city_state),
            country: or(&self.city_country),
            osm_id: None,
        })
    }

    /// Its organiser is on the road and does not even say in which city it is.
    pub fn is_nowhere(&self) -> bool {
        self.roams && self.city_lat.is_none()
    }

    pub fn kind(&self) -> SchemaType {
        self.schema_type.0
    }

    pub fn private(&self) -> bool {
        self.visibility == Visibility::Private.as_str()
    }

    pub fn cancelled(&self) -> bool {
        self.status == EventStatus::Cancelled.as_str()
    }

    /// Exhibitions and everything else that lasts for days: shown until its end, not on a date.
    pub fn is_run(&self) -> bool {
        matching::is_run(self.start_date, self.end_date)
    }

    /// A run that is open now. Before that its first day matters, not its last.
    pub fn under_way(&self, now: DateTime<Utc>) -> bool {
        self.is_run() && self.start_date <= now
    }

    pub fn ends(&self) -> DateTime<Utc> {
        self.end_date
            .unwrap_or(self.start_date + Duration::hours(if self.all_day { 24 } else { 3 }))
    }
}

#[derive(Debug, Clone, Default, PartialEq, FromRow)]
pub struct Artist {
    pub id: i64,
    pub name: String,
    pub url: Option<String>,
    pub paper: Option<String>,
    pub ink: Option<String>,
    pub face: Option<String>,
    /// Profiles elsewhere, one address per line.
    pub links: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct Observation {
    pub id: i64,
    pub source: String,
    pub extractor: String,
    pub model: Option<String>,
    /// The instance that read it, if it was not this one.
    pub via: Option<String>,
    pub observed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct DedupeDecision {
    pub event_id: i64,
    pub title: String,
    pub candidate: String,
    /// `same`, `two` or `split`; `unclear` from before 0.11.
    pub decision: String,
    /// `rules`, `person` or the name of a model.
    pub decided_by: String,
    pub reason: String,
    pub decided_at: DateTime<Utc>,
}

/// What one candidate led to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    New,
    /// A second source for a known event.
    Merged,
    /// Date or status changed: people who answered need to know.
    Changed,
    Seen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Voice {
    /// May change everything.
    Lead,
    /// Another source of ours: fills gaps and may cancel.
    Second,
    /// Another instance, while we have a reading of our own: only fills gaps.
    Peer,
}

pub(crate) fn sales_json(c: &EventCandidate) -> Result<String> {
    if c.sales.is_empty() {
        return Ok(String::new());
    }
    Ok(serde_json::to_string(&c.sales)?)
}

#[derive(FromRow)]
struct KnownRow {
    id: i64,
    title: String,
    start_date: DateTime<Utc>,
    end_date: Option<DateTime<Utc>>,
    all_day: bool,
    own: bool,
    /// That source told of it in the way it is read now.
    listed: bool,
    /// What its sources call it, one per line.
    told: Option<String>,
    /// How the candidate's source named it last, and where that entry led.
    uid: Option<String>,
    link: Option<String>,
}

impl KnownRow {
    /// The same title and start, and only now a link that names the day: is it the entry we know?
    fn relinked(&self, c: &EventCandidate) -> bool {
        let own = |u: &&str| c.source_uid == c.url && matching::links_to_its_day(u, c.start_date);
        let Some(url) = c.url.as_deref().filter(own) else {
            return false;
        };
        let title = c.title.to_lowercase();
        let mut told = self.told.iter().flat_map(|t| t.lines());
        let same = self.start_date == c.start_date
            && self.all_day == c.all_day
            && told.any(|t| t.to_lowercase() == title);
        same && match self.link.as_deref() {
            Some(old) if old != url => {
                matching::off_by(old, c.start_date) > matching::off_by(url, c.start_date)
            }
            _ => self.uid.is_none(),
        }
    }
}

const EVENT: &str =
    "SELECT id, title, schema_type, start_date, end_date, all_day, door_time, status,
    venue_id, description, url, ticket_url, price, previous_start, sequence,
    visibility, profile_id, circle_id, (SELECT name FROM circle c WHERE c.id = circle_id) AS circle,
    created_at, houses, sales AS sales_json, paper, ink, face, motif,
    l.city, l.lat AS city_lat, l.lon AS city_lon, l.state AS city_state, l.country AS city_country,
    EXISTS (SELECT 1 FROM channel c WHERE c.venue_id = event.venue_id AND c.roams) AS roams
    FROM event LEFT JOIN event_look ON event_look.event_id = event.id
    LEFT JOIN locality l ON l.name = event.locality AND EXISTS
        (SELECT 1 FROM channel c WHERE c.venue_id = event.venue_id AND c.roams)";

/// Kind of the channel for what people enter themselves. One per venue, never read.
pub const HAND: &str = "hand";

impl Store {
    /// Everything that has not ended yet, by date. Without private events.
    pub async fn upcoming(&self, now: DateTime<Utc>) -> Result<Vec<EventRow>> {
        self.upcoming_for(now, None).await
    }

    /// The same with the private events of this profile and those of its circles.
    pub async fn upcoming_for(
        &self,
        now: DateTime<Utc>,
        profile: Option<i64>,
    ) -> Result<Vec<EventRow>> {
        let sql = format!(
            "{EVENT} WHERE (start_date >= ?1 OR end_date >= ?2)
                AND (visibility != 'private' OR profile_id = ?3 OR circle_id IN
                    (SELECT m.circle_id FROM circle_member m WHERE m.profile_id = ?3))
             ORDER BY start_date, id"
        );
        let rows = sqlx::query_as(&sql)
            .bind(now - Duration::hours(24))
            .bind(now)
            .bind(profile)
            .fetch_all(&self.db)
            .await?;
        let mut rows = self.with_artists(rows).await?;
        rows.retain(|e| e.ends() >= now);
        Ok(rows)
    }

    /// Everything somebody here answered, the latest answer first.
    pub(crate) async fn answered_events(&self) -> Result<Vec<EventRow>> {
        let sql = format!(
            "{EVENT} JOIN (SELECT event_id, max(answered_at) AS answered_at FROM feedback
                GROUP BY event_id) f ON f.event_id = event.id ORDER BY f.answered_at DESC"
        );
        let rows = sqlx::query_as(&sql).fetch_all(&self.db).await?;
        self.with_artists(rows).await
    }

    /// `None` also for private events: pages ask with [`Store::event_for`].
    pub async fn event(&self, id: i64) -> Result<Option<EventRow>> {
        Ok(self.any_event(id).await?.filter(|e| !e.private()))
    }

    /// The event, if this profile may see it.
    pub async fn event_for(&self, id: i64, profile: i64) -> Result<Option<EventRow>> {
        let Some(e) = self.any_event(id).await? else {
            return Ok(None);
        };
        let theirs = match e.circle_id {
            _ if !e.private() || e.profile_id == Some(profile) => true,
            Some(circle) => self.circle(circle, profile).await?.is_some(),
            None => false,
        };
        Ok(theirs.then_some(e))
    }

    pub(crate) async fn any_event(&self, id: i64) -> Result<Option<EventRow>> {
        let sql = format!("{EVENT} WHERE id = ?");
        let row: Vec<EventRow> = sqlx::query_as(&sql).bind(id).fetch_all(&self.db).await?;
        Ok(self.with_artists(row).await?.pop())
    }

    async fn with_artists(&self, mut rows: Vec<EventRow>) -> Result<Vec<EventRow>> {
        #[derive(FromRow)]
        struct On {
            event_id: i64,
            #[sqlx(flatten)]
            artist: Artist,
        }
        // Upcoming events are the newest rows, so their ids lie close together.
        let first = rows.iter().map(|r| r.id).min().unwrap_or(0);
        let last = rows.iter().map(|r| r.id).max().unwrap_or(-1);
        let list: Vec<On> = sqlx::query_as(
            "SELECT ea.event_id, a.id, a.name, a.url, a.paper, a.ink, a.face, a.links FROM event_artist ea JOIN artist a ON a.id = ea.artist_id
             WHERE ea.event_id BETWEEN ? AND ? ORDER BY ea.event_id, ea.position",
        )
        .bind(first)
        .bind(last)
        .fetch_all(&self.db)
        .await?;
        let mut by_event: HashMap<i64, Vec<Artist>> = HashMap::new();
        for on in list {
            by_event.entry(on.event_id).or_default().push(on.artist);
        }
        let list: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT DISTINCT o.event_id, v.id, v.name FROM channel own
             JOIN channel c ON c.url = own.url AND c.kind = 'tour' JOIN observation o ON o.channel_id = c.id
             JOIN venue v ON v.id = own.venue_id
             WHERE own.roams AND o.event_id BETWEEN ? AND ? ORDER BY v.name",
        )
        .bind(first)
        .bind(last)
        .fetch_all(&self.db)
        .await?;
        let mut organised: HashMap<i64, Vec<(String, String)>> = HashMap::new();
        for (event, id, name) in list {
            organised.entry(event).or_default().push((id, name));
        }
        let list: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT e.id, v.id, v.name FROM venue h JOIN venue v ON v.id = h.part_of
             JOIN event e ON e.venue_id = h.id WHERE e.id BETWEEN ? AND ?",
        )
        .bind(first)
        .bind(last)
        .fetch_all(&self.db)
        .await?;
        for (event, id, name) in list {
            let all = organised.entry(event).or_default();
            if all.iter().all(|o| o.0 != id) {
                all.push((id, name));
            }
        }
        // What the page says is matched with the floors each time, so both may come later.
        let list: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT e.id, f.id, f.name FROM venue f JOIN event e ON e.venue_id = f.part_of
             JOIN research r ON r.event_id = e.id, json_each(r.slots) s
             WHERE f.floor AND r.slots != '' AND r.state = 'done' AND e.id BETWEEN ? AND ?
                AND f.name = json_extract(s.value, '$.stage') COLLATE NOCASE
             GROUP BY e.id, f.id ORDER BY min(s.key)",
        )
        .bind(first)
        .bind(last)
        .fetch_all(&self.db)
        .await?;
        let mut floors: HashMap<i64, Vec<(String, String)>> = HashMap::new();
        for (event, id, name) in list {
            floors.entry(event).or_default().push((id, name));
        }
        let list: Vec<(i64, String)> = sqlx::query_as(
            "SELECT event_id, sales FROM research
             WHERE sales != '' AND state = 'done' AND event_id BETWEEN ? AND ?",
        )
        .bind(first)
        .bind(last)
        .fetch_all(&self.db)
        .await?;
        let mut sales: HashMap<i64, String> = list.into_iter().collect();
        let list: Vec<(i64, String)> = sqlx::query_as(
            "SELECT event_id, poster FROM research
             WHERE length(poster) > 1 AND state = 'done' AND event_id BETWEEN ? AND ?",
        )
        .bind(first)
        .bind(last)
        .fetch_all(&self.db)
        .await?;
        let mut prints: HashMap<i64, String> = list.into_iter().collect();
        let mut tints = self.preview_papers().await?;
        for r in &mut rows {
            r.tint = tints.remove(&r.id);
            r.print = prints
                .remove(&r.id)
                .and_then(|p| serde_json::from_str(&p).ok());
            let known = sales.remove(&r.id);
            let known = known.unwrap_or_else(|| std::mem::take(&mut r.sales_json));
            if !known.is_empty() {
                r.sales = serde_json::from_str(&known)?;
            }
            r.artists = by_event.remove(&r.id).unwrap_or_default();
            r.floors = floors.remove(&r.id).unwrap_or_default();
            r.organisers = organised.remove(&r.id).unwrap_or_default();
        }
        Ok(rows)
    }

    /// Where this person was: said yes, and it is over. The last one first.
    pub async fn been(&self, profile: i64, now: DateTime<Utc>) -> Result<Vec<EventRow>> {
        let sql = format!(
            "{EVENT} WHERE coalesce(end_date, start_date) < ? AND status != 'cancelled'
                AND id IN (SELECT event_id FROM feedback WHERE profile_id = ? AND answer = 'yes')
             ORDER BY start_date DESC LIMIT 100"
        );
        let rows = sqlx::query_as(&sql)
            .bind(now)
            .bind(profile)
            .fetch_all(&self.db)
            .await?;
        let mut rows = self.with_artists(rows).await?;
        rows.retain(|e| e.ends() < now);
        Ok(rows)
    }

    /// Exhibitions this person has seen, the last one first.
    pub async fn seen_events(&self, profile: i64) -> Result<Vec<EventRow>> {
        let sql = format!(
            "{EVENT} JOIN (SELECT event_id, seen_at FROM seen WHERE profile_id = ?) s
                ON s.event_id = event.id
             WHERE schema_type = 'ExhibitionEvent' ORDER BY s.seen_at DESC"
        );
        let rows = sqlx::query_as(&sql)
            .bind(profile)
            .fetch_all(&self.db)
            .await?;
        self.with_artists(rows).await
    }

    /// Those of the names we know already, whoever they belong to.
    pub async fn known_artists(&self, names: &[String]) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for name in names {
            let known: Option<String> = sqlx::query_scalar(
                "SELECT name FROM artist WHERE name = ?1 COLLATE NOCASE
                        OR id = (SELECT artist_id FROM artist_alias WHERE name = ?1)",
            )
            .bind(name)
            .fetch_optional(&self.db)
            .await?;
            out.extend(known);
        }
        Ok(out)
    }

    pub async fn artist(&self, id: i64) -> Result<Option<Artist>> {
        Ok(
            sqlx::query_as(
                "SELECT id, name, url, paper, ink, face, links FROM artist WHERE id = ?",
            )
            .bind(id)
            .fetch_optional(&self.db)
            .await?,
        )
    }

    /// Where to find them: their website and profiles elsewhere.
    pub async fn set_artist_links(&self, id: i64, url: Option<&str>, links: &str) -> Result<()> {
        sqlx::query("UPDATE artist SET url = ?, links = ? WHERE id = ?")
            .bind(url)
            .bind(links)
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn dress_artist(
        &self,
        id: i64,
        url: Option<&str>,
        look: Option<(&str, &str, &str)>,
    ) -> Result<()> {
        sqlx::query("UPDATE artist SET url = ?, paper = ?, ink = ?, face = ? WHERE id = ?")
            .bind(url)
            .bind(look.map(|l| l.0))
            .bind(look.map(|l| l.1))
            .bind(look.map(|l| l.2))
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Gives one event a look of its own: colours, or `None` for those of poster, artist or
    /// venue, whatever peers say, and a motif ([`EventRow::motif`]).
    pub async fn dress_event(
        &self,
        id: i64,
        look: Option<Colours<'_>>,
        motif: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO event_look (event_id, paper, ink, face, motif)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(look.map(|l| l.0))
        .bind(look.and_then(|l| l.1))
        .bind(look.and_then(|l| l.2))
        .bind(motif)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Another motif, the colours stay.
    pub async fn set_motif(&self, id: i64, motif: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO event_look (event_id, motif) VALUES (?, ?)
             ON CONFLICT (event_id) DO UPDATE SET motif = excluded.motif",
        )
        .bind(id)
        .bind(motif)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// What a peer says about the look of the event it calls `uid`. Never replaces what was
    /// chosen here or came from somebody else first.
    pub async fn suggest_event_look(
        &self,
        channel: i64,
        uid: &str,
        look: Option<&Look>,
    ) -> Result<()> {
        let Some(look) = look else {
            sqlx::query(
                "DELETE FROM event_look WHERE channel_id = ?1 AND event_id =
                    (SELECT event_id FROM observation WHERE channel_id = ?1 AND source_uid = ?2)",
            )
            .bind(channel)
            .bind(uid)
            .execute(&self.db)
            .await?;
            return Ok(());
        };
        sqlx::query(
            "INSERT INTO event_look (event_id, channel_id, paper, ink, face)
             SELECT event_id, channel_id, ?3, ?4, ?5 FROM observation
                WHERE channel_id = ?1 AND source_uid = ?2
             ON CONFLICT (event_id) DO UPDATE
                SET paper = excluded.paper, ink = excluded.ink, face = excluded.face
                WHERE channel_id = excluded.channel_id",
        )
        .bind(channel)
        .bind(uid)
        .bind(&look.paper)
        .bind(&look.ink)
        .bind(&look.face)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Looks chosen here, by event. What peers chose is for them to pass on.
    pub async fn own_event_looks(&self) -> Result<HashMap<i64, Look>> {
        let rows: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
            "SELECT event_id, paper, ink, face FROM event_look
             WHERE channel_id IS NULL AND paper IS NOT NULL AND ink IS NOT NULL",
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, paper, ink, face)| (id, Look { paper, ink, face }))
            .collect())
    }

    pub async fn observations(&self, event: i64) -> Result<Vec<Observation>> {
        Ok(sqlx::query_as(
            "SELECT o.id, o.source, o.extractor, o.model, p.name AS via, o.observed_at FROM observation o
             JOIN channel c ON c.id = o.channel_id
             LEFT JOIN peer p ON c.kind = 'peer' AND p.url = c.url
             WHERE o.event_id = ? ORDER BY o.echo, CASE c.kind WHEN 'gone' THEN 3 WHEN 'peer' THEN 2 WHEN 'tour' THEN 1 WHEN 'hand' THEN 1 ELSE 0 END, o.id",
        )
        .bind(event)
        .fetch_all(&self.db)
        .await?)
    }

    pub async fn decisions(&self, limit: i64) -> Result<Vec<DedupeDecision>> {
        Ok(sqlx::query_as(
            "SELECT d.event_id, e.title, d.candidate, d.decision, d.decided_by, d.reason, d.decided_at
             FROM dedupe_decision d JOIN event e ON e.id = d.event_id ORDER BY d.id DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&self.db)
        .await?)
    }

    /// Takes in one candidate: recognise it, or compare it with what is known, or add it.
    pub async fn observe(&self, channel: i64, venue: &str, c: &EventCandidate) -> Result<Outcome> {
        Ok(self.take_in(channel, venue, c, None).await?.0)
    }

    /// The same from a website that speaks for several houses.
    pub async fn observe_in(
        &self,
        channel: i64,
        venue: &str,
        at: &Where,
        c: &EventCandidate,
    ) -> Result<Outcome> {
        let to = match at {
            Where::In(house) => house,
            _ => venue,
        };
        let (outcome, id) = self.take_in(channel, to, c, None).await?;
        self.put_in(id, venue, at, false).await?;
        Ok(outcome)
    }

    /// Takes in what somebody entered by hand. Returns the event, which may be one we know.
    pub async fn enter(&self, profile: i64, venue: &str, c: &EventCandidate) -> Result<i64> {
        for name in &c.performers {
            self.allow_name(name).await?;
        }
        let address = format!("hand:{venue}");
        let channel = self.add_channel(venue, &address, HAND, 24 * 30).await?;
        Ok(self.take_in(channel, venue, c, Some(profile)).await?.1)
    }

    async fn take_in(
        &self,
        channel: i64,
        venue: &str,
        c: &EventCandidate,
        by: Option<i64>,
    ) -> Result<(Outcome, i64)> {
        if let Some(uid) = &c.source_uid {
            let entries: Vec<(i64, i64, bool)> = sqlx::query_as(
                "SELECT event_id, id, echo FROM observation WHERE channel_id = ? AND source_uid = ?
                 ORDER BY echo",
            )
            .bind(channel)
            .bind(uid)
            .fetch_all(&self.db)
            .await?;
            let mut known = None;
            for entry in entries {
                // An event had the link of this one by mistake. It is still another event.
                let mistaken = c.url.as_ref() == Some(uid)
                    && matching::links_to_its_day(uid, c.start_date)
                    && self.strayed(entry.0, uid).await?;
                if mistaken {
                    continue;
                }
                if entry.2 && self.has_left(entry.0, entry.1, c).await? {
                    // From here on it is read like any other event.
                    sqlx::query("DELETE FROM observation WHERE id = ?")
                        .bind(entry.1)
                        .execute(&self.db)
                        .await?;
                    let why = "the source names another day now";
                    self.log_decision(entry.0, &c.title, "split", "rules", why)
                        .await?;
                    self.never_was_on(entry.0, c.start_date).await?;
                    continue;
                }
                known = Some(entry);
                break;
            }
            if let Some((id, observation, true)) = known {
                self.hear_echo(observation, c).await?;
                return Ok((Outcome::Seen, id));
            }
            if let Some((id, ..)) = known {
                let voice = self.voice(channel, id).await?;
                let changed = self.update(id, c, voice).await?;
                self.record(channel, id, c).await?;
                let outcome = match changed {
                    true => Outcome::Changed,
                    false => Outcome::Seen,
                };
                return Ok((outcome, id));
            }
        }
        let run = matching::is_run(c.start_date, c.end_date);
        let rows: Vec<KnownRow> = sqlx::query_as(
            "SELECT id, title, start_date, end_date, all_day,
                EXISTS (SELECT 1 FROM observation o WHERE o.event_id = event.id AND o.channel_id = ?1) AS own,
                -- A recipe gives other names to its entries than what read the page before (ADR 0040).
                EXISTS (SELECT 1 FROM observation o WHERE o.event_id = event.id AND o.channel_id = ?1
                    AND (o.extractor = 'recipe') = ?8) AS listed,
                (SELECT group_concat(json_extract(o.extract_json, '$.title'), char(10))
                    FROM observation o WHERE o.event_id = event.id) AS told,
                (SELECT o.source_uid FROM observation o
                    WHERE o.event_id = event.id AND o.channel_id = ?1 AND NOT o.echo) AS uid,
                (SELECT json_extract(o.extract_json, '$.url') FROM observation o
                    WHERE o.event_id = event.id AND o.channel_id = ?1 AND NOT o.echo) AS link
             FROM event WHERE visibility != 'private'
                -- The same tour at the same hour in the house next door is another one.
                AND NOT (house_from = 'found' AND venue_id != ?2 AND EXISTS (SELECT 1 FROM venue a
                    JOIN venue b ON b.part_of = a.part_of WHERE a.id = ?2 AND b.id = venue_id))
                AND (venue_id = ?2 OR id IN (SELECT event_id FROM observation WHERE channel_id = ?1))
                AND (start_date BETWEEN ?3 AND ?4 OR (?5 AND start_date <= ?6 AND end_date >= ?7))",
        )
        .bind(channel)
        .bind(venue)
        .bind(c.start_date - Duration::hours(26))
        .bind(c.start_date + Duration::hours(26))
        .bind(run)
        .bind(c.end_date)
        .bind(c.start_date)
        .bind(c.provenance.extractor == "recipe")
        .fetch_all(&self.db)
        .await?;
        let mut known = Vec::new();
        // Two entries of one source are two events, however similar they look. Unless it is one
        // entry that had no link of its own, or a wrong one, when it was read before.
        let another = |k: &&KnownRow| k.listed && c.source_uid.is_some() && !k.relinked(c);
        for k in rows.iter().filter(|k| !another(k)) {
            let mut names = vec![k.title.as_str()];
            for told in k.told.iter().flat_map(|t| t.lines()) {
                if !names.contains(&told) {
                    names.push(told);
                }
            }
            known.extend(names.into_iter().map(|title| Known {
                id: k.id,
                title: title.to_owned(),
                start_date: k.start_date,
                end_date: k.end_date,
                all_day: k.all_day,
                own: k.own,
            }));
        }
        if c.visibility == Visibility::Private {
            // Nobody else may learn of it, not even by a merger.
            return Ok((Outcome::New, self.insert(channel, venue, c, by).await?));
        }
        match matching::decide(c, &known) {
            Decision::Same { id, reason } => {
                if self.is_echo(channel, id, c).await? {
                    return Ok((Outcome::Seen, id));
                }
                self.record(channel, id, c).await?;
                let voice = self.voice(channel, id).await?;
                self.update(id, c, voice).await?;
                self.log_decision(id, &c.title, "same", "rules", &reason)
                    .await?;
                Ok((Outcome::Merged, id))
            }
            Decision::New => Ok((Outcome::New, self.insert(channel, venue, c, by).await?)),
        }
    }

    async fn insert(
        &self,
        channel: i64,
        venue: &str,
        c: &EventCandidate,
        by: Option<i64>,
    ) -> Result<i64> {
        let id = self.create(None, venue, c, by).await?;
        self.record(channel, id, c).await?;
        Ok(id)
    }

    /// The event alone. Whoever calls this gives it an observation.
    /// `number`: it had this one before.
    pub(crate) async fn create(
        &self,
        number: Option<i64>,
        venue: &str,
        c: &EventCandidate,
        by: Option<i64>,
    ) -> Result<i64> {
        let now = Utc::now();
        // A number that went into another event is never given again: calendars, addresses and
        // other instances still know it.
        let id = sqlx::query(
            "INSERT INTO event (id, title, schema_type, start_date, end_date, all_day, door_time, status,
                venue_id, description, url, ticket_url, price, visibility, profile_id, sales, created_at, updated_at)
             VALUES (coalesce(?, (SELECT max(coalesce((SELECT max(id) FROM event), 0),
                coalesce((SELECT max(old_id) FROM merged), 0)) + 1)),
                ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(number)
        .bind(&c.title)
        .bind(c.schema_type.as_str())
        .bind(c.start_date)
        .bind(c.end_date)
        .bind(c.all_day)
        .bind(c.door_time)
        .bind(c.status.as_str())
        .bind(venue)
        .bind(&c.description)
        .bind(&c.url)
        .bind(&c.ticket_url)
        .bind(&c.price)
        .bind(c.visibility.as_str())
        .bind(by)
        .bind(sales_json(c)?)
        .bind(now)
        .bind(now)
        .execute(&self.db)
        .await?
        .last_insert_rowid();
        self.set_city(id, c).await?;
        self.add_artists(id, &c.performers).await?;
        Ok(id)
    }

    /// A city without a venue. With one, the venue knows better where it is.
    async fn set_city(&self, id: i64, c: &EventCandidate) -> Result<()> {
        if let (Some(city), None) = (&c.city, &c.venue_name) {
            sqlx::query("UPDATE event SET locality = ? WHERE id = ?")
                .bind(city.to_lowercase())
                .bind(id)
                .execute(&self.db)
                .await?;
        }
        Ok(())
    }

    /// The page of an event names the hall its organiser left out: from now on it is there.
    /// `channel`: through which that venue hears of the organiser.
    pub async fn move_in(
        &self,
        id: i64,
        channel: i64,
        venue: &str,
        c: &EventCandidate,
    ) -> Result<()> {
        self.record(channel, id, c).await?;
        sqlx::query(
            "UPDATE event SET venue_id = ?, sequence = sequence + 1, updated_at = ? WHERE id = ?",
        )
        .bind(venue)
        .bind(Utc::now())
        .bind(id)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Is this event only known because this profile entered it? Then it is theirs to change.
    pub async fn is_theirs(&self, event: &EventRow, profile: i64) -> Result<bool> {
        if event.profile_id != Some(profile) {
            return Ok(false);
        }
        let readers = self.readers(event.id).await?;
        Ok(readers.iter().all(|(kind, ..)| kind == HAND))
    }

    /// Replaces an event entered by hand, also with less than before. Whose it is was checked.
    pub async fn rewrite(&self, id: i64, venue: &str, c: &EventCandidate) -> Result<()> {
        let Some(old) = self.any_event(id).await? else {
            return Ok(());
        };
        for name in &c.performers {
            self.allow_name(name).await?;
        }
        let moved = old.start_date != c.start_date;
        let changed = moved || old.status != c.status.as_str();
        sqlx::query("DELETE FROM observation WHERE event_id = ?")
            .bind(id)
            .execute(&self.db)
            .await?;
        sqlx::query("DELETE FROM event_artist WHERE event_id = ?")
            .bind(id)
            .execute(&self.db)
            .await?;
        sqlx::query(
            "UPDATE event SET title = ?, schema_type = ?, start_date = ?, end_date = ?, all_day = ?,
                door_time = ?, status = ?, venue_id = ?, description = ?, url = ?, ticket_url = ?,
                price = ?, visibility = ?, sales = ?, previous_start = ?, sequence = sequence + ?, updated_at = ?
             WHERE id = ?",
        )
        .bind(&c.title)
        .bind(c.schema_type.as_str())
        .bind(c.start_date)
        .bind(c.end_date)
        .bind(c.all_day)
        .bind(c.door_time)
        .bind(c.status.as_str())
        .bind(venue)
        .bind(&c.description)
        .bind(&c.url)
        .bind(&c.ticket_url)
        .bind(&c.price)
        .bind(c.visibility.as_str())
        .bind(sales_json(c)?)
        .bind(if moved { Some(old.start_date) } else { old.previous_start })
        .bind(i64::from(changed))
        .bind(Utc::now())
        .bind(id)
        .execute(&self.db)
        .await?;
        self.add_artists(id, &c.performers).await?;
        let address = format!("hand:{venue}");
        let channel = self.add_channel(venue, &address, HAND, 24 * 30).await?;
        self.record(channel, id, c).await?;
        if moved {
            sqlx::query(
                "DELETE FROM feedback WHERE event_id = ?1 AND answer IN ('yes', 'maybe')
                    AND profile_id IS NOT (SELECT profile_id FROM event WHERE id = ?1)",
            )
            .bind(id)
            .execute(&self.db)
            .await?;
            self.uncount(id).await?;
        }
        self.tidy_places().await
    }

    pub async fn delete_event(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM event WHERE id = ?")
            .bind(id)
            .execute(&self.db)
            .await?;
        self.tidy_places().await
    }

    /// Private places without events have done their duty.
    pub(crate) async fn tidy_places(&self) -> Result<()> {
        sqlx::query(
            "DELETE FROM venue WHERE profile_id IS NOT NULL
                AND NOT EXISTS (SELECT 1 FROM event e WHERE e.venue_id = venue.id)",
        )
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Who speaks here? The venue itself comes before a tour or a person, those before peers, then the first source.
    pub(crate) async fn voice(&self, channel: i64, event: i64) -> Result<Voice> {
        let first: Option<i64> = sqlx::query_scalar(
            "SELECT o.channel_id FROM observation o JOIN channel c ON c.id = o.channel_id
             WHERE o.event_id = ? ORDER BY o.echo, CASE c.kind WHEN 'peer' THEN 2 WHEN 'tour' THEN 1 WHEN 'hand' THEN 1 ELSE 0 END, o.id LIMIT 1",
        )
        .bind(event)
        .fetch_optional(&self.db)
        .await?;
        if first == Some(channel) {
            return Ok(Voice::Lead);
        }
        let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM channel WHERE id = ?")
            .bind(channel)
            .fetch_optional(&self.db)
            .await?;
        Ok(match kind.as_deref() {
            Some(crate::PEER) => Voice::Peer,
            _ => Voice::Second,
        })
    }

    pub(crate) async fn update(&self, id: i64, c: &EventCandidate, voice: Voice) -> Result<bool> {
        let owner = voice == Voice::Lead;
        let Some(old) = self.any_event(id).await? else {
            return Ok(false);
        };
        // Learning the time of a day we knew is not a new date.
        let refined = old.all_day
            && !c.all_day
            && matching::same_day((old.start_date, true), (c.start_date, false));
        // An exhibition that is open has begun, whatever day a page names now.
        let running = old.is_run()
            && matching::is_run(c.start_date, c.end_date)
            && old.start_date.min(c.start_date) <= Utc::now();
        // One that names only the day does not take away the hour its own page told.
        let vaguer = owner
            && c.all_day
            && !old.all_day
            && matching::same_day((c.start_date, true), (old.start_date, false));
        let start = match owner {
            true if vaguer => old.start_date,
            true if running => old.start_date.min(c.start_date),
            true => c.start_date,
            false => old.start_date,
        };
        let moved = owner && old.start_date != start && !refined && !running;
        let cancelled =
            voice != Voice::Peer && c.status == EventStatus::Cancelled && !old.cancelled();
        let revived = owner && c.status == EventStatus::Scheduled && old.cancelled();
        let changed = moved || cancelled || revived;
        let kind = if owner && c.schema_type != SchemaType::Event || old.kind() == SchemaType::Event
        {
            c.schema_type
        } else {
            old.kind()
        };
        // A wrong link does not stay only because the source has none now.
        let stray = match &old.url {
            Some(url) if c.url.as_ref() != Some(url) => self.strayed(id, url).await?,
            _ => false,
        };
        let old_url = old.url.clone().filter(|_| !stray);
        fn pick<T: Clone>(owner: bool, new: &Option<T>, old: &Option<T>) -> Option<T> {
            if owner {
                new.clone().or(old.clone())
            } else {
                old.clone().or(new.clone())
            }
        }
        let status = if cancelled {
            c.status.as_str()
        } else if revived {
            "scheduled"
        } else {
            &old.status
        };
        sqlx::query(
            "UPDATE event SET title = ?, schema_type = ?, start_date = ?, end_date = ?, all_day = ?,
                door_time = ?, status = ?, description = ?, url = ?, ticket_url = ?, price = ?,
                previous_start = ?, sequence = sequence + ?, updated_at = ? WHERE id = ?",
        )
        .bind(if owner { &c.title } else { &old.title })
        .bind(kind.as_str())
        .bind(start)
        .bind(pick(owner, &c.end_date, &old.end_date.filter(|_| !moved)))
        .bind(if owner && !vaguer { c.all_day } else { old.all_day })
        .bind(pick(owner, &c.door_time, &old.door_time.filter(|_| !moved)))
        .bind(status)
        .bind(pick(owner, &c.description, &old.description))
        .bind(pick(owner, &c.url, &old_url))
        .bind(pick(owner, &c.ticket_url, &old.ticket_url))
        .bind(pick(owner, &c.price, &old.price))
        .bind(if moved { Some(old.start_date) } else { old.previous_start })
        .bind(i64::from(changed))
        .bind(Utc::now())
        .bind(id)
        .execute(&self.db)
        .await?;
        if c.visibility == Visibility::Public && old.visibility != c.visibility.as_str() {
            // Somebody here knew of it before the world did.
            sqlx::query("UPDATE event SET visibility = 'public' WHERE id = ?")
                .bind(id)
                .execute(&self.db)
                .await?;
        }
        if !c.sales.is_empty() && (owner || old.sales.is_empty()) {
            sqlx::query("UPDATE event SET sales = ? WHERE id = ?")
                .bind(sales_json(c)?)
                .bind(id)
                .execute(&self.db)
                .await?;
        }
        if owner {
            self.set_city(id, c).await?;
        }
        self.add_artists(id, &c.performers).await?;
        if moved {
            // The new date may not suit anyone who said yes to the old one (DESIGN.md).
            sqlx::query("DELETE FROM feedback WHERE event_id = ? AND answer IN ('yes', 'maybe')")
                .bind(id)
                .execute(&self.db)
                .await?;
            self.uncount(id).await?;
        }
        Ok(changed)
    }

    /// Does this address belong to another event? It names a day that is not the event's, and
    /// one of the same source is on that day. If there is none, the event may have been put off
    /// and kept its address. A day before we knew the event is most likely that of a blog post.
    async fn strayed(&self, id: i64, url: &str) -> Result<bool> {
        let Some(e) = self.any_event(id).await? else {
            return Ok(false);
        };
        let known = e.created_at.date_naive();
        let ahead = matching::days_in(url).iter().any(|(_, d)| *d > known);
        if !ahead || e.is_run() || matching::links_to_its_day(url, e.start_date) {
            return Ok(false);
        }
        let others: Vec<DateTime<Utc>> = sqlx::query_scalar(
            "SELECT DISTINCT e.start_date FROM observation o
             JOIN observation n ON n.channel_id = o.channel_id
             JOIN event e ON e.id = n.event_id WHERE o.event_id = ?1 AND e.id != ?1",
        )
        .bind(id)
        .fetch_all(&self.db)
        .await?;
        let there = |start: &DateTime<Utc>| matching::links_to_its_day(url, *start);
        Ok(others.iter().any(there))
    }

    pub(crate) async fn add_artists(&self, event: i64, names: &[String]) -> Result<()> {
        // Whoever comes later stands behind those who are there.
        let there: i64 = sqlx::query_scalar("SELECT count(*) FROM event_artist WHERE event_id = ?")
            .bind(event)
            .fetch_one(&self.db)
            .await?;
        for (i, printed) in names.iter().enumerate() {
            let name = matching::without_instrument(printed);
            // Whoever has been here with the instrument is not somebody else now.
            let known: bool = sqlx::query_scalar(
                "SELECT ?2 != ?3 AND EXISTS (SELECT 1 FROM event_artist ea JOIN artist a ON a.id = ea.artist_id
                 WHERE ea.event_id = ?1 AND a.name = ?2 COLLATE NOCASE)",
            )
            .bind(event)
            .bind(printed)
            .bind(name)
            .fetch_one(&self.db)
            .await?;
            if known {
                continue;
            }
            // A person removed or corrected the name (ADR 0073).
            sqlx::query(
                "INSERT INTO artist (name) SELECT ?1
                 WHERE NOT EXISTS (SELECT 1 FROM artist_alias WHERE name = ?1) ON CONFLICT DO NOTHING",
            )
            .bind(name)
            .execute(&self.db)
            .await?;
            sqlx::query(
                "INSERT INTO event_artist (event_id, artist_id, position)
                 SELECT ?1, id, ?2 FROM artist WHERE name = ?3 COLLATE NOCASE
                    OR id = (SELECT artist_id FROM artist_alias WHERE name = ?3) ON CONFLICT DO NOTHING",
            )
            .bind(event)
            .bind(there + i as i64)
            .bind(name)
            .execute(&self.db)
            .await?;
        }
        Ok(())
    }

    async fn record(&self, channel: i64, event: i64, c: &EventCandidate) -> Result<()> {
        sqlx::query(
            "INSERT INTO observation (channel_id, event_id, source_uid, source, extractor, model,
                raw_hash, extract_json, observed_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (channel_id, event_id) WHERE NOT echo DO UPDATE SET source_uid = excluded.source_uid,
                source = excluded.source, extractor = excluded.extractor, model = excluded.model,
                raw_hash = excluded.raw_hash, extract_json = excluded.extract_json,
                observed_at = excluded.observed_at",
        )
        .bind(channel)
        .bind(event)
        .bind(&c.source_uid)
        .bind(&c.provenance.source)
        .bind(&c.provenance.extractor)
        .bind(&c.provenance.model)
        .bind(&c.provenance.raw_hash)
        .bind(serde_json::to_string(c)?)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// The second entry of a source for the same event says what it says, without a say.
    pub(crate) async fn hear_echo(&self, observation: i64, c: &EventCandidate) -> Result<()> {
        sqlx::query(
            "UPDATE observation SET source = ?, extractor = ?, model = ?, raw_hash = ?,
                extract_json = ?, observed_at = ? WHERE id = ?",
        )
        .bind(&c.provenance.source)
        .bind(&c.provenance.extractor)
        .bind(&c.provenance.model)
        .bind(&c.provenance.raw_hash)
        .bind(serde_json::to_string(c)?)
        .bind(Utc::now())
        .bind(observation)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Is an echo about another evening by now? Yes if its address names the day it gives. If
    /// not, only when it gave that day before, too: an event that is put off moves with all its
    /// entries, but one after the other.
    async fn has_left(&self, event: i64, echo: i64, c: &EventCandidate) -> Result<bool> {
        let Some(e) = self.any_event(event).await? else {
            return Ok(false);
        };
        let there = (c.start_date, c.all_day);
        let run = e.is_run() || matching::is_run(c.start_date, c.end_date);
        if run || matching::same_day((e.start_date, e.all_day), there) {
            return Ok(false);
        }
        let fits = |start| {
            let url = c.url.as_deref();
            url.is_some_and(|u| matching::links_to_its_day(u, start))
        };
        if fits(c.start_date) && !fits(e.start_date) {
            return Ok(true);
        }
        let before: String =
            sqlx::query_scalar("SELECT extract_json FROM observation WHERE id = ?")
                .bind(echo)
                .fetch_one(&self.db)
                .await?;
        let before: EventCandidate = serde_json::from_str(&before)?;
        Ok(matching::same_day(
            (before.start_date, before.all_day),
            there,
        ))
    }

    /// The day an event seemed to be on first was that of another one, so it was never put off.
    pub(crate) async fn never_was_on(&self, event: i64, day: DateTime<Utc>) -> Result<()> {
        let before = self.any_event(event).await?.and_then(|e| e.previous_start);
        if before.is_some_and(|b| matching::same_day((b, false), (day, false))) {
            sqlx::query("UPDATE event SET previous_start = NULL WHERE id = ?")
                .bind(event)
                .execute(&self.db)
                .await?;
        }
        Ok(())
    }

    /// Puts right what earlier versions wrote. Nothing happens the second time.
    ///
    /// Events two of which had been one say "instead of" the day of the other. And runs ended
    /// when their last day began; `midnight` knows the time zone. A calendar file means it when
    /// it says midnight, as do people.
    pub async fn mend(&self, midnight: impl Fn(DateTime<Utc>) -> bool) -> Result<()> {
        let parted: Vec<(i64, DateTime<Utc>)> = sqlx::query_as(
            "SELECT DISTINCT e.id, other.start_date FROM event e
             JOIN dedupe_decision d ON d.event_id = e.id AND d.decision = 'split'
             JOIN observation o ON o.event_id = e.id
             JOIN observation n ON n.channel_id = o.channel_id AND n.event_id != e.id
             JOIN event other ON other.id = n.event_id
             WHERE e.previous_start IS NOT NULL",
        )
        .fetch_all(&self.db)
        .await?;
        for (id, day) in parted {
            self.never_was_on(id, day).await?;
        }
        let read: Vec<(i64, DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
            "SELECT id, start_date, end_date FROM event e WHERE end_date IS NOT NULL
                AND EXISTS (SELECT 1 FROM observation o WHERE o.event_id = e.id
                    AND o.extractor IN ('llm', 'jsonld'))
                AND NOT EXISTS (SELECT 1 FROM observation o WHERE o.event_id = e.id
                    AND o.extractor NOT IN ('llm', 'jsonld'))",
        )
        .fetch_all(&self.db)
        .await?;
        for (id, start, end) in read {
            if matching::is_run(start, Some(end)) && midnight(end) {
                sqlx::query("UPDATE event SET end_date = ? WHERE id = ?")
                    .bind(end + Duration::minutes(1439))
                    .bind(id)
                    .execute(&self.db)
                    .await?;
            }
        }
        Ok(())
    }

    /// The same for sources that give their entries no name: is this the one that is an echo?
    async fn is_echo(&self, channel: i64, event: i64, c: &EventCandidate) -> Result<bool> {
        let entries: Vec<(i64, bool, String)> = sqlx::query_as(
            "SELECT id, echo, extract_json FROM observation WHERE channel_id = ? AND event_id = ?
             ORDER BY echo",
        )
        .bind(channel)
        .bind(event)
        .fetch_all(&self.db)
        .await?;
        for (id, echo, json) in entries {
            let entry: EventCandidate = serde_json::from_str(&json)?;
            if entry.title == c.title && entry.start_date == c.start_date {
                if echo {
                    self.hear_echo(id, c).await?;
                }
                return Ok(echo);
            }
        }
        Ok(false)
    }

    pub(crate) async fn log_decision(
        &self,
        event: i64,
        other: &str,
        what: &str,
        who: &str,
        why: &str,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO dedupe_decision (event_id, candidate, decision, decided_by, reason, decided_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(event)
        .bind(other)
        .bind(what)
        .bind(who)
        .bind(why)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Venue;
    use happenings_core::Answer;

    async fn store() -> (Store, i64, i64) {
        let s = Store::in_memory().await.unwrap();
        let v = Venue {
            id: "hof".into(),
            name: "Hof 12".into(),
            ..Venue::default()
        };
        s.save_venue(&v).await.unwrap();
        let a = s
            .add_channel("hof", "https://a.example", "web", 72)
            .await
            .unwrap();
        let b = s
            .add_channel("hof", "https://b.example", "web", 72)
            .await
            .unwrap();
        (s, a, b)
    }

    fn candidate(uid: &str, title: &str, hours: i64) -> EventCandidate {
        let start = Utc::now() + Duration::hours(hours);
        EventCandidate {
            source_uid: Some(uid.into()),
            ..EventCandidate::new(title, start)
        }
    }

    #[tokio::test]
    async fn the_hour_of_the_page_stays_when_the_programme_has_only_the_day() {
        let (s, a, _) = store().await;
        let day = Utc::now().date_naive() + chrono::Days::new(5);
        let day = day.and_time(chrono::NaiveTime::MIN).and_utc();
        let night = |start| EventCandidate {
            all_day: true,
            ..EventCandidate {
                start_date: start,
                ..candidate("1", "Kellernacht", 0)
            }
        };
        s.observe(a, "hof", &night(day)).await.unwrap();
        let hour = day + Duration::hours(22);
        // Another day is another event.
        s.learn_start(1, hour + Duration::days(1)).await.unwrap();
        assert!(s.event(1).await.unwrap().unwrap().all_day);
        s.learn_start(1, hour).await.unwrap();
        let longer = EventCandidate {
            description: Some("Bis morgens".into()),
            ..night(day)
        };
        s.observe(a, "hof", &longer).await.unwrap();
        let e = s.event(1).await.unwrap().unwrap();
        assert_eq!((e.start_date, e.all_day), (hour, false));
        assert!(e.description.is_some() && e.previous_start.is_none());

        // The programme says another day: that counts.
        let moved = day + Duration::days(2);
        s.observe(a, "hof", &night(moved)).await.unwrap();
        let e = s.event(1).await.unwrap().unwrap();
        assert_eq!((e.start_date, e.all_day), (moved, true));
    }

    #[tokio::test]
    async fn two_sources_become_one_event_with_two_observations() {
        let (s, a, b) = store().await;
        let first = candidate("1", "Lotte Fluss", 48);
        let second = EventCandidate {
            price: Some("12 €".into()),
            ..candidate("x", "LOTTE FLUSS (Folk)", 48)
        };
        assert_eq!(s.observe(a, "hof", &first).await.unwrap(), Outcome::New);
        assert_eq!(s.observe(b, "hof", &second).await.unwrap(), Outcome::Merged);
        let events = s.upcoming(Utc::now()).await.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0].title, "Lotte Fluss",
            "the first source keeps the title"
        );
        assert_eq!(
            events[0].price.as_deref(),
            Some("12 €"),
            "the second fills the gap"
        );
        assert_eq!(s.observations(events[0].id).await.unwrap().len(), 2);
        assert_eq!(s.decisions(10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn two_shows_of_one_source_stay_two() {
        let (s, a, _) = store().await;
        s.observe(a, "hof", &candidate("1", "Kindertheater", 48))
            .await
            .unwrap();
        s.observe(a, "hof", &candidate("2", "Kindertheater", 51))
            .await
            .unwrap();
        assert_eq!(s.upcoming(Utc::now()).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_new_date_reopens_the_answer() {
        let (s, a, _) = store().await;
        let owner = s.create_profile("Ich", true).await.unwrap();
        let c = candidate("1", "Plattenabend", 48);
        s.observe(a, "hof", &c).await.unwrap();
        let id = s.upcoming(Utc::now()).await.unwrap()[0].id;
        s.answer(owner.id, id, Answer::Yes, "web").await.unwrap();
        assert_eq!(s.observe(a, "hof", &c).await.unwrap(), Outcome::Seen);
        assert_eq!(s.answers(owner.id).await.unwrap()[&id], Answer::Yes);

        let moved = EventCandidate {
            start_date: c.start_date + Duration::days(1),
            ..c.clone()
        };
        assert_eq!(s.observe(a, "hof", &moved).await.unwrap(), Outcome::Changed);
        let e = s.event(id).await.unwrap().unwrap();
        assert_eq!(e.sequence, 1);
        assert_eq!(
            e.previous_start.unwrap().timestamp(),
            c.start_date.timestamp()
        );
        assert!(s.answers(owner.id).await.unwrap().is_empty());
    }

    /// Nights at a club whose addresses name the day, `linked` to that of some day.
    fn night(day: i64, linked: Option<i64>, shared: bool) -> EventCandidate {
        let on = |n: i64| (Utc::now() + Duration::days(n)).date_naive();
        let url = linked.map(|n| format!("https://a.example/schedule/{}", on(n)));
        EventCandidate {
            source_uid: url.clone().filter(|_| !shared),
            url,
            ..EventCandidate::new(
                "Clubnight",
                on(day).and_hms_opt(21, 0, 0).unwrap().and_utc(),
            )
        }
    }

    #[tokio::test]
    async fn wrong_links_are_put_right_by_the_next_reading() {
        let shifted = [
            night(9, Some(14), false),
            night(14, Some(16), false),
            night(16, None, false),
        ];
        let shared = [
            night(9, Some(14), true),
            night(14, Some(14), true),
            night(16, Some(16), false),
        ];
        let right = [9, 14, 16].map(|n| night(n, Some(n), false));
        for before in [shifted, shared] {
            for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2]] {
                let (s, a, _) = store().await;
                let me = s.create_profile("Ich", true).await.unwrap().id;
                for c in &before {
                    s.observe(a, "hof", c).await.unwrap();
                }
                for id in 1..=3 {
                    s.answer(me, id, Answer::Yes, "web").await.unwrap();
                }
                for _ in 0..2 {
                    for i in order {
                        s.observe(a, "hof", &right[i]).await.unwrap();
                    }
                    let events = s.upcoming(Utc::now()).await.unwrap();
                    assert_eq!(events.len(), 3, "{order:?}");
                    for (e, c) in events.iter().zip(&right) {
                        assert_eq!((e.start_date, &e.url), (c.start_date, &c.url));
                        assert_eq!(e.sequence, 0, "nobody is told of a new date");
                    }
                    assert_eq!(s.answers(me).await.unwrap().len(), 3);
                }
            }
        }
    }

    /// Wrong links from a model, and then a recipe reads the same page (ADR 0040).
    #[tokio::test]
    async fn a_recipe_puts_the_links_of_a_model_right_and_doubles_nothing() {
        let by = |extractor: &str, mut c: EventCandidate| {
            c.provenance.extractor = extractor.into();
            c
        };
        let models = [
            [
                night(9, Some(14), false),
                night(14, Some(16), false),
                night(16, None, false),
            ],
            [
                night(9, Some(14), true),
                night(14, Some(14), true),
                night(16, Some(16), false),
            ],
            [9, 14, 16].map(|n| night(n, Some(n), false)),
        ];
        let right = [9, 14, 16].map(|n| night(n, Some(n), false));
        for before in &models {
            for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2]] {
                let (s, a, _) = store().await;
                for c in before {
                    s.observe(a, "hof", &by("llm", c.clone())).await.unwrap();
                }
                for extractor in ["recipe", "recipe", "llm"] {
                    for i in order {
                        let c = by(extractor, right[i].clone());
                        s.observe(a, "hof", &c).await.unwrap();
                    }
                    let events = s.upcoming(Utc::now()).await.unwrap();
                    assert_eq!(events.len(), 3, "{order:?}, {extractor}");
                    for (i, (e, c)) in events.iter().zip(&right).enumerate() {
                        assert_eq!(e.id, i as i64 + 1);
                        assert_eq!((e.start_date, &e.url), (c.start_date, &c.url));
                    }
                }
            }
        }
    }

    #[tokio::test]
    async fn a_wrong_link_goes_even_without_a_better_one() {
        let (s, a, _) = store().await;
        s.observe(a, "hof", &night(9, Some(14), false))
            .await
            .unwrap();
        let url = |id| {
            let s = &s;
            async move { s.event(id).await.unwrap().unwrap().url }
        };
        // Nothing else is on that day: it may have been put off.
        s.observe(a, "hof", &night(9, None, false)).await.unwrap();
        assert!(url(1).await.is_some());
        s.observe(a, "hof", &night(14, Some(14), false))
            .await
            .unwrap();
        s.observe(a, "hof", &night(9, None, false)).await.unwrap();
        assert_eq!(url(1).await, None);
        // A right one stays if the source leaves it out once.
        s.observe(a, "hof", &night(14, None, false)).await.unwrap();
        assert!(url(2).await.is_some());
        // And an event that is put off is still the same.
        let moved = EventCandidate {
            source_uid: night(14, Some(14), false).source_uid,
            url: night(14, Some(14), false).url,
            ..night(20, None, false)
        };
        s.observe(a, "hof", &night(14, Some(14), false))
            .await
            .unwrap();
        assert_eq!(s.observe(a, "hof", &moved).await.unwrap(), Outcome::Changed);
        assert_eq!(s.upcoming(Utc::now()).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn channels_wait_for_their_interval() {
        let (s, a, _) = store().await;
        let now = Utc::now();
        assert_eq!(s.due_channels(now).await.unwrap().len(), 2);
        let read = crate::RunResult::Read {
            extractor: "ical".into(),
            raw_hash: "h".into(),
            feed_url: None,
            pages: None,
        };
        s.finish_run(a, &read).await.unwrap();
        assert_eq!(s.due_channels(now).await.unwrap().len(), 1);
        assert_eq!(
            s.due_channels(now + Duration::hours(73))
                .await
                .unwrap()
                .len(),
            2
        );
        s.finish_run(a, &crate::RunResult::Failed("kaputt".into()))
            .await
            .unwrap();
        assert_eq!(
            s.due_channels(now + Duration::hours(7))
                .await
                .unwrap()
                .len(),
            2,
            "retry sooner"
        );
    }
}
