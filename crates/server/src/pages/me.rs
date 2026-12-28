//! The person: what they said yes to, their settings and first start.

use super::events::{WeightForm, Why};
use super::mutes::{self, Hidden};
use super::{feeds, html, return_path, slug, wall, Page};
use crate::auth::Me;
use crate::community::{self, Community};
use crate::error::{AppError, Result};
use crate::listens::Service;
use crate::plugins::{self, Summary};
use crate::present::{Line, Person, Poster, Presenter, Ticket, World, CITY_RADIUS_KM};
use crate::{geocode, labels, listens, network, whereabouts, App};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use chrono::{NaiveDate, Utc};
use happenings_core::learning::{About, Opinion};
use happenings_core::scoring::SIMILAR;
use happenings_core::{geo, Answer};
use happenings_store::{City, EventRow, Profile, Role, Settings, Venue};
use serde::Deserialize;

struct Slip {
    p: Poster,
    title: String,
    maybe: bool,
    ticket: Option<bool>,
    /// "mit Jana und Tom"
    company: Option<String>,
    /// When tickets go on sale.
    sale: Option<String>,
    /// Between this and the one before: walk and overlap.
    walk: Option<String>,
    clash: Option<String>,
}

struct Been {
    event: i64,
    title: String,
    when: String,
    /// Several played, and we do not know yet whom they saw.
    ask: bool,
}

/// So many events of friends are listed.
const FRIENDS_GO: usize = 20;

#[derive(Template)]
#[template(path = "pages/going.html")]
struct GoingPage {
    page: Page,
    days: Vec<(String, Vec<Slip>)>,
    /// What goes on for weeks. It has no evening of its own.
    running: Vec<Slip>,
    been: Vec<Been>,
    /// Where friends go and they have not said yes or maybe.
    friends: Vec<Line>,
    /// Has friends, or somebody who asks.
    social: bool,
    /// What plugins make of their answers.
    summaries: Vec<Summary>,
    feed: String,
    invite_to: String,
    mail: bool,
}

pub async fn going(State(app): State<App>, Me(me): Me) -> Result<Html<String>> {
    let tz = app.config.tz;
    let feed = feeds::address(&app, &me, "me");
    let world = World::load(&app, Some(me.id)).await?;
    let person = Person::load(&app, me).await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz,
        host: None,
    };
    let mut days: Vec<(String, Vec<Slip>)> = Vec::new();
    let mut running = Vec::new();
    let mut before: Option<&EventRow> = None;
    let now = Utc::now();
    let today = labels::date(now, tz);
    let been = app.store.been(person.profile.id, now).await?;
    let been = been
        .iter()
        .take(12)
        .map(|e| {
            let known = person.saw.iter().any(|s| s.0 == e.id);
            Been {
                event: e.id,
                title: e.title.clone(),
                when: labels::date(e.start_date, tz),
                ask: e.artists.len() > 1 && !known,
            }
        })
        .collect();
    let mine = world
        .events
        .iter()
        .filter(|e| matches!(person.answer(e.id), Answer::Yes | Answer::Maybe));
    for e in mine {
        let p = show.poster(e);
        let day = match p.date == today {
            true => format!("Heute, {}", today.replace(' ', "\u{a0}")),
            false => p.date.clone(),
        };
        if !e.is_run() && days.last().is_none_or(|(d, _)| *d != day) {
            days.push((day, Vec::new()));
            before = None;
        }
        let gap = before.filter(|b| !b.all_day && !e.all_day && !b.is_run());
        let slip = Slip {
            walk: gap.and_then(|b| walk(world.place(b)?, world.place(e)?)),
            clash: gap.and_then(|b| overlap((b.end_date? - e.start_date).num_minutes())),
            title: p.first(4),
            company: Some(person.company(e.id))
                .filter(|c| !c.is_empty())
                .map(|c| format!("mit {}", labels::together(&c))),
            ticket: person.ticket(e).filter(|bought| *bought || !p.cancelled),
            sale: person.sale(e, now).map(|s| labels::sale(s, now, tz)),
            maybe: p.answer == "maybe",
            p,
        };
        if e.is_run() {
            running.push((e.end_date, slip));
            continue;
        }
        if let Some((_, slips)) = days.last_mut() {
            slips.push(slip);
        }
        before = Some(e);
    }
    running.sort_by_key(|(end, _)| *end);
    let running: Vec<Slip> = running.into_iter().map(|(_, s)| s).collect();
    let friends = world.events.iter().filter(|e| {
        let undecided = !matches!(person.answer(e.id), Answer::Yes | Answer::Maybe);
        undecided && !e.cancelled() && !person.company(e.id).is_empty()
    });
    let friends = show.by_day(friends.take(FRIENDS_GO));
    let social = !app.store.friends(person.profile.id).await?.is_empty();
    let first = days.first().and_then(|(_, s)| s.first());
    let paper = first.or(running.first()).and_then(|s| s.p.paper());
    html(&GoingPage {
        page: Page::new("Dabei", "dabei", &person).lit(&person, paper),
        days,
        running,
        been,
        friends,
        social,
        summaries: plugins::about_person(&app, person.profile.id, 5).await?,
        feed,
        invite_to: person.profile.settings.invite_to.clone(),
        mail: app.mailer.is_some(),
    })
}

