//! Background jobs: read channels that are due, send and receive calendar mail.

use crate::progress::{Claim, Kind, Step};
use crate::reader::{ReadError, Reading};
use crate::{
    agent, backups, demo, doubles, errands, houses, invites, judge, labels, lend, listens, looks,
    musicbrainz, network, plugins, preview, profile, publish, push, recipes, reminders, research,
    scout, series, similar, taste, tour, whereabouts, App,
};
use chrono::{DateTime, Utc};
use happenings_core::houses::House;
use happenings_core::quiet::{Quiet, Why};
use happenings_core::{choice, fit, EventCandidate, SchemaType};
use happenings_store::{Channel, Outcome, RunResult};
use std::collections::HashMap;
use std::time::Duration;

/// What a run changed, for the log and for the person who pressed the button.
#[derive(Debug, Default, Clone)]
pub struct Tally {
    pub found: usize,
    pub new: usize,
    pub changed: usize,
    /// Where the first event says it is, as printed there.
    pub place: Option<String>,
    /// Nothing was kept, because it may not belong here (ADR 0063).
    pub held: bool,
}

pub fn start(app: App) {
    let reading = app.clone();
    tokio::spawn(async move {
        loop {
            match due(&reading, Utc::now()).await {
                Ok(due) => {
                    let mut news = false;
                    for channel in due {
                        // Reading takes minutes. Meanwhile somebody may have read this one.
                        let now = reading.store.channel(channel.id).await;
                        if !matches!(&now, Ok(Some(c)) if *c == channel) {
                            continue;
                        }
                        // Taking turns: what a peer has just read need not be read again.
                        if let Ok(Some(by)) = network::already_read(&reading, &channel).await {
                            tracing::debug!("{}: read by {by}", channel.url);
                            continue;
                        }
                        if let Ok(Ok(t)) = run(&reading, &channel).await {
                            news |= t.new + t.changed > 0;
                        }
                    }
                    match tour::round(&reading).await {
                        Ok(n) => news |= n,
                        Err(e) => tracing::error!("tours: {e:#}"),
                    }
                    if news {
                        if let Err(e) = publish::publish(&reading).await {
                            tracing::error!("index: {e:#}");
                        }
                    }
                }
                Err(e) => tracing::error!("scheduler: {e:#}"),
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
    for _ in 0..app.config.llm_parallel.clamp(1, 16) {
        let researching = app.clone();
        tokio::spawn(async move {
            loop {
                let rest = match research::next(&researching).await {
                    Ok(rest) => rest,
                    Err(e) => {
                        tracing::error!("research: {e:#}");
                        Duration::from_secs(60)
                    }
                };
                tokio::time::sleep(rest).await;
            }
        });
    }
    let comparing = app.clone();
    tokio::spawn(async move {
        loop {
            let rest = match doubles::next(&comparing).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::error!("duplicates: {e:#}");
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let previewing = app.clone();
    tokio::spawn(async move {
        loop {
            let rest = match preview::next(&previewing).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::error!("previews: {e:#}");
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let naming = app.clone();
    tokio::spawn(async move {
        loop {
            let rest = match musicbrainz::next(&naming).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::error!("artists: {e:#}");
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let portraying = app.clone();
    tokio::spawn(async move {
        loop {
            let rest = match profile::next(&portraying).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::error!("profiles: {e:#}");
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let locating = app.clone();
    tokio::spawn(async move {
        loop {
            let rest = match whereabouts::next(&locating).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::error!("addresses: {e:#}");
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let dressing = app.clone();
    tokio::spawn(async move {
        loop {
            let rest = match looks::next(&dressing).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::error!("looks: {e:#}");
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let lettering = app.clone();
    tokio::spawn(async move {
        let mut rest = Duration::from_secs(60);
        loop {
            match houses::letter_all(&lettering).await {
                Ok(0) => break,
                Ok(n) => tracing::warn!("lettering: {n} houses left, trying again"),
                Err(e) => tracing::error!("lettering: {e:#}"),
            }
            tokio::time::sleep(rest).await;
            rest = (rest * 2).min(Duration::from_secs(60 * 60));
        }
    });
    let housing = app.clone();
    tokio::spawn(async move {
        loop {
            let rest = match houses::next(&housing).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::error!("houses: {e:#}");
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let writing = app.clone();
    tokio::spawn(async move {
        let mut away = 0;
        loop {
            let rest = match recipes::next(&writing, &mut away).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::error!("recipes: {e:#}");
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let judging = app.clone();
    tokio::spawn(async move {
        loop {
            let rest = match judge::next(&judging).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::error!("questions: {e:#}");
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let giving = app.clone();
    tokio::spawn(async move {
        loop {
            let rest = match errands::next(&giving).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::error!("errands: {e:#}");
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let homing = app.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = whereabouts::homes(&homing).await {
                tracing::error!("homes: {e:#}");
            }
            tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
        }
    });
    let scouting = app.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = scout::round(&scouting).await {
                tracing::error!("venues around: {e:#}");
            }
            // Cheap unless it is time to ask, and whoever has just said where they live waits.
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
    let saving = app.clone();
    tokio::spawn(async move {
        loop {
            let rest = match backups::next(&saving).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::warn!("copy of the database: {e}");
                    Duration::from_secs(600)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let listening = app.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = listens::round(&listening, Utc::now()).await {
                tracing::error!("listens: {e}");
            }
            tokio::time::sleep(Duration::from_secs(600)).await;
        }
    });
    let comparing = app.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = series::round(&comparing).await {
                tracing::warn!("series: {e}");
            }
            if let Err(e) = similar::round(&comparing, Utc::now()).await {
                tracing::warn!("similar events: {e}");
            }
            tokio::time::sleep(Duration::from_secs(600)).await;
        }
    });
    let tidying = app.clone();
    tokio::spawn(async move {
        loop {
            let now = Utc::now();
            let done = match tidying.store.retire(now, taste::last_words).await {
                Ok(()) => tidying.store.tidy(now).await,
                // Rather keep everything than forget what was not written down.
                e => e,
            };
            if let Err(e) = done {
                tracing::error!("tidy: {e}");
            }
            tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
        }
    });
    let peers = app.clone();
    tokio::spawn(async move {
        network::follow_configured(&peers).await;
        loop {
            let waiting = match network::round(&peers).await {
                Ok(waiting) => waiting,
                Err(e) => {
                    tracing::error!("network: {e:#}");
                    false
                }
            };
            let pause = peers.config.sync_every;
            tokio::time::sleep(if waiting {
                pause.min(Duration::from_secs(60))
            } else {
                pause
            })
            .await;
        }
    });
    let noting = app.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = plugins::round(&noting).await {
                tracing::error!("plugins: {e:#}");
            }
            tokio::time::sleep(Duration::from_secs(120)).await;
        }
    });
    let wishing = app.clone();
    tokio::spawn(async move {
        loop {
            let rest = match plugins::ask_next(&wishing).await {
                Ok(rest) => rest,
                Err(e) => {
                    tracing::error!("questions of plugins: {e:#}");
                    Duration::from_secs(60)
                }
            };
            tokio::time::sleep(rest).await;
        }
    });
    let counting = app.clone();
    tokio::spawn(async move {
        loop {
            let today = Utc::now().with_timezone(&counting.config.tz).date_naive();
            if let Err(e) = counting.store.count_heads(today).await {
                tracing::error!("counting who goes: {e:#}");
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
    let helping = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(helping.config.sync_every.min(Duration::from_secs(600))).await;
            if let Err(e) = lend::round(&helping).await {
                tracing::error!("helping: {e:#}");
            }
        }
    });
    let telling = app.clone();
    tokio::spawn(async move {
        loop {
            {
                // Not while a mail about the same goes out.
                let _one_at_a_time = telling.telling.lock().await;
                if let Err(e) = push::round(&telling, Utc::now()).await {
                    tracing::error!("notifications: {e:#}");
                }
            }
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });
    if app.mailer.is_some() {
        tokio::spawn(async move {
            loop {
                if let Err(e) = invites::run(&app).await {
                    tracing::error!("calendar mail: {e:#}");
                }
                {
                    let _one_at_a_time = app.telling.lock().await;
                    if let Err(e) = reminders::round(&app, Utc::now()).await {
                        tracing::error!("reminders: {e:#}");
                    }
                }
                tokio::time::sleep(Duration::from_secs(300)).await;
            }
        });
    }
}

/// Channels to read now. If only the model was away, the page is not to blame and has its turn
/// again after an hour. If the questions had run out, it has its turn once there are some. Organisers are read again when somebody lives elsewhere now: what was too
/// far away may be near.
pub async fn due(app: &App, now: DateTime<Utc>) -> anyhow::Result<Vec<Channel>> {
    let mut due = app.store.due_channels(now).await?;
    let waited = |c: &Channel| {
        c.last_run
            .is_none_or(|t| now - t >= chrono::Duration::hours(1))
    };
    for c in app.store.channels().await? {
        let error = c.last_error.as_deref().filter(|_| c.last_run.is_some());
        if let Some(again) = agent::due_again(app, error).await? {
            due.retain(|d| d.id != c.id);
            if again && c.enabled && c.is_own() {
                due.push(c);
            }
            continue;
        }
        let outage = c.last_error.as_deref().is_some_and(ReadError::is_outage);
        // Only if the last look was one of ours that went well; others leave no such mark.
        let hash = c.raw_hash.as_deref().filter(|h| h.contains(" for "));
        let moved = match hash {
            Some(h) if c.rules.roams && c.last_success == c.last_run => {
                !h.ends_with(&tour::reach_state(app, &c).await?)
            }
            _ => false,
        };
        if (outage || moved) && c.enabled && c.is_own() && waited(&c) && !due.contains(&c) {
            due.push(c);
        }
    }
    Ok(due)
}

/// Reads one channel, unless somebody is at it already.
pub async fn run(app: &App, channel: &Channel) -> anyhow::Result<Result<Tally, ReadError>> {
    match app.progress.claim(channel.id) {
        Some(claim) => read(app, channel, &claim).await,
        None => Ok(Err(ReadError::Busy)),
    }
}

/// Reads one channel and hands everything it finds to matching.
pub async fn read(
    app: &App,
    channel: &Channel,
    claim: &Claim,
) -> anyhow::Result<Result<Tally, ReadError>> {
    claim.step(Step::Searching);
    if channel.kind != "demo" {
        app.count(Kind::Programme).await;
    }
    let mut silence = Silence::default();
    let (candidates, result) = if channel.kind == "demo" {
        let found = demo::candidates(&channel.venue_id, Utc::now(), app.config.tz);
        let result = RunResult::Read {
            extractor: "demo".into(),
            raw_hash: String::new(),
            feed_url: None,
            pages: None,
        };
        (found, result)
    } else {
        let reach = tour::reach_state(app, channel).await?;
        // A feed found last time saves the way over the web page.
        let known = channel.feed_url.as_deref().unwrap_or(&channel.url);
        let recipe = recipes::used(app, channel.id).await?;
        let mut reading = match &recipe {
            Some(r) => match app.reader.read_with(&channel.url, Some(r)).await {
                // The programme may have moved to another page.
                Err(e) if !matches!(e, ReadError::Nothing) => app.reader.read(known).await,
                reading => reading,
            },
            None => app.reader.read(known).await,
        };
        if reading.is_err() && channel.feed_url.is_some() {
            reading = app.reader.read(&channel.url).await;
        }
        if let (Err(ReadError::Nothing), Some(model)) = (&reading, &app.model()) {
            let houses = app.store.houses(&channel.venue_id).await?;
            let today = Utc::now().with_timezone(&app.config.tz).date_naive();
            // The break is over, says the page itself. It may not have changed a word.
            let resumes = channel.silence().is_some_and(|q| q.is_over(today));
            let memory = agent::Memory {
                houses: houses.into_iter().map(|h| h.name).collect(),
                pages: channel.pages.as_deref(),
                hash: channel
                    .raw_hash
                    .as_deref()
                    .filter(|_| !channel.unsorted && !resumes)
                    .and_then(|h| h.strip_suffix(reach.as_str())),
                rules: Some(&channel.rules),
                claim: Some(claim),
                cause: agent::Cause::programme(&channel.venue_id),
                ..agent::Memory::default()
            };
            let venue = app
                .store
                .venue(&channel.venue_id)
                .await?
                .unwrap_or_default();
            reading = agent::visit(app, model, &channel.url, &venue.name, memory).await;
        }
        if matches!(reading, Err(ReadError::Nothing)) && app.model().is_none() {
            reading = lend::instead(app, channel).await?;
        }
        let same = |r: &Reading| {
            !channel.unsorted
                && channel.raw_hash.as_deref() == Some(&*format!("{}{reach}", r.raw_hash))
        };
        if let Ok(r) = &reading {
            silence = Silence::of(app, channel, r, same(r)).await?;
        }
        // Pages that only said why nothing is on are no programme.
        let programme = channel.pages.is_some() && channel.quiet.is_none();
        match reading {
            // The model has never seen an event here. The page may draw its programme with
            // scripts, so an agent with a browser should look.
            Ok(r)
                if r.extractor == "llm"
                    && r.pages.is_empty()
                    && !programme
                    && silence.quiet.is_none() =>
            {
                let unseen = RunResult::Unseen {
                    message: ReadError::Unseen.to_string(),
                    raw_hash: r.raw_hash,
                };
                app.store.finish_run(channel.id, &unseen).await?;
                return Ok(Err(ReadError::Unseen));
            }
            Ok(mut r) => {
                let unchanged = same(&r);
                r.raw_hash.push_str(&reach);
                r.candidates = wanted(app, channel, r.candidates).await?;
                let result = RunResult::Read {
                    extractor: r.extractor.into(),
                    raw_hash: r.raw_hash,
                    feed_url: r.feed_url,
                    pages: match r.pages.is_empty() {
                        true => channel.pages.clone(),
                        false => Some(r.pages.join("\n")),
                    },
                };
                (if unchanged { Vec::new() } else { r.candidates }, result)
            }
            Err(ReadError::Asked) => {
                let asked = RunResult::Asked(ReadError::Asked.to_string());
                app.store.finish_run(channel.id, &asked).await?;
                return Ok(Err(ReadError::Asked));
            }
            Err(e) => {
                tracing::warn!("{}: {e}", channel.url);
                app.store
                    .finish_run(channel.id, &RunResult::Failed(e.to_string()))
                    .await?;
                return Ok(Err(e));
            }
        }
    };
    let tally = settle(app, channel, candidates, &result).await?;
    if !tally.held {
        silence.keep(app, channel).await?;
    }
    // Only a model helps out where a recipe was enough before.
    if matches!(&result, RunResult::Read { extractor, .. } if extractor == "llm") {
        app.store.recipe_broke(channel.id).await?;
    }
    Ok(Ok(tally))
}

/// Nothing is on, for a reason the website gives, or for none.
#[derive(Default)]
struct Silence {
    quiet: Option<Quiet>,
    /// So many upcoming events were known, and now there is not one.
    gone: usize,
}

/// One event may be put off. More of them do not vanish without a word.
const MISSED: usize = 2;

impl Silence {
    async fn of(app: &App, c: &Channel, r: &Reading, same: bool) -> anyhow::Result<Silence> {
        let now = Utc::now();
        if same {
            return Ok(Silence {
                quiet: c.silence(),
                gone: c.gone as usize,
            });
        }
        let ahead = |e: &EventCandidate| e.end_date.unwrap_or(e.start_date) >= now;
        if r.candidates.iter().any(ahead) {
            return Ok(Silence::default());
        }
        // Events of an organiser on the road are kept with the places they are at.
        let known = match c.rules.roams {
            true => 0,
            false => app.store.told_by(c.id, now).await?.len(),
        };
        let paused = r.quiet.as_ref().is_some_and(|q| q.why == Why::Pause);
        if known >= MISSED && !paused {
            return Ok(Silence {
                quiet: None,
                gone: known,
            });
        }
        // Once the last of them is over, the page still owes us a word.
        Ok(Silence {
            gone: if r.quiet.is_none() {
                c.gone as usize
            } else {
                0
            },
            quiet: r.quiet.clone(),
        })
    }

    async fn keep(&self, app: &App, c: &Channel) -> anyhow::Result<()> {
        if let Some(q) = &self.quiet {
            app.store.fell_quiet(c.id, q).await?;
        }
        if self.gone > 0 {
            let message = labels::gone(self.gone);
            app.store
                .went_missing(c.id, self.gone as i64, &message)
                .await?;
        }
        Ok(())
    }
}

/// What of it people want to have from this source.
pub async fn wanted(
    app: &App,
    channel: &Channel,
    mut found: Vec<EventCandidate>,
) -> anyhow::Result<Vec<EventCandidate>> {
    if !channel.rules.exhibitions {
        found.retain(|c| channel.rules.fit(c));
        return Ok(found);
    }
    // Somebody goes to a tour we would not take in any more. If it moves, they should know.
    let known = app.store.told_by(channel.id, Utc::now()).await?;
    let named = |c: &EventCandidate| c.url.clone().unwrap_or_else(|| c.title.clone());
    let mut names: HashMap<String, usize> = HashMap::new();
    for c in &found {
        *names.entry(named(c)).or_default() += 1;
    }
    let told = |c: &EventCandidate| {
        // A link or a title that all tours of a kind share does not say which of them it is.
        let alone = names.get(&named(c)) == Some(&1);
        known.iter().any(|k| {
            let same = c.source_uid.is_some() && c.source_uid == k.source_uid;
            let near = (c.start_date - k.start_date).abs() < chrono::Duration::hours(26);
            same || alone && near && named(c) == named(k)
        })
    };
    found.retain_mut(|c| {
        let fits = channel.rules.fit(c);
        if fits {
            // Its title may have made us guess something else.
            c.schema_type = SchemaType::ExhibitionEvent;
        }
        fits || told(c)
    });
    Ok(found)
}

/// Where a venue is, by its events. A calendar writes name and address. Elsewhere it may be one of
/// many rooms, so that counts only if all say the same.
fn place(candidates: &[EventCandidate], result: &RunResult) -> Option<String> {
    let mut all = candidates.iter().filter_map(|c| c.venue_name.as_ref());
    let first = all.next()?;
    let calendar = matches!(result, RunResult::Read { extractor, .. } if extractor == "ical");
    (calendar || all.all(|p| p == first)).then(|| first.clone())
}

/// The first reading of a link shows whether it is what somebody took it for. Later ones are not
/// asked: a festival in other places is no reason to stop. Nor are recipes, which somebody checked.
async fn doubt(
    app: &App,
    channel: &Channel,
    houses: &[House],
    candidates: &[EventCandidate],
    result: &RunResult,
) -> anyhow::Result<Option<String>> {
    let checked = matches!(result, RunResult::Read { extractor, .. } if extractor == "recipe");
    let first = channel.kind == "web" && channel.last_success.is_none();
    if !first || channel.trusted || channel.rules.roams || !houses.is_empty() || checked {
        return Ok(None);
    }
    let others = app.store.venues().await?.into_iter();
    let others = others.filter(|v| v.id != channel.venue_id);
    let known = others.map(|v| choice::plain(&v.name)).collect();
    Ok(fit::many_places(candidates, &known).map(|places| labels::many_places(&places)))
}

/// Hands what was found to matching, whoever found it.
pub async fn settle(
    app: &App,
    channel: &Channel,
    candidates: Vec<EventCandidate>,
    result: &RunResult,
) -> anyhow::Result<Tally> {
    let mut tally = Tally {
        found: candidates.len(),
        place: place(&candidates, result),
        ..Tally::default()
    };
    // Reading may take minutes with a model at home; only matching has to be alone.
    // The houses this website speaks for. An organiser on the road has none.
    let houses = match channel.rules.roams {
        true => Vec::new(),
        false => app.store.houses(&channel.venue_id).await?,
    };
    if let Some(doubt) = doubt(app, channel, &houses, &candidates, result).await? {
        tracing::info!("{}: {doubt}", channel.url);
        let held = RunResult::Doubtful(doubt);
        app.store.finish_run(channel.id, &held).await?;
        tally.held = true;
        // The first of many places is not where this one is.
        tally.place = None;
        return Ok(tally);
    }
    let mut placed = Vec::new();
    for c in candidates {
        placed.push(match channel.rules.roams {
            true => tour::settle(app, channel, c).await?,
            false => Some((channel.id, channel.venue_id.clone(), c)),
        });
    }
    let _one_at_a_time = app.reading.lock().await;
    // Somebody took the link away while it was read.
    let now = app.store.channel(channel.id).await?;
    if now.is_none_or(|c| !c.is_own()) {
        return Ok(tally);
    }
    let since = Utc::now();
    for (id, venue, c) in placed.iter().flatten() {
        let outcome = match houses.is_empty() {
            true => app.store.observe(*id, venue, c).await?,
            false => {
                let at = houses::said(c, &houses);
                app.store.observe_in(*id, venue, &at, c).await?
            }
        };
        match outcome {
            Outcome::New => tally.new += 1,
            Outcome::Changed => tally.changed += 1,
            Outcome::Merged | Outcome::Seen => {}
        }
    }
    // The first good reading since it became an organiser on the road, or a house. What has a new
    // place is there now, so what is left at the old ones can go. Nothing found proves nothing.
    // Rules changed while it was read wait for the next one.
    let now = app.store.channel(channel.id).await?;
    if tally.found > 0 && now.is_some_and(|c| c.unsorted && c.rules == channel.rules) {
        app.store.sort_out(channel, Some(since)).await?;
        app.store.sorted(channel.id).await?;
    }
    // Last, so that a failure half-way is read again next time.
    app.store.finish_run(channel.id, result).await?;
    tracing::info!(
        "{}: {} found, {} new, {} changed",
        channel.url,
        tally.found,
        tally.new,
        tally.changed
    );
    Ok(tally)
}
