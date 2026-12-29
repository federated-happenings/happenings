//! "Dein Wochenende": what they said yes to, and what would fit around it.

use super::slip::{self, Slip};
use super::{html, Page};
use crate::auth::Me;
use crate::error::Result;
use crate::labels;
use crate::opening;
use crate::present::{Line, Person, Presenter, World};
use crate::App;
use askama::Template;
use axum::extract::{Query, State};
use axum::response::Html;
use chrono::{Datelike, Days, NaiveDate, NaiveTime, Utc};
use happenings_core::scoring::Cause;
use happenings_core::weekend::{self, Date, Slot};
use happenings_core::Answer;
use happenings_store::EventRow;
use serde::Deserialize;
use std::collections::HashSet;

/// So many of "Etwas anderes" are kept in the address.
const PASSED: usize = 60;
/// Later than this nobody goes to a museum for the day.
const LAST_VISIT: u32 = 15;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// `naechstes`, or empty for the one that is on or comes next.
    wann: String,
    /// Suggestions they passed over: `12,15`.
    ohne: String,
}

impl Choice {
    fn later(&self) -> bool {
        self.wann == "naechstes"
    }

    fn passed(&self) -> Vec<i64> {
        let ids = self.ohne.split(',').filter_map(|id| id.parse().ok());
        ids.take(PASSED).collect()
    }

    fn without(&self, event: i64) -> String {
        let mut ids: Vec<String> = self.passed().iter().map(i64::to_string).collect();
        ids.push(event.to_string());
        let when = if self.later() { "wann=naechstes&" } else { "" };
        format!("/wochenende?{when}ohne={}", ids.join(","))
    }
}

/// A suggestion.
struct Idea {
    line: Line,
    /// The address of the plan without it.
    other: String,
    /// "Offen 11 bis 18 Uhr", for an exhibition.
    open: String,
}

/// What stands on the page of one day, in order of time.
enum Entry {
    Settled(Box<Slip>),
    Idea {
        idea: Box<Idea>,
        walk: Option<String>,
        clash: Option<String>,
    },
}

struct Day {
    name: String,
    entries: Vec<Entry>,
    /// Everything on this day.
    all: String,
}

#[derive(Template)]
#[template(path = "pages/weekend.html")]
struct WeekendPage {
    page: Page,
    /// "1. bis 3. Januar"
    dates: String,
    later: bool,
    days: Vec<Day>,
    /// Where friends go and it is not in the plan.
    friends: Vec<Line>,
    /// The address of the plan with everything they passed over, if they did.
    again: Option<&'static str>,
}

