//! The wall, the list, discovering one by one, and search.

use super::back::Back;
use super::series::Strand;
use super::{html, slug, Page};
use crate::area::Area;
use crate::auth::Me;
use crate::error::Result;
use crate::labels::{self, count};
use crate::plugins::{self, in_address, Hints, Summary};
use crate::present::{
    is_free, lies_in, same, Bar, Calendar, Line, Person, Pile, Poster, Presenter, Row, Size, Stack,
    Ticket, World, NEAR_DAYS, SHEETS,
};
use crate::reader::ReadError;
use crate::reminders;
use crate::suggest::{self, Been};
use crate::taste::Genres;
use crate::App;
use askama::Template;
use axum::extract::{Query, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use chrono::{Datelike, Days, NaiveDate, Utc};
use happenings_core::genre;
use happenings_core::{weekend, Answer, SchemaType, Stock};
use happenings_store::{Channel, City, EventRow, Venue};
use serde::Deserialize;
use std::collections::{BTreeSet, HashMap, HashSet};

/// Everything that narrows the wall lives in the address: it can be shared, bookmarked and
/// works without JavaScript.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// Another city, instead of home.
    stadt: String,
    /// `heute`, `wochenende`, `naechstes`
    wann: String,
    tag: Option<NaiveDate>,
    /// `loud,watch,join`
    was: String,
    frei: Option<u8>,
    /// What plugins say: `sdg:4,sdg:12`, or `sdg` for everything with a note.
    hinweis: String,
    ansicht: String,
    /// How many rows of a list; more on request.
    zeilen: Option<usize>,
}

/// Rows of a list at first, and with every "Mehr zeigen".
const ROWS: usize = 60;
/// Events in the calendar at first. A day is never cut in two.
const SLIPS: usize = 400;
/// Sheets of one day on the wall. The rest is one tap away.
const PER_DAY: usize = 4;
/// Sheets of what is new or where friends go, if it is on a later day.
const LATER: usize = 4;
/// What is on for a while. The rest is folded.
const BARS: usize = 6;
/// Venues an empty wall suggests.
const NEAR: usize = 6;

impl Filter {
    fn has(&self, s: Stock) -> bool {
        self.was.split(',').any(|w| w == s.as_str())
    }

    fn any(&self) -> bool {
        !self.wann.is_empty()
            || self.tag.is_some()
            || !self.was.is_empty()
            || self.frei.is_some()
            || !self.hinweis.is_empty()
    }

    fn list(&self) -> bool {
        self.ansicht == "liste"
    }

    fn calendar(&self) -> bool {
        self.ansicht == "kalender"
    }

    /// In the calendar the days are places to go to, not a filter.
    fn settled(mut self) -> Filter {
        if self.calendar() {
            self.wann.clear();
            self.tag = None;
        }
        self
    }

    fn href(&self) -> String {
        let tag = self.tag.map(|d| d.to_string()).unwrap_or_default();
        let rows = self.zeilen.map(|z| z.to_string()).unwrap_or_default();
        let hints: Vec<String> = self.hints().map(in_address).collect();
        let frei = if self.frei.is_some() { "1" } else { "" };
        let pairs = [
            ("stadt", self.stadt.as_str()),
            ("wann", self.wann.as_str()),
            ("tag", &tag),
            ("was", &self.was),
            ("frei", frei),
            ("hinweis", &hints.join(",")),
            ("ansicht", &self.ansicht),
            ("zeilen", &rows),
        ];
        let query: Vec<String> = pairs
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        if query.is_empty() {
            "/".into()
        } else {
            format!("/?{}", query.join("&"))
        }
    }

    fn with(&self, change: impl FnOnce(&mut Filter)) -> String {
        let mut f = self.clone();
        f.zeilen = None;
        change(&mut f);
        f.href()
    }

    fn as_calendar(&self) -> String {
        self.with(|f| {
            f.ansicht = "kalender".into();
            f.wann.clear();
            f.tag = None;
        })
    }

    fn toggled(&self, s: Stock) -> String {
        self.with(|f| {
            f.was = Stock::ALL
                .into_iter()
                .filter(|x| f.has(*x) != (*x == s))
                .map(Stock::as_str)
                .collect::<Vec<_>>()
                .join(",");
        })
    }

    fn hints(&self) -> impl Iterator<Item = &str> {
        self.hinweis.split(',').filter(|h| !h.is_empty())
    }

    /// Everything of a plugin and single tags of it exclude each other.
    fn with_hint(&self, hint: &str) -> String {
        self.with(|f| {
            let mut all: Vec<&str> = self
                .hints()
                .filter(|h| *h != hint && (space(h) != space(hint) || is_tag(h) == is_tag(hint)))
                .collect();
            if !self.hints().any(|h| h == hint) {
                all.push(hint);
            }
            f.hinweis = all.join(",");
        })
    }

    /// One of the chosen tags of a plugin is enough, but every plugin has to agree.
    /// `but` leaves out one of them.
    fn hints_fit(&self, own: &[String], but: Option<&str>) -> bool {
        self.hints().filter(|h| Some(space(h)) != but).all(|h| {
            self.hints()
                .any(|x| space(x) == space(h) && own.iter().any(|o| o == x))
        })
    }

    fn day_fits(&self, day: NaiveDate, today: NaiveDate) -> bool {
        if let Some(tag) = self.tag {
            return day == tag;
        }
        let friday = weekend::friday(today);
        match self.wann.as_str() {
            "heute" => day == today,
            "wochenende" => day >= friday && day <= friday + Days::new(2),
            "naechstes" => day >= friday + Days::new(7) && day <= friday + Days::new(9),
            _ => true,
        }
    }