fn walk(a: &Venue, b: &Venue) -> Option<String> {
    let km = geo::distance_km(a.point()?, b.point()?);
    (0.05..6.0).contains(&km).then(|| {
        labels::count(
            geo::walking_minutes(km) as usize,
            "Minute zu Fuß",
            "Minuten zu Fuß",
        )
    })
}

fn overlap(minutes: i64) -> Option<String> {
    match minutes {
        ..=0 => None,
        1..=59 => Some(format!("Überschneidet sich um {minutes} Minuten")),
        _ if minutes % 60 == 0 => Some(format!("Überschneidet sich um {} Std.", minutes / 60)),
        _ => Some(format!(
            "Überschneidet sich um {} Std. {} Min.",
            minutes / 60,
            minutes % 60
        )),
    }
}

/// Something they mostly say yes or no to.
struct Leaning {
    icon: &'static str,
    /// "4-mal Ja, einmal Nein"
    counted: String,
    why: Why,
}

/// So many of each are more than enough to understand a wall.
const LEANINGS: usize = 12;

/// What their answers say: what they like, and what they do not.
fn leanings(person: &Person) -> Vec<(&'static str, &'static str, Vec<Leaning>)> {
    let all = person.taste.learned.all();
    let (yes, no): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, o)| o.lean() > 0.0);
    let show = |all: Vec<(&str, &Opinion)>| {
        let all = all.into_iter().take(LEANINGS);
        let line = |(key, o): (&str, &Opinion)| Leaning {
            icon: match &o.about {
                About::Kind(k) => labels::icon(*k),
                About::Genre(_) => labels::sign("reihen"),
                About::Venue(_) => labels::sign("ort"),
                About::Artist(_) => labels::sign("kuenstler"),
            },
            counted: labels::counted(o),
            why: Why::new(person, key, labels::about(&o.about)),
        };
        all.map(line).collect()
    };
    let more = "Hängt weiter oben. Neue Antworten zählen mehr als alte.";
    let less = "Hängt weiter unten, verschwindet aber nicht.";
    let mut both = vec![("Eher Ja", more, show(yes)), ("Eher Nein", less, show(no))];
    both.retain(|b: &(_, _, Vec<_>)| !b.2.is_empty());
    both
}

pub async fn weight(
    State(app): State<App>,
    Me(me): Me,
    Form(f): Form<WeightForm>,
) -> Result<Redirect> {
    f.save(&app, me.id).await?;
    Ok(Redirect::to("/einstellungen/geschmack"))
}

/// Whom they listen to, as one music service says.
struct Ears {
    service: Service,
    account: String,
    /// "gelesen vor 2 Tagen"
    read: String,
    error: String,
    top: Vec<String>,
}

/// So many names show that it worked.
const TOP: i64 = 12;

