//! Keeps everyone's calendar in step: invitations out, answers in (ADR 0008).

use crate::community::{invite_to, Community};
use crate::present::{self, Person};
use crate::{reminders, App};
use chrono::{Duration, Utc};
use happenings_core::Answer;
use happenings_output_ical::Item;
use happenings_output_imip::Method;
use happenings_store::{EventRow, Profile, Venue};

/// A suggestion needs at least one strong reason, e.g. a followed venue.
const MIN_SCORE: f64 = 24.0;

pub async fn run(app: &App) -> anyhow::Result<()> {
    let Some(mailer) = &app.mailer else {
        return Ok(());
    };
    match mailer.replies().await {
        Ok(replies) => {
            for r in replies {
                take_reply(app, &r.uid, &r.from, r.answer).await?;
            }
        }
        Err(e) => tracing::warn!("{e}"),
    }
    let door = Community::load(app).await?.door(app);
    for p in app.store.profiles().await? {
        if invite_to(door, &p).is_some() {
            if let Err(e) = send_due(app, &p).await {
                tracing::warn!("invitations for {}: {e:#}", p.name);
            }
        }
    }
    Ok(())
}

pub fn uid(event: i64, profile: i64) -> String {
    format!("event-{event}-{profile}@happenings")
}

fn parse_uid(uid: &str) -> Option<(i64, i64)> {
    let (event, profile) = uid
        .strip_prefix("event-")?
        .strip_suffix("@happenings")?
        .split_once('-')?;
    Some((event.parse().ok()?, profile.parse().ok()?))
}

/// Only the address we invited may answer.
pub async fn take_reply(app: &App, uid: &str, from: &str, answer: Answer) -> anyhow::Result<bool> {
    let Some((event, profile)) = parse_uid(uid) else {
        return Ok(false);
    };
    // Invited to one of two that turned out to be the same.
    let event = app.store.merged_into(event).await?.unwrap_or(event);
    let known = app
        .store
        .profiles()
        .await?
        .into_iter()
        .any(|p| p.id == profile && p.settings.invite_to.eq_ignore_ascii_case(from));
    if !known || app.store.event_for(event, profile).await?.is_none() {
        return Ok(false);
    }
    app.store.answer(profile, event, answer, "calendar").await?;
    Ok(true)
}

/// Which mails a person should get now. Separate from sending, so it can be tested.
pub async fn due(app: &App, p: &Profile) -> anyhow::Result<Vec<(EventRow, Method, bool)>> {
    let now = Utc::now();
    let person = Person::load(app, p.clone()).await?;
    let sent = app.store.invitations(p.id).await?;
    let world = present::World::load(app, Some(p.id)).await?;
    let mut out = Vec::new();
    for e in &world.events {
        let answer = person.answer(e.id);
        match sent.get(&e.id) {
            Some(i) if i.sequence < e.sequence && !i.cancelled => {
                let method = if e.cancelled() {
                    Method::Cancel
                } else {
                    Method::Request
                };
                out.push((e.clone(), method, i.suggested));
            }
            None if !e.cancelled()
                && !e.is_run()
                && matches!(answer, Answer::Yes | Answer::Maybe) =>
            {
                out.push((e.clone(), Method::Request, false));
            }
            _ => {}
        }
    }
    if p.settings.suggest {
        let this_week = sent
            .values()
            .filter(|i| i.suggested && now - i.sent_at < Duration::days(7))
            .count() as i64;
        let mut best: Vec<_> = world
            .events
            .iter()
            .filter(|e| !e.cancelled() && !e.is_run() && !sent.contains_key(&e.id))
            .filter(|e| {
                person.answer(e.id) == Answer::Open
                    && !person.hides(e)
                    && person.in_reach(e, world.place(e))
                    && e.start_date > now
                    && e.start_date < now + Duration::days(21)
            })
            .map(|e| (person.score(e, world.place(e)), e))
            .filter(|(s, _)| *s >= MIN_SCORE)
            .collect();
        best.sort_by(|a, b| b.0.total_cmp(&a.0));
        let room = (p.settings.weekly_cap - this_week).max(0) as usize;
        out.extend(
            best.into_iter()
                .take(room)
                .map(|(_, e)| (e.clone(), Method::Request, true)),
        );
    }
    Ok(out)
}

async fn send_due(app: &App, p: &Profile) -> anyhow::Result<()> {
    let Some(mailer) = &app.mailer else {
        return Ok(());
    };
    for (e, method, suggested) in due(app, p).await? {
        let venue = app
            .store
            .venue_for(&e.venue_id, p.id)
            .await?
            .unwrap_or_default();
        let mut item = item(app, &e, &venue);
        item.uid = uid(e.id, p.id);
        mailer.send(&p.settings.invite_to, method, item).await?;
        app.store
            .record_invitation(p.id, e.id, e.sequence, suggested, method == Method::Cancel)
            .await?;
        tracing::info!("{method:?} for {} sent to {}", e.title, p.name);
    }
    Ok(())
}

/// An event as calendars see it.
pub fn item(app: &App, e: &EventRow, v: &Venue) -> Item {
    let tz = app.config.tz;
    let day = |t: chrono::DateTime<Utc>| t.with_timezone(&tz).date_naive();
    let place = [v.name.as_str(), v.address.as_str(), v.city.as_str()];
    let mut description = e.description.clone().unwrap_or_default();
    if let Some(door) = e.door_time {
        description.push_str(&format!(
            "\nEinlass {}",
            door.with_timezone(&tz).format("%H:%M")
        ));
    }
    if let Some(price) = &e.price {
        description.push_str(&format!("\nEintritt {price}"));
    }
    // As the wall and the page of the event say it.
    let last = match e.is_run() {
        true => reminders::last_day(e, tz),
        false => day(e.ends() - Duration::minutes(1)),
    };
    Item {
        uid: format!("event-{}@happenings", e.id),
        sequence: e.sequence,
        title: e.title.clone(),
        start: e.start_date,
        end: e.ends(),
        days: (e.all_day || e.is_run()).then(|| (day(e.start_date), last)),
        location: place
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        description: description.trim().to_owned(),
        url: Some(format!("{}/event/{}", app.config.public_url, e.id)),
        cancelled: e.cancelled(),
        tentative: false,
        extra: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uids_round_trip() {
        assert_eq!(parse_uid(&uid(12, 3)), Some((12, 3)));
        assert_eq!(parse_uid("abc@google.com"), None);
    }
}