    fn kind_fits(&self, e: &EventRow) -> bool {
        (self.was.is_empty() || e.kind().stock().is_some_and(|s| self.has(s)))
            && (self.frei.is_none() || is_free(e))
    }
}

/// A filter chip: address, label, active, colour of its dot.
pub struct Chip {
    pub href: String,
    pub label: String,
    pub long: String,
    pub on: bool,
    pub dot: &'static str,
}

impl Chip {
    pub fn new(label: &str, href: String, on: bool) -> Chip {
        Chip {
            href,
            label: label.into(),
            long: label.into(),
            on,
            dot: "",
        }
    }
}

/// The plugin's part of a tag.
fn space(hint: &str) -> &str {
    hint.split(':').next().unwrap_or_default()
}

fn is_tag(hint: &str) -> bool {
    hint.contains(':')
}

/// What one plugin says, to choose from.
struct HintMenu {
    space: String,
    title: String,
    /// What is chosen, on the key.
    chosen: String,
    /// Everything it has a note about. The first choice, and the only one without tags.
    all: HintChoice,
    tags: Vec<HintChoice>,
}

struct HintChoice {
    href: String,
    label: String,
    events: String,
    on: bool,
}

/// One menu for each plugin that says something about these events. `near` is all that could
/// hang here, `fits` what is left of it by the other filters.
fn hint_menus(
    filter: &Filter,
    hints: &Hints,
    near: &[&EventRow],
    fits: &[&EventRow],
) -> Vec<HintMenu> {
    let mut there: Vec<&str> = near
        .iter()
        .flat_map(|e| hints.of(e.id))
        .map(String::as_str)
        // Chosen elsewhere and not here: it has to be possible to take it back.
        .chain(filter.hints())
        .collect();
    // 2 comes before 12.
    there.sort_by_cached_key(|t| {
        let label = hints.label(t).to_lowercase();
        let digits = label.bytes().take_while(u8::is_ascii_digit).count();
        (label[..digits].parse().unwrap_or(u64::MAX), label, *t)
    });
    there.dedup();
    hints
        .plugins
        .iter()
        .filter(|(own, _)| there.iter().any(|t| space(t) == own))
        .map(|(own, title)| {
            let others: Vec<_> = fits
                .iter()
                .map(|e| hints.of(e.id))
                .filter(|h| filter.hints_fit(h, Some(own)))
                .collect();
            let choice = |tag: &str, label: &str| HintChoice {
                href: filter.with_hint(tag),
                label: label.into(),
                events: count(
                    others.iter().filter(|h| h.iter().any(|x| x == tag)).count(),
                    "Event",
                    "Events",
                ),
                on: filter.hints().any(|h| h == tag),
            };
            let tags: Vec<HintChoice> = there
                .iter()
                .filter(|t| is_tag(t) && space(t) == own)
                .map(|t| choice(t, hints.label(t)))
                .collect();
            let chosen: Vec<&str> = tags.iter().filter(|t| t.on).map(|t| &*t.label).collect();
            HintMenu {
                chosen: match chosen[..] {
                    [] => String::new(),
                    [one] => one.into(),
                    _ => format!("{} gewählt", chosen.len()),
                },
                space: own.clone(),
                title: title.clone(),
                all: choice(own, "Alle mit Hinweis"),
                tags,
            }
        })
        .collect()
}

/// Where the person lives, as they would say it.
fn home(person: &Person) -> &str {
    let place = person.profile.settings.place.split(',').next();
    place.unwrap_or_default().trim()
}

/// Home and the other cities. Empty if there are none.
pub fn places(
    person: &Person,
    current: &str,
    today: NaiveDate,
    href: impl Fn(String) -> String,
) -> Vec<Chip> {
    let cities = person.profile.settings.elsewhere.iter();
    let mut all: Vec<Chip> = cities
        .map(|c| (c, slug(&c.name)))
        .filter(|(c, slug)| !c.over(today) || slug == current)
        .map(|(c, slug)| Chip::new(&c.name, href(slug.clone()), slug == current))
        .collect();
    if !all.is_empty() {
        let home = Some(home(person)).filter(|h| !h.is_empty());
        let chip = Chip::new(
            home.unwrap_or("Zuhause"),
            href(String::new()),
            current.is_empty(),
        );
        all.insert(0, chip);
    }
    all
}

/// One step of how far to look around.
struct Step {
    key: &'static str,
    name: String,
    about: String,
    events: String,
    on: bool,
}

/// Another city to go to.
struct Elsewhere {
    href: String,
    name: String,
    events: usize,
    on: bool,
}

/// Cities offered besides those the person has chosen.
const CITIES: usize = 6;

/// Their own cities, then those with the most events, as long as they are not around the corner.
fn elsewhere(
    world: &World,
    person: &Person,
    current: Option<&City>,
    today: NaiveDate,
) -> Vec<City> {
    let s = &person.profile.settings;
    let mut all: Vec<City> = s
        .elsewhere
        .iter()
        .filter(|c| !c.over(today))
        .cloned()
        .collect();
    if let Some(c) = current.filter(|c| !all.contains(c)) {
        all.push(c.clone());
    }
    let mut most: HashMap<String, usize> = HashMap::new();
    for v in world.events.iter().filter_map(|e| world.place(e)) {
        if !Area::City.holds(s, v.into()) && !Area::Near.holds(s, v.into()) {
            *most.entry(slug(&v.city)).or_default() += 1;
        }
    }
    let mut most: Vec<_> = most.into_iter().collect();
    most.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let room = all.len() + CITIES;
    for city in most.iter().filter_map(|(slug, _)| world.city(slug)) {
        if all.len() == room {
            break;
        }
        // A district or a suburb is on the wall of its city.
        let at = Venue {
            lat: Some(city.lat),
            lon: Some(city.lon),
            ..Venue::default()
        };
        if !all.iter().any(|c| lies_in(c, Some(&at))) {
            all.push(city);
        }
    }
    all
}