/// The services we can ask, and those they named before we stopped asking.
async fn ears(app: &App, person: &Person) -> Result<Vec<Ears>> {
    let id = person.profile.id;
    let mut all = Vec::new();
    for service in Service::ALL {
        let source = app.store.taste_source(id, service.id()).await?;
        if source.is_none() && !listens::asks(app, service).await? {
            continue;
        }
        let read = source.as_ref().and_then(|s| s.read_at);
        let (account, error) = source.map(|s| (s.account, s.error)).unwrap_or_default();
        all.push(Ears {
            service,
            read: read.map(labels::ago).unwrap_or_default(),
            error: error.unwrap_or_default(),
            account,
            top: app.store.heard_at(id, service.id(), TOP).await?,
        });
    }
    Ok(all)
}

#[derive(Debug, Deserialize)]
pub struct ListensForm {
    service: String,
    account: String,
}

/// Read at once, so that people see whether the name is right.
pub async fn listens(
    State(app): State<App>,
    Me(me): Me,
    Form(f): Form<ListensForm>,
) -> Result<Redirect> {
    let service = Service::of(&f.service).ok_or(AppError::NotFound)?.id();
    let account: String = f.account.trim().chars().take(80).collect();
    app.store.set_taste_source(me.id, service, &account).await?;
    if let Some(source) = app.store.taste_source(me.id, service).await? {
        listens::read(&app, &source).await?;
    }
    Ok(Redirect::to("/einstellungen/geschmack#hoeren"))
}

#[derive(Template)]
#[template(path = "pages/settings.html")]
struct SettingsPage {
    page: Page,
    /// Which one is open, and its name.
    section: String,
    label: &'static str,
    s: Settings,
    saved: bool,
    place_unknown: bool,
    mail: bool,
    feed: String,
    hidden: Vec<Hidden>,
    /// Name, name in addresses, radius and days.
    cities: Vec<(String, String, String)>,
    /// Events with a similar text count, or they switched that off.
    similar: Option<Why>,
    ears: Vec<Ears>,
    /// What their answers say they like, and what not.
    leanings: Vec<(&'static str, &'static str, Vec<Leaning>)>,
    /// What hangs first on the wall, to show what a choice does.
    sample: Vec<Ticket>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub gespeichert: Option<u8>,
}

pub async fn settings(State(app): State<App>, Me(me): Me) -> Result<Html<String>> {
    show(&app, me, "", false).await
}

/// Areas that moved. Following is done with the hearts under Orte.
const MOVED: [(&str, &str); 4] = [
    ("ort", "/einstellungen/wand"),
    ("ausgeblendet", "/einstellungen/wand#ausgeblendet"),
    ("folgst", "/orte"),
    ("app", "/einstellungen/ansicht#app"),
];

pub async fn section(
    State(app): State<App>,
    Me(me): Me,
    Path(key): Path<String>,
    Query(q): Query<Saved>,
) -> Result<Response> {
    if let Some((_, to)) = MOVED.iter().find(|(old, _)| *old == key) {
        return Ok(Redirect::permanent(to).into_response());
    }
    let page = show(&app, me, &key, q.gespeichert.is_some()).await?;
    Ok(page.into_response())
}

fn city_line(c: &City, today: NaiveDate) -> (String, String, String) {
    let day = |d: NaiveDate| d.format("%-d.%-m.%Y").to_string();
    let mut about = format!("Umkreis {} km", c.radius_km);
    if let (Some(from), Some(until)) = (c.from, c.until) {
        about.push_str(&match c.over(today) {
            true => format!(", war bis {}", day(until)),
            false => format!(", {} bis {}", day(from), day(until)),
        });
    }
    (c.name.clone(), slug(&c.name), about)
}

