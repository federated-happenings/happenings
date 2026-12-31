//! Questions the model answers in the place of a person (ADR 0065): who is that artist, in which
//! house is an event, does a link fit? What it decides needs a proof, is written down with a
//! reason, and can be undone on the page *Jobs*. Pairs are compared in `doubles.rs`, recipes
//! tried out in `recipes.rs`.

use crate::agent::{Cause, Model, Share};
use crate::progress::Kind;
use crate::reader::{ReadError, PAUSE};
use crate::{agent, doubles, App};
use chrono::{Duration, Utc};
use happenings_core::houses::{self, House, Where};
use happenings_core::web_url;
use happenings_extract_llm::verdict::{self as llm, Candidate, Fit};
use happenings_extract_llm::Page;
use happenings_store::{ArtistProfile, Channel, EventRow, Match, Told, Verdict, PERSON};
use std::collections::HashMap;
use std::time::Duration as Wait;
use url::Url;

const IDLE: Wait = Wait::from_secs(15);
const OUTAGE: Wait = Wait::from_secs(300);
/// Useless answers, or a page that is not there, before we stop trying.
const TRIES: i64 = 3;
const LATER_HOURS: i64 = 6;
/// Nobody else is looked for so soon.
const AGAIN_DAYS: i64 = 60;
/// Characters of a page or of what an event says.
const TEXT: usize = 8000;
const ABOUT: usize = 700;

pub const DOUBLE: &str = "double";
pub const HOUSE: &str = "house";
pub const ARTIST: &str = "artist";
pub const PROFILE: &str = "profile";
pub const RECIPE: &str = "recipe";
pub const LINK: &str = "link";

/// What the model says about a link, as the form on *Jobs* sends it.
pub const WRONG: &str = "weg";
pub const ROAD: &str = "unterwegs";
pub const HERE: &str = "ort";

pub fn blank(kind: &str, about: i64, model: &str) -> Verdict {
    let now = Utc::now();
    Verdict {
        kind: kind.into(),
        about,
        state: "done".into(),
        model: model.into(),
        next_at: now,
        changed_at: now,
        ..Verdict::default()
    }
}

/// Has the model said what it can, or does a person want to? Otherwise it is still its turn.
pub fn is_up_to_people(v: Option<&Verdict>) -> bool {
    v.is_some_and(|v| matches!(v.state.as_str(), "unsure" | "undone"))
}

/// A question the model has not answered yet.
enum Question {
    Link(Channel),
    House(Box<EventRow>, String),
    Artist(Match),
    Profile(ArtistProfile),
}

impl Question {
    fn key(&self) -> (&'static str, i64) {
        match self {
            Question::Link(c) => (LINK, c.id),
            Question::House(e, _) => (HOUSE, e.id),
            Question::Artist(m) => (ARTIST, m.artist_id),
            Question::Profile(p) => (PROFILE, p.artist_id),
        }
    }
}

/// May the model be asked about this? `news`: since when the question is there.
async fn is_due(
    app: &App,
    kind: &str,
    about: i64,
    news: Option<chrono::DateTime<Utc>>,
) -> anyhow::Result<bool> {
    Ok(match app.store.verdict(kind, about, 0).await? {
        None => true,
        Some(v) if v.state == "waiting" => v.next_at <= Utc::now(),
        // Answered before, and then the question came up anew.
        Some(v) => matches!(&*v.state, "done" | "unsure") && news.is_some_and(|t| t > v.changed_at),
    })
}

async fn question(app: &App) -> anyhow::Result<Option<Question>> {
    // Nothing of these is on the wall yet.
    for c in app.store.channels().await? {
        if c.doubt.is_some() && c.is_own() && is_due(app, LINK, c.id, None).await? {
            return Ok(Some(Question::Link(c)));
        }
    }
    for (id, venue) in app.store.house_questions(Utc::now()).await? {
        if is_due(app, HOUSE, id, None).await? {
            if let Some(e) = app.store.event(id).await? {
                return Ok(Some(Question::House(Box::new(e), venue)));
            }
        }
    }
    for (_, m) in app.store.matches().await? {
        let open = m.state == "open";
        if open && is_due(app, ARTIST, m.artist_id, Some(m.changed_at)).await? {
            return Ok(Some(Question::Artist(m)));
        }
    }
    for (id, _, _) in app.store.open_profiles().await? {
        let Some(p) = app.store.artist_profile(id).await? else {
            continue;
        };
        if is_due(app, PROFILE, id, Some(p.changed_at)).await? {
            return Ok(Some(Question::Profile(p)));
        }
    }
    Ok(None)
}