#[derive(Debug, Deserialize)]
pub struct AreaForm {
    gebiet: String,
    /// The filters to come back to.
    #[serde(default)]
    zu: String,
}

/// Remembered, so that the wall is the same tomorrow and "Entdecken" deals the same sheets.
pub async fn look_around(
    State(app): State<App>,
    Me(mut me): Me,
    Form(f): Form<AreaForm>,
) -> Result<Redirect> {
    me.settings.area = Area::parse(&f.gebiet).as_str().into();
    app.store.save_settings(me.id, &me.settings).await?;
    let back = Some(f.zu.as_str()).filter(|z| *z == "/" || z.starts_with("/?"));
    Ok(Redirect::to(back.unwrap_or("/")))
}

#[derive(Template)]
#[template(path = "pages/wall.html")]
struct WallPage {
    page: Page,
    heading: String,
    summary: String,
    /// How far to look around from home.
    steps: Vec<Step>,
    /// The filters, for home.
    here: String,
    /// Other cities.
    places: Vec<Elsewhere>,
    /// Where home is, while they look at another city.
    home: Option<String>,
    /// The name of the city they look at, if it is not one of theirs yet.
    keep: Option<String>,
    /// Far away and worth it: event, date and place, why.
    trips: Vec<(i64, String, String, String)>,
    /// Sales that begin these days or have begun: event, its title, when.
    sales: Vec<(i64, String, String)>,
    /// Exhibitions they want to see and that close soon: event, its title, when.
    closing: Vec<(i64, String, String)>,
    /// Where they were last, to ask how it was: its poster, who or what, when.
    was: Option<(Poster, String, String)>,
    /// Events for their circles they have not answered: event, title, circle and day.
    invited: Vec<(i64, String, String)>,
    /// Who wants to see where they go.
    asks: Vec<String>,
    /// They do not know yet that their yes is counted.
    counts: bool,
    /// Where this person lives, if the map does not know it.
    lost: Option<String>,
    list: bool,
    calendar: Option<Calendar>,
    calendar_href: String,
    nothing: bool,
    wall_href: String,
    list_href: String,
    what: Vec<Chip>,
    /// What is chosen, on the one key a phone has for all of it.
    chosen: String,
    hints: Vec<HintMenu>,
    clear: Option<String>,
    stack: Stack,
    /// The sheets, day by day, then where friends go and what is new on later days.
    board: Vec<Row>,
    lines: Vec<Line>,
    rest: Vec<Line>,
    running: Vec<Bar>,
    still_running: Vec<Line>,
    /// What plugins make of their answers, for a glance.
    summaries: Vec<Summary>,
    /// For admins: what is wrong with reading venues, and where to look.
    trouble: Vec<(String, String)>,
    /// For admins: no copy of the database for days.
    unsaved: bool,
    /// Address and number of the rows not shown.
    more: Option<(String, usize)>,
    empty_house: bool,
    /// They follow nothing yet.
    alone: bool,
    /// Venues to follow, if nothing hangs: with the city and how much is on.
    near: Vec<(Venue, String)>,
}