/// How each area stands, in a few words.
async fn standing(app: &App, person: &Person, key: &str) -> Result<String> {
    let s = &person.profile.settings;
    Ok(match key {
        "wand" => {
            let mut all = vec![match s.place.is_empty() {
                true => "Noch kein Ort".to_owned(),
                false => format!("{}, {} km", s.place, s.radius_km),
            }];
            if !s.elsewhere.is_empty() {
                all.push(labels::count(s.elsewhere.len(), "Stadt", "Städte"));
            }
            if !person.mutes.is_empty() {
                all.push(format!("{} ausgeblendet", person.mutes.len()));
            }
            all.join(", ")
        }
        "geschmack" => match person.taste.learned.all().len() {
            0 => "Lernt aus deinen Antworten".into(),
            n => format!("{n} gelernt"),
        },
        "freunde" => {
            let all = app.store.friends(person.profile.id).await?;
            let asks = all.iter().filter(|f| f.asks()).count();
            let sees = all.iter().filter(|f| f.sees_me()).count();
            match (asks, sees) {
                (0, 0) => "Niemand sieht, wohin du gehst".into(),
                (0, n) => format!(
                    "{} deine Zusagen",
                    labels::count(n, "Person sieht", "Personen sehen")
                ),
                (n, _) => labels::count(n, "Anfrage", "Anfragen"),
            }
        }
        "ansicht" => {
            let light = match s.theme.as_str() {
                "tag" => "Tag",
                "nacht" => "Nacht",
                _ => "Hell oder dunkel wie das Gerät",
            };
            let quiet = if s.quiet { ", ruhige Farben" } else { "" };
            format!("{light}{quiet}")
        }
        "kalender" => match app.mailer.is_some() && !s.invite_to.is_empty() {
            true => format!("Einladungen an {}", s.invite_to),
            false => "Abonnieren".into(),
        },
        "konto" => person.profile.name.clone(),
        "betreiben" => network::name(app).await?,
        "mitglieder" => {
            let n = app.store.profiles().await?.len();
            labels::count(n, "Person", "Personen")
        }
        "quellen" => match crate::preview::pictures(app).await? {
            true => "Bilder an".into(),
            false => "Bilder aus".into(),
        },
        "agenten" => app.model().map_or("Aus".into(), |m| m.name.clone()),
        "netzwerk" => {
            let peers = match app.store.peers().await?.len() {
                0 => "niemandem".into(),
                n => labels::count(n, "Instanz", "Instanzen"),
            };
            let shares = network::sharing(app).await?;
            format!(
                "Folgt {peers}, teilt {}",
                if shares { "mit" } else { "nicht" }
            )
        }
        "plugins" => match app.store.plugins().await?.len() {
            0 => "Keine".into(),
            n => format!("{n} installiert"),
        },
        _ => String::new(),
    })
}

/// Without a key: the list, and beside it the first area where there is room for both.
async fn show(app: &App, me: Profile, key: &str, saved: bool) -> Result<Html<String>> {
    let feed = feeds::address(app, &me, "me");
    let person = Person::load(app, me).await?;
    let list = key.is_empty();
    let sample = wall::first(app, &person).await?;
    let mut page = Page::section("Einstellungen", if list { "wand" } else { key }, &person)
        .lit(&person, sample.first().and_then(|t| t.p.paper()));
    // The others have their own addresses.
    let open = page
        .sections
        .iter()
        .find(|s| s.current && s.href.starts_with("/einstellungen/"))
        .ok_or(AppError::NotFound)?;
    let (section, label) = (open.key, open.label);
    if list {
        page.back = None;
        for s in &mut page.sections {
            s.about = standing(app, &person, s.key).await?;
        }
    } else {
        page.title = label.into();
    }
    let world = World::load(app, Some(person.profile.id)).await?;
    let s = person.profile.settings.clone();
    let today = Utc::now().with_timezone(&app.config.tz).date_naive();
    html(&SettingsPage {
        similar: person
            .taste
            .compares()
            .then(|| Why::new(&person, SIMILAR, "Ähnliche Events".into())),
        ears: ears(app, &person).await?,
        leanings: leanings(&person),
        page,
        section: section.into(),
        label,
        sample,
        hidden: mutes::hidden(&world, &person),
        cities: s.elsewhere.iter().map(|c| city_line(c, today)).collect(),
        saved,
        place_unknown: !s.place.is_empty() && s.lat.is_none(),
        mail: app.mailer.is_some(),
        s,
        feed,
    })
}

/// Every section sends only its own fields.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SettingsForm {
    section: String,
    place: String,
    radius_km: Option<f64>,
    theme: String,
    text: String,
    quiet: String,
    invite_to: String,
    suggest: Option<String>,
    remind: Option<String>,
    weekly_cap: Option<i64>,
}

