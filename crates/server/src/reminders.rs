//! What somebody would be sorry to miss: an exhibition they want to see is about to close,
//! tickets go on sale, or an artist or a series they follow has a new date nearby. The wall shows it, the
//! calendar feed has a day for it, and one mail a day at most says so.

use crate::community::{invite_to, Community};
use crate::present::{Person, World};
use crate::{labels, App};
use chrono::{DateTime, Duration, NaiveDate, Timelike, Utc};
use chrono_tz::Tz;
use happenings_core::{Answer, SchemaType};
use happenings_store::{EventRow, Profile};
use std::collections::HashSet;

/// Two weekends are left.
const BEFORE_THE_END: i64 = 14;
/// So early somebody hears of a sale.
const BEFORE_A_SALE: i64 = 48;
/// A date known for longer is no news.
const NEWS_DAYS: i64 = 7;
/// So many lines fit into one mail. The others have their turn the next day.
const MOST: usize = 12;
/// Nobody wants mail or a notification at night.
pub const AWAKE: std::ops::Range<u32> = 9..21;

/// The last day of an exhibition this person wants to see and has not seen, if it is near.
pub fn ends(person: &Person, e: &EventRow, tz: Tz, now: DateTime<Utc>) -> Option<NaiveDate> {
    let wants = matches!(person.answer(e.id), Answer::Yes | Answer::Maybe);
    let open = e.kind() == SchemaType::ExhibitionEvent && e.under_way(now) && !e.cancelled();
    if !wants || !open || person.seen.contains_key(&e.id) || e.ends() < now {
        return None;
    }
    let last = last_day(e, tz);
    (last - now.with_timezone(&tz).date_naive() <= Duration::days(BEFORE_THE_END)).then_some(last)
}

/// The last day somebody can go. Ends without a time are midnight, either before that day
/// begins or after it is over, so the day named by the source counts.
pub fn last_day(e: &EventRow, tz: Tz) -> NaiveDate {
    e.ends().with_timezone(&tz).date_naive()
}

/// The first day on which `ends` would speak up, for calendars.
pub fn first_call(last: NaiveDate) -> NaiveDate {
    last - Duration::days(BEFORE_THE_END)
}

/// One line of a mail.
#[derive(Debug, Clone, PartialEq)]
pub struct Reminder {
    pub event: i64,
    /// Of what, see the table `reminded`.
    pub what: String,
    pub text: String,
}

/// Everything there is to say to them now, whether they know it already or not.
pub fn all(world: &World, person: &Person, tz: Tz, now: DateTime<Utc>) -> Vec<Reminder> {
    let mut out = Vec::new();
    let mut series = HashSet::new();
    for e in &world.events {
        let place = world.place(e);
        let at = place.map(|v| v.name.as_str()).unwrap_or_default();
        let mut add = |what: String, text: String| {
            let event = e.id;
            out.push(Reminder { event, what, text });
        };
        if let Some(last) = ends(person, e, tz, now) {
            let text = format!("{}, {at}: {}.", e.title, labels::closes(last, now, tz));
            add(format!("ends:{last}"), text);
        }
        if let Some(s) = person.sale(e, now) {
            if s.start < now + Duration::hours(BEFORE_A_SALE) {
                let text = format!("{}, {at}: {}.", e.title, labels::sale(s, now, tz));
                add(format!("sale:{}", s.start.timestamp()), text);
            }
        }
        let artist = e
            .artists
            .iter()
            .find(|a| person.follows.artists.contains(&a.id))
            .map(|a| ("artist", &a.name));
        // Of a series only the next date: often a whole season is announced at once.
        let evening = person
            .series(e)
            .filter(|s| e.start_date > now && !e.cancelled() && series.insert(s.id))
            .map(|s| ("series", &s.words));
        if let Some((what, name)) = artist.or(evening) {
            let news = e.created_at > now - Duration::days(NEWS_DAYS) && e.start_date > now;
            let open = person.answer(e.id) == Answer::Open && !person.hides(e) && !e.cancelled();
            if news && open && person.in_reach(e, place) {
                let day = labels::date(e.start_date, tz);
                let city = place.map(|v| v.city.as_str()).filter(|c| !c.is_empty());
                let city = city.map(|c| format!(", {c}")).unwrap_or_default();
                let text = format!("Neuer Termin von {}: {day}, {at}{city}.", name);
                add(what.into(), text);
            }
        }
    }
    out
}

/// What to write to this person now. Separate from sending, so it can be tested.
pub async fn due(app: &App, p: &Profile, now: DateTime<Utc>) -> anyhow::Result<Vec<Reminder>> {
    let tz = app.config.tz;
    if !p.settings.remind || !AWAKE.contains(&now.with_timezone(&tz).hour()) {
        return Ok(Vec::new());
    }
    let known = app.store.reminded(p.id).await?;
    // A little less than a day, or it would be later every time.
    let last = known.iter().filter(|k| !k.3).map(|k| k.2).max();
    if last.is_some_and(|t| now - t < Duration::hours(20)) {
        return Ok(Vec::new());
    }
    let world = World::load(app, Some(p.id)).await?;
    let person = Person::load(app, p.clone()).await?;
    let mut due = all(&world, &person, tz, now);
    due.retain(|r| !known.iter().any(|k| k.0 == r.event && k.1 == r.what));
    due.truncate(MOST);
    Ok(due)
}

fn letter(app: &App, due: &[Reminder]) -> (String, String) {
    let base = &app.config.public_url;
    let subject = match due {
        [one] => one.text.trim_end_matches('.').to_owned(),
        _ => format!("{} Sachen, die du nicht verpassen willst", due.len()),
    };
    let lines: Vec<String> = due
        .iter()
        .map(|r| format!("{}\n{base}/event/{}", r.text, r.event))
        .collect();
    let end = format!("Solche Mails schaltest du hier ab: {base}/einstellungen/kalender");
    (subject, format!("{}\n\n{end}\n", lines.join("\n\n")))
}

pub async fn round(app: &App, now: DateTime<Utc>) -> anyhow::Result<()> {
    let Some(mailer) = &app.mailer else {
        return Ok(());
    };
    let door = Community::load(app).await?.door(app);
    for p in app.store.profiles().await? {
        let Some(to) = invite_to(door, &p) else {
            continue;
        };
        let due = due(app, &p, now).await?;
        if due.is_empty() {
            continue;
        }
        let (subject, text) = letter(app, &due);
        if let Err(e) = mailer.write(to, &subject, text).await {
            tracing::warn!("reminders for {}: {e}", p.name);
            continue;
        }
        for r in &due {
            app.store.remind(p.id, r.event, &r.what, now).await?;
        }
    }
    Ok(())
}