pub async fn wall(
    State(app): State<App>,
    Me(me): Me,
    Query(filter): Query<Filter>,
) -> Result<Response> {
    let filter = filter.settled();
    if !me.settings.started {
        return Ok(Redirect::to("/start").into_response());
    }
    let tz = app.config.tz;
    let world = World::load(&app, Some(me.id)).await?;
    let mut person = Person::load(&app, me).await?;
    let city = match filter.stadt.as_str() {
        "" => None,
        // Removed meanwhile, or somebody else's address.
        slug => match person.visit(&world, slug) {
            None => return Ok(Redirect::to("/").into_response()),
            c => c,
        },
    };
    person.look_around();
    let show = Presenter {
        world: &world,
        person: &person,
        tz,
        host: None,
    };
    let today = Utc::now().with_timezone(&tz).date_naive();
    let day = |e: &EventRow| e.start_date.with_timezone(&tz).date_naive();
    let trip = city.as_ref().and_then(|c| c.trip(today));
    let during = |e: &EventRow, trip: Option<(NaiveDate, NaiveDate)>| {
        let last = if e.is_run() {
            e.ends().with_timezone(&tz).date_naive()
        } else {
            day(e)
        };
        trip.is_none_or(|(from, until)| last >= from && day(e) <= until)
    };
    let while_there = |e: &EventRow| during(e, trip);

    let reach: Vec<&EventRow> = world
        .events
        .iter()
        .filter(|e| person.in_reach(e, world.place(e)) && !person.hides(e) && while_there(e))
        // Whoever looks at another city wants to know what is on there.
        .filter(|e| city.is_some() || person.chose(e))
        .collect();
    let hints = Hints::load(&app).await?;
    let (mut runs, dated): (Vec<&EventRow>, Vec<&EventRow>) =
        reach.iter().partition(|e| e.under_way(Utc::now()));

    let weekend = Filter {
        wann: "wochenende".into(),
        ..Filter::default()
    };
    let soon: Vec<_> = dated
        .iter()
        .filter(|e| weekend.day_fits(day(e), today))
        .collect();
    let free = soon.iter().filter(|e| is_free(e)).count();
    let summary = match (soon.len(), free) {
        _ if trip.is_some() => {
            let (from, until) = trip.unwrap_or_default();
            format!(
                "{} vom {}.{}. bis {}.{}.",
                count(dated.len(), "Event", "Events"),
                from.day(),
                from.month(),
                until.day(),
                until.month()
            )
        }
        (n, 0) => format!("{} am Wochenende", count(n, "Event", "Events")),
        (n, f) => format!(
            "{} am Wochenende, {f} frei oder mit Hut",
            count(n, "Event", "Events")
        ),
    };

    let piles = (0..NEAR_DAYS)
        .map(|i| {
            // The calendar has a column for each of the next days, the wall goes along.
            let first = trip.filter(|_| !filter.calendar()).map_or(today, |t| t.0);
            let d = first + Days::new(i);
            let mut on_day: Vec<_> = dated
                .iter()
                .filter(|e| day(e) == d && !e.cancelled())
                .collect();
            on_day.sort_by_key(|e| {
                (
                    person.answer(e.id) == Answer::Yes,
                    e.kind().stock().map(|s| std::cmp::Reverse(s.as_str())),
                )
            });
            let weekday = labels::WEEKDAYS[d.weekday().num_days_from_monday() as usize];
            // Many events must not push the wall off the screen.
            let height = match on_day.len() as u32 {
                n if n > 7 => (50 / n).max(2),
                _ => 7,
            };
            let friday = weekend::friday(today);
            Pile {
                href: if filter.calendar() {
                    format!("#t-{d}")
                } else {
                    filter.with(|f| {
                        f.tag = if f.tag == Some(d) { None } else { Some(d) };
                        f.wann.clear();
                    })
                },
                weekday,
                day: d.day(),
                label: format!(
                    "{weekday} {}.{}., {}",
                    d.day(),
                    d.month(),
                    count(on_day.len(), "Event", "Events")
                ),
                current: filter.tag == Some(d)
                    || (!filter.wann.is_empty() && filter.day_fits(d, today)),
                weekend: d >= friday && d <= friday + Days::new(2),
                slips: on_day
                    .iter()
                    .map(|e| match person.answer(e.id) {
                        Answer::Yes => ("mine", height * 3 / 2),
                        _ => (e.kind().stock().map_or("", |s| s.as_str()), height),
                    })
                    .collect(),
            }
        })
        .collect();

    let mut fits: Vec<&EventRow> = dated
        .into_iter()
        .filter(|e| {
            filter.day_fits(day(e), today)
                && filter.kind_fits(e)
                && match person.answer(e.id) {
                    Answer::Open => true,
                    Answer::No => false,
                    // Decided, so it is under "Dabei". Only the calendar shows what lies around it.
                    Answer::Yes | Answer::Maybe => filter.calendar(),
                }
        })
        .collect();
    runs.retain(|e| {
        filter.tag.is_none() && filter.kind_fits(e) && person.answer(e.id) == Answer::Open
    });
    let menus = hint_menus(&filter, &hints, &reach, &[&fits[..], &runs[..]].concat());
    for list in [&mut fits, &mut runs] {
        list.retain(|e| filter.hints_fit(hints.of(e.id), None));
    }
    let none_fits = fits.is_empty();
    let calendar = filter.calendar().then(|| {
        let mut slips: Vec<_> = fits.iter().map(|e| (day(e), *e)).collect();
        slips.sort_by_key(|(d, e)| (*d, !e.all_day, e.start_date));
        let mut shown = slips.len().min(filter.zeilen.unwrap_or(SLIPS).max(SLIPS));
        while shown < slips.len() && slips[shown].0 == slips[shown - 1].0 {
            shown += 1;
        }
        let left = slips.len() - shown;
        let posters = slips.into_iter().take(shown);
        let mut calendar =
            Calendar::new(posters.map(|(d, e)| (d, show.poster(e))).collect(), today);
        calendar.more = (left > 0).then(|| {
            let href = filter.with(|f| f.zeilen = Some(shown + SLIPS));
            (href, left)
        });
        calendar
    });
    // Whoever filters or looks at another city is after something else.
    let plain = !filter.any() && !filter.list() && !filter.calendar() && city.is_none();
    let mut board = Vec::new();
    let mut rest: Vec<&EventRow> = Vec::new();
    if !filter.list() && !filter.calendar() {
        let (off, on): (Vec<&EventRow>, Vec<&EventRow>) = fits.iter().partition(|e| e.cancelled());
        let fresh = show.fresh();
        let one_day = filter.tag.is_some() || filter.wann == "heute";
        let (days, left) = show.days(on, if one_day { SHEETS } else { PER_DAY });
        rest = left;
        // A series that hangs already is no news with its next date.
        let mut hung: HashSet<_> = days.iter().flat_map(|d| &d.1).map(|e| same(e)).collect();
        let again = rest.iter().filter(|e| !hung.insert(same(e)));
        let again: HashSet<i64> = again.map(|e| e.id).collect();
        for (d, events) in days {
            let more = rest.iter().filter(|e| day(e) == d).count();
            board.push(Row {
                name: labels::day(d),
                today: d == today,
                more: (more > 0 && !one_day).then(|| {
                    let href = filter.with(|f| {
                        f.tag = Some(d);
                        f.wann.clear();
                    });
                    (href, format!("noch {more}"))
                }),
                tickets: show.sheets(&events, &fresh),
            });
        }
        let mut later = |name: &str, more, wanted: &dyn Fn(&EventRow) -> bool| {
            let (some, others): (Vec<_>, Vec<_>) = std::mem::take(&mut rest)
                .into_iter()
                .partition(|e| wanted(e));
            let mut some = show.ranked(some);
            let left = some.split_off(LATER.min(some.len()));
            rest = [others, left].concat();
            if !some.is_empty() {
                some.sort_by_key(|e| e.start_date);
                board.push(Row {
                    name: name.into(),
                    today: false,
                    more,
                    tickets: show.sheets(&some, &fresh),
                });
            }
        };
        if plain {
            let more = Some(("/dabei#freunde".to_owned(), "Alle".to_owned()));
            later("Da gehen deine Leute hin", more, &|e| {
                !person.company(e.id).is_empty()
            });
        }
        if !one_day {
            later("Neu gefunden", None, &|e| {
                fresh.contains(&e.id) && !again.contains(&e.id)
            });
        }
        rest.extend(off);
    }
    rest.sort_by_key(|e| e.start_date);
    let mut what: Vec<Chip> = Stock::ALL
        .into_iter()
        .map(|s| Chip {
            href: filter.toggled(s),
            label: labels::stock(s).into(),
            long: labels::stock(s).into(),
            on: filter.has(s),
            dot: s.as_str(),
        })
        .collect();
    what.push(Chip {
        href: filter.with(|f| f.frei = if f.frei.is_some() { None } else { Some(1) }),
        label: "Frei".into(),
        long: "frei oder mit Hut".into(),
        on: filter.frei.is_some(),
        dot: "",
    });

    let mut chosen: Vec<&str> = what.iter().filter(|c| c.on).map(|c| &*c.label).collect();
    chosen.extend(
        menus
            .iter()
            .filter(|m| m.all.on || !m.chosen.is_empty())
            .map(|m| &*m.title),
    );
    let chosen = match chosen[..] {
        [] => String::new(),
        [_] | [_, _] => chosen.join(", "),
        _ => format!("{} Filter", chosen.len()),
    };

    let trouble = match person.profile.role {
        happenings_store::Role::Admin => trouble(&app.store.channels().await?, &world),
        _ => Vec::new(),
    };
    let settings = &person.profile.settings;
    let area = Area::of(settings);
    let steps: Vec<Step> = Area::ALL
        .into_iter()
        .filter_map(|a| Some((a, a.name(settings)?)))
        .filter_map(|(a, (name, about))| {
            let there = world.events.iter().filter(|e| {
                person.at_home(a, e, world.place(e))
                    && person.chose(e)
                    && !person.hides(e)
                    && !e.cancelled()
            });
            let (n, on) = (there.count(), a == area && city.is_none());
            // Some venues only say their district. An empty city helps nobody.
            (n > 0 || on || a > Area::City).then(|| Step {
                key: a.as_str(),
                name,
                about,
                events: count(n, "Event", "Events"),
                on,
            })
        })
        .collect();
    let here = filter.with(|f| f.stadt.clear());
    let places = elsewhere(&world, &person, city.as_ref(), today)
        .into_iter()
        .map(|c| {
            let there = world.events.iter().filter(|e| {
                lies_in(&c, world.place(e))
                    && during(e, c.trip(today))
                    && !person.hides(e)
                    && !e.cancelled()
            });
            let stadt = slug(&c.name);
            Elsewhere {
                events: there.count(),
                on: stadt == filter.stadt,
                href: Filter {
                    stadt,
                    ansicht: filter.ansicht.clone(),
                    ..Filter::default()
                }
                .href(),
                name: c.name,
            }
        })
        .collect();
    let now = Utc::now();
    let mut sales: Vec<_> = world
        .events
        .iter()
        .filter_map(|e| Some((e, person.sale(e, now)?)))
        .filter(|(_, s)| s.start < now + chrono::Duration::days(7))
        .filter(|_| person.profile.settings.remind)
        .collect();
    sales.sort_by_key(|(_, s)| s.start);
    let sales = sales
        .into_iter()
        .take(3)
        .map(|(e, s)| (e.id, e.title.clone(), labels::sale(s, now, tz)))
        .collect();
    let mut closing: Vec<_> = world
        .events
        .iter()
        .filter_map(|e| Some((reminders::ends(&person, e, tz, now)?, e)))
        .filter(|_| person.profile.settings.remind)
        .collect();
    closing.sort_by_key(|c| c.0);
    let closing = closing
        .into_iter()
        .take(3)
        .map(|(last, e)| (e.id, e.title.clone(), labels::closes(last, now, tz)))
        .collect();
    let been = match person.profile.settings.remind {
        true => app.store.been(person.profile.id, now).await?,
        false => Vec::new(),
    };
    let was = person.how_was_it(&been, now).map(|e| {
        let p = show.poster(e);
        let who = p.first(2);
        let at = match day(e) == today - Days::new(1) {
            true => format!("gestern, {}", p.venue),
            false => format!("{}, {}", labels::date(e.start_date, tz), p.venue),
        };
        (p, who, at)
    });
    let trips = if city.is_some() || filter.any() || filter.calendar() {
        Vec::new()
    } else {
        show.worth_it()
            .into_iter()
            .map(|(e, why)| {
                let p = show.poster(e);
                let city = world.place(e).map_or("", |v| &v.city);
                let mut at = vec![p.date.clone(), p.place()];
                at.extend((!city.is_empty()).then(|| city.to_owned()));
                at.push(p.distance.clone());
                (e.id, p.head(), at.join(", "), why)
            })
            .collect()
    };

    let listed: Vec<&EventRow> = if filter.list() { fits } else { rest };
    let rows = filter.zeilen.unwrap_or(ROWS).clamp(ROWS, 5000);
    let more = (listed.len() > rows).then(|| {
        let href = filter.with(|f| f.zeilen = Some(rows + 2 * ROWS));
        (href, listed.len() - rows)
    });
    let shown = show.by_day(listed.into_iter().take(rows));
    let (lines, rest) = if filter.list() {
        (shown, Vec::new())
    } else {
        (Vec::new(), shown)
    };

    let summaries = match plain {
        true => plugins::about_person(&app, person.profile.id, 3).await?,
        false => Vec::new(),
    };
    let mut running = show.bars(runs.clone());
    // The same order as the bars.
    runs.sort_by_key(|e| e.ends());
    running.truncate(BARS);
    let still_running = show.lines(runs.into_iter().skip(BARS).take(ROWS));
    let nothing = if filter.calendar() {
        none_fits
    } else {
        board.is_empty() && lines.is_empty()
    };
    let page = WallPage {
        summaries,
        page: Page::new("Aktuell", "aktuell", &person).lit(
            &person,
            board
                .first()
                .and_then(|r| r.tickets.first())
                .map(|t| &t.p)
                .or(lines.first().map(|l| &l.p))
                .and_then(|p| p.paper()),
        ),
        heading: match &city {
            Some(c) => c.name.clone(),
            None if area == Area::City => person.profile.settings.city.clone(),
            None if area == Area::Region => format!("Region {}", home(&person)).trim().to_owned(),
            None => match area.name(&person.profile.settings) {
                Some((name, _)) if area > Area::Near => name,
                _ if home(&person).is_empty() => "Aktuell".into(),
                _ => home(&person).to_owned(),
            },
        },
        steps,
        here,
        places,
        home: city.as_ref().map(|_| home(&person).to_owned()),
        keep: city.as_ref().map(|c| c.name.clone()).filter(|name| {
            let mut theirs = person.profile.settings.elsewhere.iter();
            !theirs.any(|c| c.name == *name)
        }),
        trips,
        sales,
        closing,
        was,
        invited: world
            .events
            .iter()
            .filter(|e| e.profile_id != Some(person.profile.id) && !e.cancelled())
            .filter(|e| person.answer(e.id) == Answer::Open)
            .filter_map(|e| Some((e, e.circle.as_ref()?)))
            .take(3)
            .map(|(e, circle)| {
                let day = labels::date(e.start_date, tz);
                (e.id, e.title.clone(), format!("{day}, für „{circle}“"))
            })
            .collect(),
        asks: app
            .store
            .friends(person.profile.id)
            .await?
            .into_iter()
            .filter(|f| f.asks())
            .map(|f| f.name)
            .collect(),
        counts: person.profile.settings.counted.is_none() && super::friends::several(&app).await?,
        lost: Some(home(&person).to_owned())
            .filter(|h| !h.is_empty() && person.profile.settings.lat.is_none()),
        summary,
        list: filter.list(),
        wall_href: filter.with(|f| f.ansicht.clear()),
        calendar_href: match filter.tag {
            Some(d) => format!("{}#t-{d}", filter.as_calendar()),
            None => filter.as_calendar(),
        },
        calendar,
        near: match nothing && !filter.any() && city.is_none() {
            true => near(&world, &person),
            false => Vec::new(),
        },
        alone: person.follows_nothing() && !filter.any(),
        nothing,
        list_href: filter.with(|f| f.ansicht = "liste".into()),
        chosen,
        what,
        hints: menus,
        clear: filter.any().then(|| {
            Filter {
                stadt: filter.stadt.clone(),
                ansicht: filter.ansicht.clone(),
                ..Filter::default()
            }
            .href()
        }),
        stack: Stack { piles },
        board,
        lines,
        rest,
        more,
        running,
        still_running,
        trouble,
        unsaved: person.profile.role >= happenings_store::Role::Admin
            && crate::backups::late(&app, now).await?,
        empty_house: world.events.is_empty(),
    };
    Ok(html(&page)?.into_response())
}