async fn apply(app: &App, me: &mut Profile, f: SettingsForm) -> Result<()> {
    let s = &mut me.settings;
    match f.section.as_str() {
        "wand" => {
            let place = f.place.trim().chars().take(120).collect::<String>();
            if place != s.place || s.lat.is_none() {
                let found = geocode::look(app, &place).await;
                let point = found.as_ref().map(|p| p.at);
                // Coordinates from the environment stay until the first place is found.
                if point.is_some() || !s.place.is_empty() {
                    (s.lat, s.lon) = (point.map(|p| p.lat), point.map(|p| p.lon));
                    (s.city, s.state, s.country) = Default::default();
                }
                if let Some(found) = found {
                    whereabouts::settle(s, found);
                }
                s.place = place;
            }
            s.radius_km = f.radius_km.unwrap_or(s.radius_km).clamp(1.0, 200.0);
        }
        "ansicht" => {
            let pick = |v: String, all: &[&str], old: &str| {
                if all.contains(&v.as_str()) {
                    v
                } else {
                    old.to_owned()
                }
            };
            s.theme = pick(f.theme, &["auto", "tag", "nacht"], &s.theme);
            s.text = pick(f.text, &["s", "m", "l"], &s.text);
            s.quiet = !f.quiet.is_empty();
        }
        "kalender" => {
            s.remind = f.remind.is_some();
            if app.mailer.is_none() {
                // The form had nothing else, so the rest stays as it is.
                return Ok(());
            }
            let mail = f.invite_to.trim().to_owned();
            if !mail.is_empty()
                && !(mail.contains('@') && mail.len() < 200 && !mail.contains(char::is_whitespace))
            {
                return Err(AppError::Invalid(
                    "Die Kalender-Adresse sieht nicht wie eine E-Mail-Adresse aus.".into(),
                ));
            }
            s.invite_to = mail;
            s.suggest = f.suggest.is_some();
            s.weekly_cap = f.weekly_cap.unwrap_or(s.weekly_cap).clamp(0, 50);
            let door = Community::load(app).await?.door(app);
            if !me.settings.invite_to.is_empty() && community::invite_to(door, me).is_none() {
                return Err(AppError::Invalid(
                    "Bestätige die Adresse zuerst unter Einstellungen, Konto. So kann hier niemand anderen Leuten Einladungen schicken.".into(),
                ));
            }
        }
        _ => {}
    }
    Ok(())
}

pub async fn save_settings(
    State(app): State<App>,
    Me(mut me): Me,
    Path(section): Path<String>,
    Form(mut f): Form<SettingsForm>,
) -> Result<Redirect> {
    if !["wand", "ansicht", "kalender"].contains(&section.as_str()) {
        return Err(AppError::NotFound);
    }
    f.section.clone_from(&section);
    apply(&app, &mut me, f).await?;
    app.store.save_settings(me.id, &me.settings).await?;
    Ok(Redirect::to(&format!(
        "/einstellungen/{section}?gespeichert=1"
    )))
}

/// Another city to look at.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct CityForm {
    name: String,
    radius_km: Option<f64>,
    /// Empty fields arrive as empty text.
    from: String,
    until: String,
    /// Sent from the wall: show me what is on there.
    hin: Option<u8>,
}