enum Trouble {
    /// The model is away or has no time. The question waits.
    Model(ReadError),
    /// Nothing usable came of it, in words for a person.
    Useless(&'static str),
    Internal(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Trouble {
    fn from(e: E) -> Self {
        Trouble::Internal(e.into())
    }
}

const NONSENSE: Trouble = Trouble::Useless("Das Sprachmodell hat nichts Brauchbares geantwortet.");

/// Answers the next question, if there is one. Returns how long to rest.
pub async fn next(app: &App) -> anyhow::Result<Wait> {
    place(app).await?;
    let Some(model) = app.model() else {
        return Ok(IDLE);
    };
    if agent::used_up(app, &model, Share::Details).await?.is_some() {
        return Ok(IDLE);
    }
    let Some(q) = question(app).await? else {
        return Ok(IDLE);
    };
    let (kind, about) = q.key();
    let end = match &q {
        Question::Link(c) => link(app, &model, c).await,
        Question::House(e, venue) => house(app, &model, e, venue).await,
        Question::Artist(m) => artist(app, &model, m).await,
        Question::Profile(p) => profile(app, &model, p).await,
    };
    match end {
        Ok(()) => Ok(PAUSE),
        Err(Trouble::Internal(e)) => Err(e),
        Err(Trouble::Model(e)) => {
            tracing::info!("{kind} {about}: {e}");
            Ok(OUTAGE)
        }
        Err(Trouble::Useless(why)) => {
            let old = app.store.verdict(kind, about, 0).await?;
            // Tries of a question that was decided long ago do not count.
            let old = old.filter(|v| v.state == "waiting");
            let mut v = blank(kind, about, &model.name);
            v.tries = old.map_or(0, |v| v.tries) + 1;
            v.reason = why.into();
            v.state = "waiting".into();
            v.next_at = Utc::now() + Duration::hours(LATER_HOURS);
            if v.tries < TRIES {
                app.store.save_verdict(&v).await?;
                return Ok(PAUSE);
            }
            match &q {
                // Without proof a profile stays empty.
                Question::Artist(m) => nobody(app, m, v).await?,
                Question::Profile(p) => not_them(app, p, v).await?,
                Question::Link(_) | Question::House(..) => {
                    v.state = "unsure".into();
                    app.store.save_verdict(&v).await?;
                }
            }
            Ok(PAUSE)
        }
    }
}

async fn ask(
    app: &App,
    model: &Model,
    system: &str,
    schema: serde_json::Value,
    question: &str,
) -> Result<String, Trouble> {
    let reply = agent::ask_json(app, model, Cause::judge(), system, schema, question);
    reply.await.map_err(|e| match e {
        // It is there, but chokes on this one. The others must not wait for it.
        ReadError::Model(_) => NONSENSE,
        e => Trouble::Model(e),
    })
}

fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

async fn link(app: &App, model: &Model, c: &Channel) -> Result<(), Trouble> {
    let venue = app.store.venue(&c.venue_id).await?.unwrap_or_default();
    let page = format!("/ort/{}", venue.id);
    let _at_work = app.bench.begin(Kind::Question, &venue.name, page);
    // The doubt itself says a lot, so it works without the page, too.
    let text = match Url::parse(&c.url).ok() {
        Some(url) => match app.reader.allowed_page(url).await {
            Ok((url, html)) => Page::of(url, &html).body,
            Err(_) => String::new(),
        },
        None => String::new(),
    };
    let doubt = c.doubt.as_deref().unwrap_or_default();
    let text = cut(&text, TEXT.min(model.window));
    let question = llm::fit_question(&venue.name, &c.url, doubt, &text);
    let reply = ask(app, model, llm::fit_system(), llm::fit_schema(), &question).await?;
    app.count(Kind::Question).await;
    let (fit, reason) = llm::fit_answer(&reply).ok_or(NONSENSE)?;
    let answer = match fit {
        Some(Fit::Wrong) => WRONG,
        Some(Fit::Road) => ROAD,
        Some(Fit::Here) => HERE,
        None => "",
    };
    // Only a proposal: a wrong link brings the events of a whole city.
    let v = Verdict {
        state: "unsure".into(),
        answer: answer.into(),
        reason,
        ..blank(LINK, c.id, &model.name)
    };
    // Somebody may have decided meanwhile.
    let now = app.store.channel(c.id).await?;
    if now.is_some_and(|now| now.doubt == c.doubt) {
        app.store.save_verdict(&v).await?;
    }
    Ok(())
}

/// Puts events in their house where no model is needed: the title names it, or it is known for
/// another event with the same page (ADR 0069). What a person took back stays open.
async fn place(app: &App) -> anyhow::Result<()> {
    let open = app.store.unplaced(Utc::now()).await?;
    if open.is_empty() {
        return Ok(());
    }
    let _one_at_a_time = app.reading.lock().await;
    let channels = app.store.channels().await?;
    let mut families = HashMap::new();
    for e in open {
        if !families.contains_key(&e.venue) {
            let all = app.store.houses(&e.venue).await?;
            let placed = app.store.housed(&e.venue).await?;
            families.insert(e.venue.clone(), (all, placed));
        }
        let (all, placed) = &families[&e.venue];
        let mut found = houses::in_title(&e.title, all);
        let (mut quote, mut reason) = (e.title.clone(), "Das Haus steht im Titel.");
        // A programme or start page is the page of many events.
        let own = Url::parse(&e.url).is_ok_and(|u| u.path() != "/" || u.query().is_some())
            && !channels.iter().any(|c| c.url == e.url);
        if found == Where::Unknown && own {
            let there: Vec<_> = placed.iter().filter(|p| p.url == e.url).collect();
            found = houses::agreed(&there.iter().map(|p| p.at()).collect::<Vec<_>>());
            quote = there.first().map_or(String::new(), |p| p.title.clone());
            reason = "Ein anderer Termin mit derselben Eventseite ist auch dort.";
        }
        if found == Where::Unknown {
            continue;
        }
        app.store.put_in(e.id, &e.venue, &found, false).await?;
        let v = Verdict {
            answer: sign(&found, all),
            quote,
            reason: reason.into(),
            ..blank(HOUSE, e.id, "")
        };
        app.store.save_verdict(&v).await?;
    }
    Ok(())
}

/// What a person calls it.
fn sign(at: &Where, all: &[House]) -> String {
    match at {
        Where::In(id) => all
            .iter()
            .find(|h| h.id == *id)
            .map_or(String::new(), |h| h.name.clone()),
        Where::Several(names) => names.clone(),
        Where::Unknown => String::new(),
    }
}

async fn house(app: &App, model: &Model, e: &EventRow, venue: &str) -> Result<(), Trouble> {
    let page = format!("/event/{}", e.id);
    let _at_work = app.bench.begin(Kind::Question, &e.title, page);
    let all = app.store.houses(venue).await?;
    let own = e.description.as_deref().unwrap_or_default();
    let mut text = format!("{}\n{own}", e.title);
    let url = e.url.as_deref().and_then(web_url);
    if let Some(url) = url.and_then(|u| Url::parse(&u).ok()) {
        match app.reader.allowed_page(url).await {
            // The start page speaks of something else.
            Ok((url, _)) if url.path() == "/" => {}
            Ok((url, html)) => {
                text.push('\n');
                text.push_str(&Page::of(url, &html).body);
            }
            Err(ReadError::Status(429 | 500..) | ReadError::Unreachable(_)) => {
                return Err(Trouble::Useless("Die Eventseite war nicht erreichbar."));
            }
            Err(e) => tracing::debug!("house: {e}"),
        }
    }
    let text = cut(&text, TEXT.min(model.window));
    let mut v = Verdict {
        state: "unsure".into(),
        ..blank(HOUSE, e.id, &model.name)
    };
    let mut found = Where::Unknown;
    if houses::printed(&text, &all) == Where::Unknown {
        // Nothing to quote, so nothing to ask.
        v.reason = "Auf der Eventseite steht keins der Häuser.".into();
    } else {
        let question = llm::house_question(&e.title, &all, &text);
        let reply = ask(
            app,
            model,
            llm::house_system(),
            llm::house_schema(),
            &question,
        )
        .await?;
        app.count(Kind::Question).await;
        let answer = llm::house_answer(&reply, &all, &text).ok_or(NONSENSE)?;
        (found, v.quote, v.reason) = answer;
    }
    v.answer = sign(&found, &all);
    let _one_at_a_time = app.reading.lock().await;
    let open = app.store.house_questions(Utc::now()).await?;
    if !open.iter().any(|(id, _)| *id == e.id) {
        return Ok(());
    }
    if found != Where::Unknown {
        app.store.put_in(e.id, venue, &found, false).await?;
        v.state = "done".into();
    }
    app.store.save_verdict(&v).await?;
    Ok(())
}

/// What is known here about an artist, as text.
pub fn events(told: &[Told]) -> String {
    let one = |t: &Told| {
        let place = format!("{}, {}", t.venue, t.city);
        let genres = t.genres.lines().collect::<Vec<_>>().join(", ");
        let (own, page) = (cut(&t.description, ABOUT), cut(&t.page, ABOUT));
        let others = match t.others.is_empty() {
            true => String::new(),
            false => format!("With {}", t.others),
        };
        let lines = [
            &t.title,
            &t.schema_type,
            &place,
            &genres,
            &others,
            &own,
            &page,
        ];
        let lines: Vec<&str> = lines.into_iter().map(|l| l.trim()).collect();
        let lines = lines.into_iter().filter(|l| !l.is_empty());
        lines.collect::<Vec<_>>().join("\n")
    };
    told.iter().map(one).collect::<Vec<_>>().join("\n\n")
}

async fn who(
    app: &App,
    model: &Model,
    artist: i64,
    entries: &[Candidate],
) -> Result<llm::Who, Trouble> {
    let name = app.store.artist(artist).await?.unwrap_or_default().name;
    let page = format!("/kuenstler/{artist}");
    let _at_work = app.bench.begin(Kind::Question, &name, page);
    let events = events(&app.store.told_of(artist).await?);
    let question = llm::who_question(&name, &events, entries);
    let reply = ask(app, model, llm::who_system(), llm::who_schema(), &question).await?;
    app.count(Kind::Question).await;
    llm::who_answer(&reply, &name, &events, entries).ok_or(NONSENSE)
}

pub fn proof((here, there): &(String, String)) -> String {
    format!("„{here}“ und „{there}“")
}

async fn artist(app: &App, model: &Model, m: &Match) -> Result<(), Trouble> {
    let choices = m.choices();
    let entry = |c: &happenings_store::Namesake| Candidate {
        name: c.name.clone(),
        about: c.about.clone(),
    };
    let entries: Vec<Candidate> = choices.iter().map(entry).collect();
    let said = who(app, model, m.artist_id, &entries).await?;
    let now = app.store.artist_match(m.artist_id).await?;
    if !now.is_some_and(|now| now.state == "open" && now.changed_at == m.changed_at) {
        return Ok(());
    }
    let mut v = blank(ARTIST, m.artist_id, &model.name);
    v.reason = said.reason;
    let Some(chosen) = said.pick.or(said.guess).and_then(|n| choices.get(n)) else {
        nobody(app, m, v).await?;
        return Ok(());
    };
    v.answer = match chosen.about.is_empty() {
        true => chosen.name.clone(),
        false => chosen.about.clone(),
    };
    v.quote = proof(&said.quotes);
    if said.pick.is_none() {
        v.state = "unsure".into();
        app.store.save_verdict(&v).await?;
        return Ok(());
    }
    v.before = serde_json::to_string(m)?;
    // The entry is fetched in the background, as if a person had chosen it.
    app.store
        .save_match(&Match {
            artist_id: m.artist_id,
            state: "waiting".into(),
            mbid: Some(chosen.mbid.clone()),
            how: "model".into(),
            next_at: Utc::now(),
            changed_at: Utc::now(),
            ..Match::default()
        })
        .await?;
    v.changed_at = Utc::now();
    app.store.save_verdict(&v).await?;
    Ok(())
}

/// No entry is proven: the artist has none.
async fn nobody(app: &App, m: &Match, mut v: Verdict) -> anyhow::Result<()> {
    v.state = "done".into();
    v.before = serde_json::to_string(m)?;
    app.store
        .save_match(&Match {
            state: "none".into(),
            how: "model".into(),
            options: String::new(),
            changed_at: Utc::now(),
            ..m.clone()
        })
        .await?;
    v.changed_at = Utc::now();
    Ok(app.store.save_verdict(&v).await?)
}

async fn profile(app: &App, model: &Model, p: &ArtistProfile) -> Result<(), Trouble> {
    let entry = Candidate {
        name: String::new(),
        about: [&*p.what, &p.about, &p.fields, &p.sources].join("\n"),
    };
    let said = who(app, model, p.artist_id, &[entry]).await?;
    if app.store.artist_profile(p.artist_id).await?.as_ref() != Some(p) {
        return Ok(());
    }
    let mut v = blank(PROFILE, p.artist_id, &model.name);
    v.reason = said.reason;
    if said.pick.or(said.guess).is_none() {
        not_them(app, p, v).await?;
        return Ok(());
    }
    v.answer = match p.what.is_empty() {
        true => "Text aus dem Netz".into(),
        false => p.what.clone(),
    };
    v.quote = proof(&said.quotes);
    if said.pick.is_none() {
        v.state = "unsure".into();
        app.store.save_verdict(&v).await?;
        return Ok(());
    }
    v.before = serde_json::to_string(p)?;
    app.store
        .save_profile(&ArtistProfile {
            state: "done".into(),
            how: "model".into(),
            next_at: crate::profile::again(Utc::now()),
            changed_at: Utc::now(),
            ..p.clone()
        })
        .await?;
    v.changed_at = Utc::now();
    app.store.save_verdict(&v).await?;
    Ok(())
}

async fn not_them(app: &App, p: &ArtistProfile, mut v: Verdict) -> anyhow::Result<()> {
    v.state = "done".into();
    v.before = serde_json::to_string(p)?;
    let now = Utc::now();
    app.store
        .save_profile(&ArtistProfile {
            artist_id: p.artist_id,
            state: "none".into(),
            how: "model".into(),
            refused: p.refused.clone(),
            next_at: now + Duration::days(AGAIN_DAYS),
            changed_at: now,
            ..ArtistProfile::default()
        })
        .await?;
    v.changed_at = Utc::now();
    Ok(app.store.save_verdict(&v).await?)
}

/// Takes back what the model decided. Then a person is asked, if there is still a question.
pub async fn undo(app: &App, id: i64) -> anyhow::Result<bool> {
    let v = app.store.verdict_by_id(id).await?;
    let Some(mut v) = v.filter(|v| v.state == "done") else {
        return Ok(false);
    };
    let now = Utc::now();
    match v.kind.as_str() {
        HOUSE => {
            let _one_at_a_time = app.reading.lock().await;
            app.store.take_out(v.about).await?;
        }
        ARTIST => {
            let old: Match = serde_json::from_str(&v.before)?;
            app.store
                .save_match(&Match {
                    changed_at: now,
                    ..old
                })
                .await?;
        }
        PROFILE => {
            let old: ArtistProfile = serde_json::from_str(&v.before)?;
            app.store
                .save_profile(&ArtistProfile {
                    changed_at: now,
                    ..old
                })
                .await?;
        }
        RECIPE => {
            if let Some(r) = app.store.recipe(v.about).await? {
                // One that was not good enough is still there to be looked at.
                if r.state != "open" {
                    let used = Some(v.before.clone()).filter(|b| !b.is_empty());
                    let refused = happenings_store::ChannelRecipe {
                        channel_id: v.about,
                        used,
                        state: "refused".into(),
                        ..Default::default()
                    };
                    app.store.save_recipe(&refused).await?;
                }
            }
        }
        DOUBLE => match app.store.pair(v.about, v.other).await? {
            Some(mut p) => {
                p.state = "unsure".into();
                p.decided_by = Some(PERSON.into());
                app.store.save_pair(&p).await?;
            }
            // They were made one.
            None => {
                if let Some(source) = app.store.came_with(v.about, v.other).await? {
                    doubles::separate(app, v.about, source).await?;
                }
            }
        },
        _ => return Ok(false),
    }
    v.state = "undone".into();
    v.changed_at = now;
    app.store.save_verdict(&v).await?;
    Ok(true)
}

/// Does a person have to say whether a proposed recipe is good? Not if the model goes on
/// reading because something was missing.
pub async fn asks_for_recipe(app: &App, channel: i64) -> anyhow::Result<bool> {
    let v = app.store.verdict(RECIPE, channel, 0).await?;
    Ok(app.model().is_none() || is_up_to_people(v.as_ref()))
}