/// Venues within reach they do not follow yet, the busiest first.
fn near(world: &World, person: &Person) -> Vec<(Venue, String)> {
    let mut there: HashMap<&str, usize> = HashMap::new();
    for e in &world.events {
        let open = !e.cancelled() && !person.hides(e) && !person.chose(e);
        if open && person.in_reach(e, world.place(e)) {
            *there.entry(&e.venue_id).or_default() += 1;
        }
    }
    let mut busiest: Vec<_> = there
        .into_iter()
        .filter_map(|(id, n)| Some((world.venue(id)?, n)))
        .filter(|(v, _)| v.profile_id.is_none())
        .collect();
    busiest.sort_by(|(a, n), (b, m)| m.cmp(n).then_with(|| a.name.cmp(&b.name)));
    let line = |(v, n): (&Venue, usize)| {
        let about = [v.city.clone(), count(n, "Event", "Events")];
        let about: Vec<String> = about.into_iter().filter(|s| !s.is_empty()).collect();
        (v.clone(), about.join(", "))
    };
    busiest.into_iter().take(NEAR).map(line).collect()
}

#[derive(Template)]
#[template(path = "pages/discover.html")]
struct DiscoverPage {
    page: Page,
    left: String,
    ticket: Option<Ticket>,
    flipped: bool,
    back: Back,
    /// The next best sheets.
    next: Vec<Ticket>,
    /// They follow nothing yet.
    alone: bool,
    /// Venues to follow, if there is no sheet.
    near: Vec<(Venue, String)>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Flip {
    rueckseite: Option<i64>,
}

pub async fn discover(
    State(app): State<App>,
    Me(me): Me,
    Query(flip): Query<Flip>,
) -> Result<Html<String>> {
    let world = World::load(&app, Some(me.id)).await?;
    let mut person = Person::load(&app, me).await?;
    person.look_around();
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: None,
    };
    let mut open = open(&world, &person);
    open.retain(|e| person.chose(e));
    let followed = show.news_first(show.ranked(open), &show.fresh());
    let been = Been::load(&app, &world, &person).await?;
    let suggested = been.suggest(&world, &person);
    let (ranked, whys) = suggest::deal(followed, suggested, person.answered());
    let left = count(ranked.len(), "Plakat", "Plakate");
    let sheet = |e: &EventRow, size| {
        let mut t = show.ticket(e, size);
        if let Some(why) = whys.get(&e.id) {
            t.tip = true;
            t.why = (size == Size::A4).then(|| why.clone());
        }
        t
    };
    // Turning a poster over must not deal the next one.
    let event = flip
        .rueckseite
        .and_then(|id| ranked.iter().find(|e| e.id == id))
        .or(ranked.first())
        .copied();
    let flipped = flip.rueckseite.is_some() && event.map(|e| e.id) == flip.rueckseite;
    let next = ranked
        .iter()
        .filter(|e| Some(e.id) != event.map(|e| e.id))
        .take(4)
        .map(|e| sheet(e, Size::A6))
        .collect();
    let mut back = match event {
        Some(e) => Back::of(&app, &show, e).await?,
        None => Back::default(),
    };
    let ticket = event.map(|e| sheet(e, Size::A4));
    if let Some(why) = event.and_then(|e| whys.get(&e.id)) {
        back.reasons.insert(0, why.clone());
    }
    html(&DiscoverPage {
        page: Page::new("Entdecken", "entdecken", &person)
            .lit(&person, ticket.as_ref().and_then(|t| t.p.paper())),
        near: match ticket {
            None => near(&world, &person),
            Some(_) => Vec::new(),
        },
        alone: person.follows_nothing(),
        left,
        ticket,
        flipped,
        back,
        next,
    })
}