/// The same name again changes it.
pub async fn add_city(
    State(app): State<App>,
    Me(mut me): Me,
    headers: HeaderMap,
    Form(f): Form<CityForm>,
) -> Result<Redirect> {
    let wrong = |s: &str| AppError::Invalid(s.into());
    let key = slug(&f.name);
    if key.is_empty() {
        return Err(wrong("Welche Stadt?"));
    }
    let there = format!("/?stadt={key}");
    let today = Utc::now().with_timezone(&app.config.tz).date_naive();
    if f.hin.is_some() {
        if key == slug(&me.settings.city) {
            return Ok(Redirect::to("/"));
        }
        let mut cities = me.settings.elsewhere.iter();
        // Going there does not change what they said about it.
        if cities.any(|c| slug(&c.name) == key && !c.over(today)) {
            return Ok(Redirect::to(&there));
        }
    }
    let world = World::load(&app, Some(me.id)).await?;
    let cities = &mut me.settings.elsewhere;
    let old = cities.iter().position(|c| slug(&c.name) == key);
    if old.is_none() && cities.len() >= City::MOST {
        return Err(wrong(
            "Mehr als zwölf Städte passen nicht. Entferne zuerst eine.",
        ));
    }
    let at = match old {
        Some(i) => (cities[i].lat, cities[i].lon),
        None => match world.city(&key) {
            Some(c) => (c.lat, c.lon),
            None => geocode::find(&app, f.name.trim())
                .await
                .map(|p| (p.lat, p.lon))
                .ok_or_else(|| wrong("Diese Stadt haben wir nicht gefunden."))?,
        },
    };
    let city = City {
        name: f.name,
        lat: at.0,
        lon: at.1,
        radius_km: f.radius_km.unwrap_or(CITY_RADIUS_KM),
        from: f.from.parse().ok(),
        until: f.until.parse().ok(),
    };
    let city = city.checked().ok_or_else(|| wrong("Welche Stadt?"))?;
    match old {
        Some(i) => cities[i] = city,
        None => cities.push(city),
    }
    app.store.save_settings(me.id, &me.settings).await?;
    // From the page of a club there, people want to see what else there is.
    let from_venue = return_path(&headers, "").starts_with("/ort/");
    Ok(Redirect::to(&if from_venue || f.hin.is_some() {
        there
    } else {
        "/einstellungen/wand#staedte".into()
    }))
}

pub async fn remove_city(
    State(app): State<App>,
    Me(mut me): Me,
    Form(f): Form<CityForm>,
) -> Result<Redirect> {
    me.settings.elsewhere.retain(|c| c.name != f.name);
    app.store.save_settings(me.id, &me.settings).await?;
    Ok(Redirect::to("/einstellungen/wand#staedte"))
}

#[derive(Template)]
#[template(path = "pages/start.html")]
struct StartPage {
    page: Page,
    step: u8,
    s: Settings,
    place_unknown: bool,
    /// Venue, followed, distance, how reading goes.
    venues: Vec<(Venue, bool, String, &'static str)>,
    following: usize,
    mail: bool,
    curator: bool,
    feed: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Step {
    schritt: u8,
}

pub async fn start(
    State(app): State<App>,
    Me(me): Me,
    Query(q): Query<Step>,
) -> Result<Html<String>> {
    let feed = feeds::address(&app, &me, "me");
    let person = Person::load(&app, me).await?;
    let channels = app.store.channels().await?;
    let mut venues: Vec<_> = app
        .store
        .venues()
        .await?
        .into_iter()
        .map(|v| {
            let km = person.km(Some(&v));
            (
                km.unwrap_or(f64::MAX),
                v,
                km.map(labels::distance).unwrap_or_default(),
            )
        })
        .collect();
    venues.sort_by(|a, b| a.0.total_cmp(&b.0));
    let s = person.profile.settings.clone();
    html(&StartPage {
        page: Page {
            bare: true,
            ..Page::new("Los geht’s", "", &person)
        },
        step: q.schritt.clamp(1, 3),
        place_unknown: !s.place.is_empty() && s.lat.is_none(),
        venues: venues
            .into_iter()
            .take(30)
            .map(|(_, v, d)| {
                let on = person.follows.venues.contains(&v.id);
                let state = super::venues::state(&app, &channels, &v.id);
                (v, on, d, state)
            })
            .collect(),
        following: person.follows.venues.len(),
        mail: app.mailer.is_some(),
        curator: person.profile.role >= Role::Curator,
        s,
        feed,
    })
}

pub async fn save_start(
    State(app): State<App>,
    Me(mut me): Me,
    Form(mut f): Form<SettingsForm>,
) -> Result<Redirect> {
    let last = f.section == "kalender";
    // Nobody is asked about it here, so it stays.
    f.remind = me.settings.remind.then(|| "on".into());
    apply(&app, &mut me, f).await?;
    me.settings.started |= last;
    app.store.save_settings(me.id, &me.settings).await?;
    Ok(Redirect::to(if last { "/" } else { "/start?schritt=2" }))
}