pub async fn show(
    State(app): State<App>,
    Me(me): Me,
    Query(choice): Query<Choice>,
) -> Result<Html<String>> {
    let tz = app.config.tz;
    let world = World::load(&app, Some(me.id)).await?;
    let mut person = Person::load(&app, me).await?;
    person.look_around();
    let show = Presenter {
        world: &world,
        person: &person,
        tz,
        host: None,
    };
    let now = Utc::now();
    let local = now.with_timezone(&tz).naive_local();
    let mut friday = weekend::friday(local.date());
    if choice.later() {
        friday = friday + Days::new(7);
    }
    let passed = choice.passed();
    let slot = |e: &EventRow| Slot::of(e.start_date.with_timezone(&tz).naive_local(), friday);
    let date = |e: &EventRow| {
        Some(Date {
            id: e.id,
            slot: slot(e)?,
            from: e.start_date,
            until: e.ends(),
            at: world.place(e).and_then(|v| v.point()),
            same: std::iter::once(e.title.to_lowercase())
                .chain(e.artists.iter().map(|a| format!("#{}", a.id)))
                .collect(),
        })
    };
    let find = |id: i64| world.events.iter().find(|e| e.id == id);

    // A run has no hour of its own. It fills a free afternoon below.
    let (dated, runs): (Vec<&EventRow>, Vec<&EventRow>) =
        world.events.iter().partition(|e| !e.is_run());
    let mine: Vec<&EventRow> = dated
        .iter()
        .copied()
        .filter(|e| slot(e).is_some())
        .filter(|e| matches!(person.answer(e.id), Answer::Yes | Answer::Maybe))
        .collect();
    let on = mine.iter().filter(|e| !e.cancelled());
    let settled: Vec<Date> = on.filter_map(|e| date(e)).collect();
    let suits = |e: &EventRow| {
        !e.cancelled()
            && !passed.contains(&e.id)
            && person.in_reach(e, world.place(e))
            && !person.hides(e)
            && person.score(e, world.place(e)) >= 0.0
    };
    // Without an hour nobody can say whether it fits.
    let open = dated.iter().copied().filter(|e| {
        person.answer(e.id) == Answer::Open && e.start_date > now && !e.all_day && suits(e)
    });
    let best = show.ranked(open.filter(|e| slot(e).is_some()).collect());
    let chosen = weekend::fill(&settled, best.into_iter().filter_map(date).collect());

    let mut visits = visits(&show, runs, suits);
    let mut planned: HashSet<i64> = chosen.iter().map(|d| d.id).collect();
    let mut days = Vec::new();
    for day in 0..3u8 {
        let on = friday + Days::new(day.into());
        // The night belongs to it, but once the next morning is there, it is over.
        if on < Slot::felt(local) {
            continue;
        }
        let mut events: Vec<(&EventRow, bool)> = mine
            .iter()
            .filter(|e| slot(e).is_some_and(|s| s.day == day))
            .map(|e| (*e, true))
            .chain(
                chosen
                    .iter()
                    .filter(|d| d.slot.day == day)
                    .filter_map(|d| Some((find(d.id)?, false))),
            )
            .collect();
        events.sort_by_key(|(e, _)| (!e.all_day, e.start_date));
        let mut entries = Vec::new();
        let free = !events
            .iter()
            .any(|(e, _)| slot(e).is_some_and(|s| !s.evening) && !e.cancelled());
        let in_time = on.and_time(NaiveTime::from_hms_opt(LAST_VISIT, 0, 0).unwrap_or_default());
        if day > 0 && free && local < in_time {
            let fits = |e: &&EventRow| {
                let last = e.ends().with_timezone(&tz).date_naive();
                let first = e.start_date.with_timezone(&tz).date_naive();
                first <= on && on <= last && hours(&show, e, on).is_none_or(|h| !h.is_empty())
            };
            if let Some(i) = visits.iter().position(fits) {
                let e = visits.remove(i);
                planned.insert(e.id);
                let open = hours(&show, e, on).map(|h| format!("Offen {h}"));
                let idea = idea(&show, e, &choice, open.unwrap_or_default());
                entries.push(Entry::Idea {
                    idea: Box::new(idea),
                    walk: None,
                    clash: None,
                });
            }
        }
        let mut before = None;
        for (e, settled) in events {
            entries.push(match settled {
                true => Entry::Settled(Box::new(Slip::new(&show, e, before, now))),
                false => {
                    let (walk, clash) = slip::between(&show, before, e);
                    Entry::Idea {
                        idea: Box::new(idea(&show, e, &choice, String::new())),
                        walk,
                        clash,
                    }
                }
            });
            before = Some(e);
        }
        let weekday = labels::weekday(on.weekday());
        days.push(Day {
            name: match on == local.date() {
                true => format!("Heute, {weekday}"),
                false => weekday.to_owned(),
            },
            entries,
            all: format!("/?tag={on}"),
        });
    }

    let friends = dated.iter().copied().filter(|e| {
        slot(e).is_some()
            && !planned.contains(&e.id)
            && person.answer(e.id) == Answer::Open
            && !e.cancelled()
            && !person.company(e.id).is_empty()
    });
    let friends = show.with_friends(friends);
    let entries = days.iter().flat_map(|d| &d.entries);
    let paper = entries
        .map(|e| match e {
            Entry::Settled(s) => &s.p,
            Entry::Idea { idea, .. } => &idea.line.p,
        })
        .find_map(|p| p.paper());
    html(&WeekendPage {
        page: Page::new("Dein Wochenende", "dabei", &person).lit(&person, paper),
        dates: span(friday),
        later: choice.later(),
        days,
        friends,
        again: (!passed.is_empty()).then_some(match choice.later() {
            true => "/wochenende?wann=naechstes",
            false => "/wochenende",
        }),
    })
}

/// Exhibitions, those they want to see first.
fn visits<'e>(
    show: &Presenter,
    runs: Vec<&'e EventRow>,
    suits: impl Fn(&EventRow) -> bool,
) -> Vec<&'e EventRow> {
    let wants = |e: &&EventRow| matches!(show.person.answer(e.id), Answer::Yes | Answer::Maybe);
    let suit = runs
        .into_iter()
        .filter(|e| suits(e) && show.person.answer(e.id) != Answer::No);
    let mut all = show.ranked(suit.collect());
    all.sort_by_key(|e| !wants(e));
    all
}

fn hours(show: &Presenter, e: &EventRow, day: NaiveDate) -> Option<String> {
    opening::on(show.world.place(e)?, day)
}

fn idea(show: &Presenter, e: &EventRow, choice: &Choice, open: String) -> Idea {
    let mut line = show.line(e);
    // Friends and the distance already have their place in the row.
    let reasons = show.person.reasons(e, show.world.place(e));
    let known = |c: &Cause| matches!(c, Cause::FriendGoes(_) | Cause::Near(_) | Cause::Far);
    let why = reasons.iter().find(|r| r.points > 0.0 && !known(&r.cause));
    line.why = line.why.or(why.map(|r| {
        let words = labels::cause(&r.cause);
        words.trim_end_matches('.').to_owned()
    }));
    Idea {
        line,
        other: choice.without(e.id),
        open,
    }
}

/// "1. bis 3. Januar", "30. Januar bis 1. Februar"
fn span(friday: NaiveDate) -> String {
    let sunday = friday + Days::new(2);
    let month = |d: NaiveDate| labels::MONTHS[d.month0() as usize];
    match friday.month() == sunday.month() {
        true => format!("{}. bis {}. {}", friday.day(), sunday.day(), month(sunday)),
        false => format!(
            "{}. {} bis {}. {}",
            friday.day(),
            month(friday),
            sunday.day(),
            month(sunday)
        ),
    }
}