/// A few small sheets of what is on near this person.
pub async fn first(app: &App, person: &Person) -> Result<Vec<Ticket>> {
    let world = World::load(app, Some(person.profile.id)).await?;
    let mut person = Person::load(app, person.profile.clone()).await?;
    person.look_around();
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: None,
    };
    let ranked = show.news_first(show.ranked(open(&world, &person)), &show.fresh());
    let few = ranked.iter().take(4);
    Ok(few.map(|e| show.ticket(e, Size::A6)).collect())
}

/// Within reach, not hidden and still without an answer.
fn open<'w>(world: &'w World, person: &Person) -> Vec<&'w EventRow> {
    let all = world.events.iter();
    all.filter(|e| person.may_see(e, world.place(e))).collect()
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Search {
    q: String,
}

#[derive(Template)]
#[template(path = "pages/search.html")]
struct SearchPage {
    page: Page,
    q: String,
    artists: Vec<(i64, String)>,
    series: Vec<Strand>,
    venues: Vec<Venue>,
    lines: Vec<Line>,
    found: String,
    /// Kinds of events to start with, while nothing is typed.
    /// Name, stock and pictogram.
    kinds: Vec<(&'static str, &'static str, &'static str)>,
    /// What there is most of, with how often.
    genres: Vec<(String, usize)>,
}

/// So many genres to start with, and none that is on just once.
const GENRES: usize = 14;

/// The genres of these events, with what they belong to, the most common first.
fn common(all: &HashMap<i64, Vec<String>>) -> Vec<(String, usize)> {
    let mut counted: HashMap<String, (String, usize)> = HashMap::new();
    for genres in all.values() {
        let own = genres.iter().map(|g| genre::known(g).unwrap_or(g));
        let above = genres.iter().flat_map(|g| genre::above(g));
        let names: HashMap<String, &str> = own.chain(above).map(|n| (genre::key(n), n)).collect();
        for (key, name) in names {
            counted.entry(key).or_insert((name.to_owned(), 0)).1 += 1;
        }
    }
    let mut most: Vec<_> = counted.into_values().filter(|c| c.1 > 1).collect();
    most.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    most.truncate(GENRES);
    most
}

pub async fn search(
    State(app): State<App>,
    Me(me): Me,
    Query(s): Query<Search>,
) -> Result<Html<String>> {
    let world = World::load(&app, Some(me.id)).await?;
    let person = Person::load(&app, me).await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: None,
    };
    let q = s.q.trim().to_lowercase();
    let hit = |parts: &[&str]| {
        !q.is_empty()
            && q.split_whitespace()
                .all(|w| parts.iter().any(|p| p.to_lowercase().contains(w)))
    };
    let mut artists: Vec<(i64, String)> = world
        .events
        .iter()
        .flat_map(|e| &e.artists)
        .filter(|a| hit(&[&a.name]))
        .map(|a| (a.id, a.name.clone()))
        .collect();
    let followed = super::artists::followed(&app, &person.follows).await?;
    artists.extend(followed.into_iter().filter(|a| hit(&[&a.1])));
    artists.sort_by(|a, b| a.1.cmp(&b.1));
    artists.dedup();
    let mut venues: Vec<Venue> = world
        .venues
        .values()
        .filter(|v| hit(&[&v.name, &v.city, &v.address]))
        .cloned()
        .collect();
    venues.sort_by(|a, b| a.name.cmp(&b.name));
    let genres = Genres::load(&app).await?;
    let genres = world.events.iter().map(|e| (e.id, genres.of_event(e)));
    let genres: HashMap<i64, Vec<String>> = genres.collect();
    let mut hits = world.events.iter().filter(|e| {
        // Whoever looks for electronic music means techno, too.
        if !q.is_empty() && genres[&e.id].iter().any(|g| genre::within(g, &q)) {
            return true;
        }
        let v = world.place(e);
        let names: Vec<&str> = e.artists.iter().map(|a| a.name.as_str()).collect();
        hit(&[
            &e.title,
            labels::kind(e.kind()),
            v.map_or("", |v| &v.name),
            v.map_or("", |v| &v.city),
            e.price.as_deref().unwrap_or_default(),
            e.description.as_deref().unwrap_or_default(),
            &names.join(" "),
            &genres[&e.id].join(" "),
        ])
    });
    let lines = show.lines(hits.by_ref().take(ROWS));
    let found = lines.len() + hits.count();
    artists.truncate(ROWS);
    venues.truncate(ROWS);
    let mut series = match q.is_empty() {
        true => Vec::new(),
        false => Strand::all(&app, &show),
    };
    series.retain(|s| hit(&[&s.words]));
    series.truncate(ROWS);
    html(&SearchPage {
        page: Page::new("Suche", "suche", &person),
        found: if found > lines.len() {
            format!("Die nächsten {} von {found} Events", lines.len())
        } else {
            count(found, "Event", "Events")
        },
        kinds: if q.is_empty() {
            let mut kinds: Vec<_> = world
                .events
                .iter()
                .filter(|e| e.kind() != SchemaType::Event)
                .map(|e| {
                    let k = e.kind();
                    let stock = k.stock().map_or("", |s| s.as_str());
                    (labels::kind(k), stock, labels::icon(k))
                })
                .collect();
            kinds.sort_unstable_by_key(|k| (k.1, k.0));
            kinds.dedup();
            kinds
        } else {
            Vec::new()
        },
        genres: match q.is_empty() {
            true => common(&genres),
            false => Vec::new(),
        },
        q: s.q.trim().to_owned(),
        artists,
        series,
        venues,
        lines,
    })
}

