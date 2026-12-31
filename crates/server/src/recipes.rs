//! Asks the model for a recipe where it reads a page well, so that it is not needed for that
//! page any more (ADR 0041).
//!
//! A proposal has to find in a test run what the model had found. If nothing is missing it is
//! used from then on, otherwise the model goes on reading (ADR 0065).

use crate::agent::{self, Model};
use crate::progress::Kind;
use crate::reader::{ReadError, Reader};
use crate::{judge, labels, App};
use chrono::{DateTime, Duration, Utc};
use happenings_core::{matching, EventCandidate};
use happenings_extract_recipe::{draft, Recipe};
use happenings_store::{Channel, ChannelRecipe};
use std::time::Duration as Wait;
use url::Url;

const IDLE: Wait = Wait::from_secs(60);
/// The model is away, or its questions for today are used up. Every time in a row doubles it, so
/// that a page the model chokes on does not eat up the day.
const AWAY: Wait = Wait::from_secs(1800);
const DOUBLINGS: u32 = 4;
/// Questions for one page: a first answer and a better one.
const TRIES: usize = 2;
/// A recipe looks different from this, so the page is not built for one.
const NOT_ONE_BY_ONE: &str = "Die Events stehen auf der Seite nicht einzeln genug.";

/// The recipe that was taken over for this source.
pub async fn used(app: &App, channel: i64) -> anyhow::Result<Option<Recipe>> {
    let text = app.store.recipe(channel).await?.and_then(|r| r.used);
    Ok(text.and_then(|t| {
        Recipe::parse(&t)
            .map_err(|e| tracing::warn!("recipe of channel {channel}: {e}"))
            .ok()
    }))
}

/// Proposes a recipe for the next source without one. Returns how long to rest. `away`: how often
/// in a row the model did not help.
pub async fn next(app: &App, away: &mut u32) -> anyhow::Result<Wait> {
    let Some(model) = app.model() else {
        return Ok(IDLE);
    };
    // From before nobody had to be asked, or when there was no model.
    for r in app.store.open_recipes().await? {
        let said = app.store.verdict(judge::RECIPE, r.channel_id, 0).await?;
        if said.is_none() {
            settle(app, r).await?;
        }
    }
    let Some(channel) = app.store.without_recipe(Utc::now()).await? else {
        return Ok(IDLE);
    };
    let mut known = app.store.told_by(channel.id, Utc::now()).await?;
    known.retain(|c| channel.rules.fit(c));
    let old = app.store.recipe(channel.id).await?;
    let mut row = ChannelRecipe {
        channel_id: channel.id,
        used: old.as_ref().and_then(|r| r.used.clone()),
        state: "failed".into(),
        model: model.name.clone(),
        ..ChannelRecipe::default()
    };
    let venue = app.store.venue(&channel.venue_id).await?;
    let venue = venue.unwrap_or_default();
    let page = format!("/ort/{}", venue.id);
    let _at_work = app.bench.begin(Kind::Recipe, &venue.name, page);
    app.count(Kind::Recipe).await;
    let answer = propose(app, &model, &channel, &known).await;
    match answer {
        Ok(p) => {
            row.state = "open".into();
            row.proposal = Some(p.text);
            row.events = serde_json::to_string(&p.found)?;
            row.missing = serde_json::to_string(&p.missing)?;
        }
        // Not the fault of the page: its turn comes again.
        Err(Failure::Read(ReadError::Model(_) | ReadError::Away(_) | ReadError::Budget(_))) => {
            let rest = AWAY * 2u32.pow((*away).min(DOUBLINGS));
            *away += 1;
            return Ok(rest);
        }
        Err(Failure::Read(e)) => row.note = format!("{e}."),
        Err(Failure::Useless(why)) => row.note = why,
    }
    *away = 0;
    // Somebody may have changed the source meanwhile, removed it or decided something.
    let now = app.store.channel(channel.id).await?;
    let same = now.is_some_and(|c| c.rules == channel.rules);
    if same && app.store.recipe(channel.id).await? == old {
        tracing::info!("{}: recipe {}", channel.url, row.state);
        match row.state == "open" {
            true => settle(app, row).await?,
            false => app.store.save_recipe(&row).await?,
        }
    }
    Ok(Wait::from_secs(1))
}

/// Uses a proposal that misses nothing. Any other stays where a person can look at it, and the
/// model goes on reading.
async fn settle(app: &App, row: ChannelRecipe) -> anyhow::Result<()> {
    let (found, lost) = (row.found().len(), row.lost());
    let mut v = judge::blank(judge::RECIPE, row.channel_id, &row.model);
    v.before = row.used.clone().unwrap_or_default();
    let new = match lost.is_empty() {
        true => {
            v.answer = "Ab jetzt ohne Sprachmodell".into();
            let found = labels::count(found, "Event", "Events");
            v.reason = format!("Der Probelauf hat {found} gefunden, keins fehlte.");
            ChannelRecipe {
                channel_id: row.channel_id,
                used: row.proposal,
                model: row.model,
                ..ChannelRecipe::default()
            }
        }
        false => {
            v.answer = "Weiter mit Sprachmodell".into();
            v.reason = format!("Im Probelauf fehlte: {}.", lost.join("; "));
            row
        }
    };
    app.store.save_recipe(&new).await?;
    Ok(app.store.save_verdict(&v).await?)
}

enum Failure {
    Read(ReadError),
    /// In words for a person.
    Useless(String),
}