/// One line for all venues that cannot be read, and one for all that wait for an answer. That the
/// model is away or used up is not about any of them.
fn trouble(channels: &[Channel], world: &World) -> Vec<(String, String)> {
    let about = |c: &Channel| {
        let e = c.last_error.as_deref()?;
        (!ReadError::is_outage(e) && !ReadError::is_budget(e)).then_some(())
    };
    let named = |wrong: &dyn Fn(&Channel) -> bool| -> BTreeSet<&str> {
        let own = channels.iter().filter(|c| c.enabled && c.is_own());
        own.filter(|c| wrong(c)).map(|c| &*c.venue_id).collect()
    };
    let line = |ids: BTreeSet<&str>, one: &str, many: &str| match ids.len() {
        0 => None,
        1 => {
            let id = ids.first()?;
            let name = &world.venue(id)?.name;
            Some((format!("{name} {one}"), format!("/ort/{id}#quelle")))
        }
        n => Some((format!("{n} Orte {many}"), "/links".into())),
    };
    let stuck = named(&|c| c.doubt.is_none() && about(c).is_some());
    let asks = named(&|c| c.doubt.is_some());
    [
        line(
            stuck,
            "lässt sich gerade nicht lesen",
            "lassen sich gerade nicht lesen",
        ),
        line(asks, "wartet auf deine Antwort", "warten auf deine Antwort"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn weekends_from_every_weekday() {
        let this = Filter {
            wann: "wochenende".into(),
            ..Filter::default()
        };
        let next = Filter {
            wann: "naechstes".into(),
            ..Filter::default()
        };
        for today in ["2026-12-21", "2026-12-25", "2026-12-26", "2026-12-27"] {
            assert!(this.day_fits(d("2026-12-26"), d(today)), "{today}");
            assert!(this.day_fits(d("2026-12-27"), d(today)), "{today}");
            assert!(!this.day_fits(d("2026-12-28"), d(today)), "{today}");
            assert!(next.day_fits(d("2027-01-02"), d(today)), "{today}");
            assert!(!next.day_fits(d("2026-12-27"), d(today)), "{today}");
        }
        assert!(this.day_fits(d("2027-01-02"), d("2026-12-28")));
    }

    #[test]
    fn filters_live_in_the_address() {
        let f = Filter {
            was: "loud".into(),
            ..Filter::default()
        };
        assert_eq!(f.toggled(Stock::Join), "/?was=loud,join");
        assert_eq!(f.toggled(Stock::Loud), "/");
        assert_eq!(f.with(|f| f.frei = Some(1)), "/?was=loud&frei=1");
    }

    #[test]
    fn hints_of_one_plugin_add_up_and_plugins_have_to_agree() {
        let f = |h: &str| Filter {
            hinweis: h.into(),
            ..Filter::default()
        };
        assert_eq!(f("").with_hint("sdg:4"), "/?hinweis=sdg:4");
        assert_eq!(f("sdg:4").with_hint("sdg:12"), "/?hinweis=sdg:4,sdg:12");
        assert_eq!(f("sdg:4").with_hint("sdg:4"), "/");
        assert_eq!(f("sdg:4,rad").with_hint("sdg"), "/?hinweis=rad,sdg");
        assert_eq!(f("sdg").with_hint("sdg:4"), "/?hinweis=sdg:4");
        assert_eq!(f("").with_hint("t:a&b=ü"), "/?hinweis=t:a%26b%3D%C3%BC");

        let own = ["sdg", "sdg:4", "rad"].map(String::from);
        assert!(f("").hints_fit(&own, None) && f("").hints_fit(&[], None));
        assert!(f("sdg").hints_fit(&own, None) && !f("sdg").hints_fit(&[], None));
        assert!(f("sdg:4,sdg:12").hints_fit(&own, None));
        assert!(f("sdg:4,rad").hints_fit(&own, None));
        assert!(!f("sdg:12,rad").hints_fit(&own, None));
        assert!(f("sdg:12,rad").hints_fit(&own, Some("sdg")));
    }
}