impl From<ReadError> for Failure {
    fn from(e: ReadError) -> Self {
        Failure::Read(e)
    }
}

struct Proposal {
    text: String,
    found: Vec<EventCandidate>,
    missing: Vec<String>,
}

async fn propose(
    app: &App,
    model: &Model,
    channel: &Channel,
    known: &[EventCandidate],
) -> Result<Proposal, Failure> {
    let pages = channel.pages.as_deref().unwrap_or_default();
    let page = pages.lines().next().and_then(|p| Url::parse(p).ok());
    let page = page.ok_or(ReadError::Address)?;
    let (page, html) = app.reader.allowed_page(page).await?;
    let sample = draft::sample(&page, &html, known, model.window)
        .ok_or_else(|| Failure::Useless(NOT_ONE_BY_ONE.into()))?;
    let today = Utc::now().with_timezone(&app.config.tz).date_naive();
    let id = format!("quelle-{}", channel.id);
    let mut before: Option<(String, String)> = None;
    for _ in 0..TRIES {
        let last = before.as_ref().map(|(a, w)| (a.as_str(), w.as_str()));
        let question = draft::question(&page, &sample, last);
        let reply = agent::ask_json(
            app,
            model,
            agent::Cause::recipe(&channel.venue_id),
            draft::system(),
            draft::schema(),
            &question,
        );
        let reply = reply.await?;
        let why = match draft::recipe(&reply, &id, &page, today) {
            Ok((text, recipe)) => {
                let mut found = app.reader.try_recipe(&recipe, &page, &html);
                found.retain(|c| channel.rules.fit(c));
                match judge(app, &found, known) {
                    Ok(missing) => {
                        return Ok(Proposal {
                            text,
                            found,
                            missing,
                        })
                    }
                    Err(why) => why,
                }
            }
            Err(why) => why,
        };
        tracing::debug!("{}: {why}", channel.url);
        before = Some((reply, why));
    }
    Err(Failure::Useless(
        "Das Sprachmodell hat keins gefunden, das genug Events liest.".into(),
    ))
}

/// What it does not find of what is known, or, in words for the model, why it is no good.
fn judge(
    app: &App,
    found: &[EventCandidate],
    known: &[EventCandidate],
) -> Result<Vec<String>, String> {
    let when = |c: &EventCandidate| moment(app, c.start_date, c.all_day);
    let same = |f: &EventCandidate, k: &EventCandidate| {
        let day = matching::same_day((f.start_date, f.all_day), (k.start_date, k.all_day));
        let link = f.url.is_some() && f.url == k.url;
        day && (link || matching::similarity(&f.title, &k.title) >= 0.55)
    };
    let mut missing = Vec::new();
    for k in known {
        let there = found.iter().find(|f| same(f, k));
        let wrong = match there {
            None => String::new(),
            // The hour got lost, or is another one.
            Some(f) if !k.all_day && f.start_date != k.start_date => {
                format!(", im Rezept {}", when(f))
            }
            Some(_) => continue,
        };
        missing.push(format!("{}, {}{wrong}", k.title, when(k)));
    }
    // A model misreads, too, and a list may begin with some that are special.
    if found.len() < 2 || missing.len() * 3 > known.len() {
        let few: Vec<&str> = missing.iter().take(5).map(String::as_str).collect();
        return Err(format!(
            "it finds {} upcoming events, but these are missing or have another time: {}",
            found.len(),
            few.join("; ")
        ));
    }
    Ok(missing)
}

/// "Fr 8.1. 20:00"
pub fn moment(app: &App, at: DateTime<Utc>, all_day: bool) -> String {
    let day = labels::date(at, app.config.tz);
    match all_day {
        true => day,
        false => format!("{day} {}", labels::time(at, app.config.tz)),
    }
}

impl Reader {
    /// What a recipe finds on a page that is open already, as if it were read with it.
    fn try_recipe(&self, recipe: &Recipe, page: &Url, html: &str) -> Vec<EventCandidate> {
        let now = Utc::now();
        let mut found = self.run_recipe(recipe, page, html);
        found.retain(|c| {
            let end = c.end_date.unwrap_or(c.start_date + Duration::hours(24));
            end >= now && c.start_date < now + Duration::days(400)
        });
        found.sort_by_key(|c| c.start_date);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use happenings_store::Store;

    #[tokio::test]
    async fn a_run_may_miss_a_third_and_says_what() {
        let store = Store::in_memory().await.unwrap();
        let app = App::new(Config::for_tests(), store).unwrap();
        let day = (Utc::now() + Duration::days(3)).date_naive();
        let start = day.and_hms_opt(12, 0, 0).unwrap().and_utc();
        let night =
            |n: i64| EventCandidate::new(format!("Abend {n}{n}{n}"), start + Duration::days(n));
        let known = [night(1), night(2), night(3)];
        assert_eq!(judge(&app, &known, &known), Ok(vec![]));

        let two = judge(&app, &known[..2], &known).unwrap();
        assert!(two.len() == 1 && two[0].starts_with("Abend 333"), "{two:?}");
        assert!(judge(&app, &known[..1], &known).is_err());

        // The right day at the wrong hour is named, too.
        let mut late = known.clone();
        late[0].start_date += Duration::minutes(1);
        let one = judge(&app, &late, &known).unwrap();
        assert!(one.len() == 1 && one[0].contains("im Rezept"), "{one:?}");
        late[1].start_date += Duration::minutes(1);
        assert!(judge(&app, &late, &known).is_err());
    }
}
