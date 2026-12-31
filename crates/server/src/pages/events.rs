//! One event, answering it, and artists.

use super::artists::Elsewhere;
use super::back::Back;
use super::friends::Watched;
use super::genres::Trimming;
use super::kin::Kin;
use super::museums::Seen;
use super::mutes::{self, Hidden};
use super::venues::Look;
use super::{html, links, return_path, Page};
use crate::auth::{Curator, Me};
use crate::error::{AppError, Result};
use crate::labels;
use crate::listen::Play;
use crate::opening::Opening;
use crate::plugins::{self, Band};
use crate::present::{Line, Person, Presenter, Size, Ticket, World};
use crate::preview::Art;
use crate::share::{self, Share};
use crate::taste::{self, Teller, Trade};
use crate::App;
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::{Form, Json};
use chrono_tz::Tz;
use happenings_core::look::{self, Face};
use happenings_core::{matching, Answer, SchemaType};
use happenings_poster::Format;
use happenings_store::{EventRow, Role, Wears};
use serde::{Deserialize, Serialize};

/// Events offered as the same, at most.
const TWINS: usize = 6;

/// Times and price as a row of tiles: (label, value).
#[derive(Default)]
pub struct Facts(pub Vec<(&'static str, String)>);

impl Facts {
    pub fn of(e: &EventRow, tz: Tz) -> Facts {
        let time = |t| labels::time(t, tz);
        let mut f = Vec::new();
        if e.is_run() {
            f.push(("Von", labels::date(e.start_date, tz)));
            f.push(("Bis", labels::date(e.ends(), tz)));
        } else if !e.all_day {
            f.extend(e.door_time.map(|t| ("Einlass", time(t))));
            f.push(("Beginn", time(e.start_date)));
            f.extend(e.end_date.map(|t| ("Ende", time(t))));
        }
        f.extend(e.price.clone().map(|p| ("Eintritt", p)));
        Facts(f)
    }

    /// Does a sheet beside them say it all?
    pub fn on_the_sheet(&self) -> bool {
        let known = |f: &(&str, String)| matches!(f.0, "Beginn" | "Eintritt");
        self.0.iter().all(known)
    }

    /// Nothing if the sheet beside it says it all: when it begins and what it costs.
    pub fn beyond_the_sheet(self) -> Facts {
        match self.on_the_sheet() {
            true => Facts(Vec::new()),
            false => self,
        }
    }
}

/// Something that counts for this person, and how much they want it to.
pub struct Why {
    pub text: String,
    /// Empty: not theirs to change.
    pub key: String,
    pub weight: &'static str,
    pub less: bool,
    pub more: bool,
}

impl Why {
    pub fn new(person: &Person, key: &str, text: String) -> Why {
        let w = person.weights.get(key).copied().unwrap_or(1.0);
        Why {
            text,
            weight: match w {
                0.0 => "Zählt nicht mehr",
                w if w > 1.0 => "Zählt doppelt",
                _ => "Zählt normal",
            },
            less: w == 0.0,
            more: w > 1.0,
            key: if key == "far" { "" } else { key }.to_owned(),
        }
    }
}

struct Source {
    name: String,
    href: Option<String>,
    how: String,
    when: String,
    /// What comes next, for the event's own page.
    next: String,
    /// The observation, if it can be taken out of this event.
    apart: Option<i64>,
}

/// Another event of that day at that place.
struct Twin {
    id: i64,
    title: String,
    when: String,
}

#[derive(Template)]
#[template(path = "pages/event.html")]
struct EventPage {
    page: Page,
    /// Who plays when, if its page says so. `back.acts` are then those it leaves out.
    floors: Vec<super::lineup::Floor>,
    ticket: Ticket,
    event: EventRow,
    facts: Facts,
    reasons: Vec<Why>,
    /// Where to send how much a reason counts.
    weigh: String,
    sources: Vec<Source>,
    share: Share,
    bands: Vec<Band>,
    /// From the event itself or from its own page, whichever says more.
    text: Option<String>,
    genres: Vec<String>,
    /// Who plays, what else is on that day and at that place.
    back: Back,
    /// "7 gehen hin", "Jana geht hin", or empty.
    company: String,
    /// What others learn of their yes to this event, if anything.
    watched: Option<Watched>,
    /// How many sources tell of it.
    merged: usize,
    /// Entered by this person, so they may change it.
    mine: bool,
    hidden: Option<Hidden>,
    /// Bought or not. `None` if it does not take a ticket.
    bought: Option<bool>,
    /// Rounds of the sale: when, how it works, over.
    sales: Vec<(String, Option<String>, bool)>,
    /// It is over. Was this person there?
    been: Option<bool>,
    /// How it was, if they said so.
    liked: Option<bool>,
    /// Whom they saw there, if it is over.
    saw: Vec<(i64, String, bool)>,
    /// For exhibitions: seen, and liked.
    seen: Option<Seen>,
    /// When its house is open, if it is an exhibition.
    opening: Option<Opening>,
    /// The picture its page offers, if it is an exhibition.
    art: Option<Art>,
    /// For curators only: may its page be read again, or is that under way?
    reread: Option<bool>,
    /// For curators only: what it may be the same as.
    twins: Vec<Twin>,
    /// For curators only.
    trimming: Option<Trimming>,
    /// For curators only.
    dress: Option<Dress>,
}

/// The form for a look of its own.
struct Dress {
    sample: Ticket,
    /// Starts with what the sheet wears now.
    look: Look,
    /// Whose look that is, in words.
    state: String,
    own: bool,
    motifs: Motifs,
}

/// Which motif the form shows as chosen.
struct Motifs {
    /// `None`: nothing was made after a poster.
    printed: Option<bool>,
    made: bool,
    none: bool,
    /// The value for a motif we make up.
    throw: String,
}

/// What there is to read about an event, from itself or from its own page: what a model found
/// there, or what the page offers for links to it.
#[derive(Default)]
pub struct Told {
    pub text: Option<String>,
    /// As its page names them, or as the text says in plain words.
    pub genres: Vec<String>,
    source: Option<Source>,
    /// Who among the artists brought the genres, if the event names none.
    pub from: Vec<(i64, Teller)>,
    /// The series whose other dates name the genres, if nobody else does.
    pub series: Option<String>,
    /// Somebody here chose the genres (ADR 0055).
    pub by_hand: bool,
}

/// How far the reading of the event's own page is.
struct Reading {
    source: Source,
    /// It is read, or has its turn in a moment.
    busy: bool,
    /// Not if it is over, private or made up.
    offered: bool,
}

impl Reading {
    /// `None` if there is no page to read, or it never was.
    async fn of(app: &App, event: &EventRow) -> Result<Option<Reading>> {
        let Some(url) = event.url.as_deref().and_then(happenings_core::web_url) else {
            return Ok(None);
        };
        let now = chrono::Utc::now();
        let offered = app.store.has_page(event.id, now).await?;
        let known = app.store.research(event.id).await?;
        let known = known.filter(|r| Some(&r.url) == event.url.as_ref());
        if known.is_none() && !offered {
            return Ok(None);
        }
        let running = app.researching.running().iter().any(|j| j.0 == event.id);
        let (mut how, mut next) = (vec!["Eventseite".to_owned()], String::new());
        let when;
        let soon = |at| match at <= now {
            true => "ist gleich dran".to_owned(),
            false => format!("wieder {}", labels::moment(at, false, app.config.tz)),
        };
        let mut busy = running;
        match &known {
            None => {
                when = "noch nicht gelesen".into();
                next = soon(now);
                busy = true;
            }
            Some(r) => {
                busy |= offered && r.next_at <= now && (r.again || r.state == "waiting");
                let again = r.again
                    || r.late
                    || event.kind() == SchemaType::Festival
                    || r.poster.is_empty();
                match r.state.as_str() {
                    "done" => {
                        when = format!("gelesen {}", labels::ago(r.changed_at));
                        how.extend(r.model.as_ref().map(|m| format!("Sprachmodell ({m})")));
                        how.extend(r.via.as_ref().map(|v| format!("über {v}")));
                        let names = r.lineup.lines().count();
                        if names > 0 {
                            how.push(labels::count(names, "Name", "Namen"));
                        }
                        if r.details().slots.iter().any(|s| s.start.is_some()) {
                            how.push("mit Uhrzeiten".into());
                        }
                        if offered && again {
                            next = soon(r.next_at);
                        }
                    }
                    "failed" => {
                        when = format!("nicht gelesen, versucht {}", labels::ago(r.changed_at))
                    }
                    _ => {
                        when = "noch nicht gelesen".into();
                        if offered {
                            next = soon(r.next_at);
                        }
                    }
                }
                if !r.note.is_empty() {
                    how.push(r.note.clone());
                }
            }
        }
        if running {
            next = "wird gerade gelesen".into();
        }
        let host = url::Url::parse(&url).ok();
        let name = host.and_then(|u| u.host_str().map(str::to_owned));
        Ok(Some(Reading {
            source: Source {
                name: name.unwrap_or_else(|| url.clone()),
                href: Some(url),
                how: how.join(", "),
                when,
                next,
                apart: None,
            },
            busy,
            offered,
        }))
    }
}

/// Reads the event's own page once more.
pub async fn read_again(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
) -> Result<Redirect> {
    let now = chrono::Utc::now();
    if !app.store.has_page(id, now).await? {
        return Err(AppError::NotFound);
    }
    app.store.read_again(id, now).await?;
    Ok(Redirect::to(&format!("/event/{id}#quelle")))
}

pub async fn told(app: &App, event: &EventRow) -> Result<Told> {
    let mut told = own_words(app, event).await?;
    if let Some(said) = app.store.event_genres().await?.remove(&event.id) {
        told.genres = said.lines().map(str::to_owned).collect();
        told.by_hand = true;
        return Ok(told);
    }
    if taste::bare(&told.genres) && !event.artists.is_empty() {
        let ids: Vec<i64> = event.artists.iter().map(|a| a.id).collect();
        let known = Trade::known(app, Some(&ids)).await?;
        let (genres, who) = taste::inherited(event.kind(), ids, &known);
        if !genres.is_empty() {
            told.genres = genres;
            told.from = who.into_iter().map(|a| (a, known[&a].from)).collect();
        }
    }
    if taste::bare(&told.genres) {
        let series = app.series.now();
        let known = series.genres(taste::houses(event), &event.title, event.kind());
        if let Some((genres, words)) = known {
            told.genres = genres;
            told.series = Some(words);
        }
    }
    Ok(told)
}

async fn own_words(app: &App, event: &EventRow) -> Result<Told> {
    let mut told = Told {
        text: event.description.clone(),
        genres: Vec::new(),
        source: None,
        from: Vec::new(),
        series: None,
        by_hand: false,
    };
    let plain = |text: &Option<String>| {
        let text = text.as_deref().unwrap_or_default();
        crate::genres::printed(event.kind(), &format!("{}. {text}", event.title))
    };
    let length = |t: &Option<String>| t.as_ref().map_or(0, |t| t.chars().count());
    let page = |source: &str, how: String, read| {
        let link = happenings_core::web_url(source);
        let host = link.as_deref().and_then(|u| url::Url::parse(u).ok());
        Source {
            name: host
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_else(|| source.to_owned()),
            href: link,
            how,
            when: format!("gelesen {}", labels::ago(read)),
            next: String::new(),
            apart: None,
        }
    };
    if event.kind() == SchemaType::ExhibitionEvent {
        let known = app.store.previews(Some(event.id)).await?.remove(&event.id);
        if let Some(p) = known {
            let text = Some(p.text).filter(|t| !t.is_empty());
            if length(&text) > length(&told.text) {
                told.source = Some(page(&p.url, "Eventseite".into(), p.changed_at));
                told.text = text;
            }
        }
    }
    let found = app.store.research(event.id).await?;
    let Some(r) = found.filter(|r| r.state == "done" && Some(&r.url) == event.url.as_ref()) else {
        told.genres = plain(&told.text);
        return Ok(told);
    };
    let longer = length(&r.description) > length(&told.text);
    told.genres = r.genres.lines().map(str::to_owned).collect();
    if longer {
        told.text = r.description;
    }
    if told.genres.is_empty() {
        told.genres = plain(&told.text);
    }
    Ok(told)
}

pub async fn show(State(app): State<App>, Me(me): Me, Path(id): Path<i64>) -> Result<Response> {
    let Some(event) = app.store.event_for(id, me.id).await? else {
        // It may have turned out to be the same as another one.
        let now = app.store.merged_into(id).await?.ok_or(AppError::NotFound)?;
        return Ok(Redirect::temporary(&format!("/event/{now}")).into_response());
    };
    let curates = me.role >= Role::Curator;
    let world = World::load(&app, Some(me.id)).await?;
    let person = Person::load(&app, me.clone()).await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: None,
    };
    let venue = world.place(&event).cloned().unwrap_or_default();
    let mut reasons: Vec<Why> = Vec::new();
    for r in person.reasons(&event, Some(&venue)) {
        let text = person.because(&event, &r);
        // Several friends without names read the same: then none can be turned down here.
        match reasons.iter_mut().find(|w| w.text == text) {
            Some(same) => same.key.clear(),
            None => reasons.push(Why::new(&person, &r.key, text)),
        }
    }
    let mut sources: Vec<Source> = app
        .store
        .observations(id)
        .await?
        .into_iter()
        .enumerate()
        .map(|(i, o)| {
            let link = happenings_core::web_url(&o.source);
            let host = link
                .as_deref()
                .and_then(|u| url::Url::parse(u).ok())
                .and_then(|u| u.host_str().map(str::to_owned));
            Source {
                name: host.unwrap_or(o.source),
                href: link,
                how: {
                    let mut how = labels::extractor(&o.extractor).to_owned();
                    if let Some(model) = &o.model {
                        how.push_str(&format!(" ({model})"));
                    }
                    if let Some(peer) = &o.via {
                        how.push_str(&format!(", über {peer}"));
                    }
                    how
                },
                when: format!("gelesen {}", labels::ago(o.observed_at)),
                next: String::new(),
                apart: (curates && i > 0).then_some(o.id),
            }
        })
        .collect();
    let merged = sources.len();
    let Told {
        text,
        genres,
        source,
        from,
        series,
        by_hand,
    } = told(&app, &event).await?;
    sources.extend(source);
    let reading = Reading::of(&app, &event).await?;
    let reread = curates.then(|| reading.as_ref().filter(|r| r.offered).map(|r| r.busy));
    let reread = reread.flatten();
    sources.extend(reading.map(|r| r.source));
    let of = from.iter().filter_map(|(id, _)| {
        let a = event.artists.iter().find(|a| a.id == *id)?;
        Some((a.id, a.name.clone()))
    });
    let trimming = curates.then(|| Trimming {
        action: format!("/event/{id}/genres"),
        genres: genres.clone(),
        by_hand,
        of: of.collect(),
    });
    if by_hand {
        sources.push(Source {
            name: "Von Hand".into(),
            href: None,
            how: "Genres".into(),
            when: String::new(),
            next: String::new(),
            apart: None,
        });
    }
    for a in &event.artists {
        let Some((_, from)) = from.iter().find(|f| f.0 == a.id) else {
            continue;
        };
        let (name, href, read) = match from {
            Teller::MusicBrainz => {
                let m = app.store.artist_match(a.id).await?.unwrap_or_default();
                let href = m.mbid.as_deref().map(super::artists::address_of);
                ("MusicBrainz".to_owned(), href, Some(m.changed_at))
            }
            Teller::Web => {
                let p = app.store.artist_profile(a.id).await?.unwrap_or_default();
                let page = p.sources.lines().next().map(str::to_owned);
                let name = page.as_deref().map(super::artists::link_name);
                (name.unwrap_or_default(), page, Some(p.changed_at))
            }
            Teller::Person => ("Von Hand".to_owned(), None, None),
            Teller::Evenings => ("Andere Events hier".to_owned(), None, None),
        };
        sources.push(Source {
            name,
            href,
            how: format!("Genre von {}", a.name),
            when: read
                .map(|t| format!("gelesen {}", labels::ago(t)))
                .unwrap_or_default(),
            next: String::new(),
            apart: None,
        });
    }
    sources.extend(series.map(|words| Source {
        name: "Andere Termine der Reihe".into(),
        href: None,
        how: format!("Genre von „{words}“"),
        when: String::new(),
        next: String::new(),
        apart: None,
    }));
    let mut twins: Vec<&EventRow> = world
        .events
        .iter()
        .filter(|e| curates && e.id != id && e.venue_id == event.venue_id)
        .filter(|e| !e.private() && !event.private() && e.is_run() == event.is_run())
        .filter(|e| {
            let day = |e: &EventRow| (e.start_date, e.all_day);
            e.is_run() || matching::same_day(day(e), day(&event))
        })
        .collect();
    let alike = |e: &EventRow| matching::similarity(&e.title, &event.title);
    twins.sort_by(|a, b| alike(b).total_cmp(&alike(a)));
    let twins = twins
        .into_iter()
        .take(TWINS)
        .map(|e| Twin {
            id: e.id,
            title: e.title.clone(),
            when: match e.all_day || e.is_run() {
                true => labels::date(e.start_date, app.config.tz),
                false => labels::time(e.start_date, app.config.tz),
            },
        })
        .collect();
    let now = chrono::Utc::now();
    // An exhibition is seen, not played: see `seen`.
    let exhibition = event.kind() == SchemaType::ExhibitionEvent;
    let been = if event.ends() < now && !event.cancelled() && !exhibition {
        let been = app.store.been(me.id, now).await?;
        Some(been.iter().any(|e| e.id == id))
    } else {
        None
    };
    let mut ticket = show.ticket(&event, Size::A4);
    ticket.why = None; // The page below tells the whole story.
    let dress = (person.profile.role >= Role::Curator).then(|| {
        let mut sample = show.ticket(&event, Size::A6);
        sample.p.id = 0;
        let worn = event.look(Some(&venue), None);
        let own = matches!(worn, Some((Wears::Own, _)));
        let state = match worn {
            Some((Wears::Own, _)) => "Dieses Event hat ein eigenes Aussehen.".to_owned(),
            Some((Wears::Poster, _)) if event.motif.is_some() => {
                "Farben und Schrift sind an das Originalplakat angelehnt.".to_owned()
            }
            Some((Wears::Poster, _)) => {
                "Farben, Schrift und Formen sind an das Originalplakat angelehnt.".to_owned()
            }
            Some((Wears::Picture, _)) => "Die Farbe kommt aus dem Bild der Ausstellung.".to_owned(),
            Some((Wears::Artist(name), _)) => format!("Gerade wie {name}."),
            Some((Wears::Venue, _)) => format!("Gerade wie {}.", venue.name),
            None => "Gerade das Hausplakat.".to_owned(),
        };
        let look = match worn {
            Some((_, (paper, ink, face))) => Look::of(Some(paper), ink, face),
            None => {
                // Starts with the house poster, so that saving another motif keeps its colours.
                let mut house = happenings_poster::Poster::default();
                house.dress(None, event.kind().stock());
                Look::of(Some(&house.paper), Some(&house.ink), None)
            }
        };
        let made = event.motif.as_deref().filter(|m| *m != "-");
        // While nobody has chosen, a poster found later may still come.
        let throw = match (event.printed(), made) {
            (_, Some(n)) => n.to_owned(),
            (true, None) => "0".to_owned(),
            (false, None) => String::new(),
        };
        let motifs = Motifs {
            made: made.is_some() || (event.motif.is_none() && !event.printed()),
            none: event.motif.as_deref() == Some("-"),
            printed: event.printed().then(|| event.motif.is_none()),
            throw,
        };
        Dress {
            sample,
            look,
            state,
            own: own || event.motif.is_some(),
            motifs,
        }
    });
    let (paper, ink, face) = match event.look(Some(&venue), None) {
        Some((_, (paper, ink, face))) => (Some(paper), ink, face),
        None => (None, None, None),
    };
    let art = match exhibition && !person.profile.settings.quiet {
        true => {
            let known = app.store.previews(Some(id)).await?;
            Art::of(&event, known.get(&id))
        }
        false => None,
    };
    let opening = (exhibition && !event.cancelled() && event.ends() > now)
        .then(|| Opening::of(&venue, now, app.config.tz))
        .flatten();
    let read = app.store.research(id).await?;
    let read = read.filter(|r| r.state == "done" && Some(&r.url) == event.url.as_ref());
    let mut slots = read.map(|r| r.details().slots).unwrap_or_default();
    // The page goes on printing names that were corrected or removed here (ADR 0073).
    let printed: Vec<String> = slots
        .iter()
        .map(|s| matching::without_instrument(&s.name).to_owned())
        .collect();
    let corrected = app.store.corrected(&printed).await?;
    slots.retain_mut(|s| {
        match corrected.get(&matching::without_instrument(&s.name).to_lowercase()) {
            Some(Some(name)) => {
                s.name = name.clone();
                true
            }
            Some(None) => false,
            None => true,
        }
    });
    let (venues, artists) = (&person.follows.venues, &person.follows.artists);
    let (mut floors, on) = super::lineup::floors(&event, slots, venues, artists, app.config.tz);
    let mut back = Back::of(&app, &show, &event).await?;
    if !floors.is_empty() {
        back.acts.retain(|a| !on.contains(&a.id));
        back.people = "Außerdem";
    }
    let bill: Vec<i64> = event.artists.iter().map(|a| a.id).collect();
    let heard = app.store.artist_addresses(&bill).await?;
    let play = |id: i64| Play::of(heard.iter().filter(|h| h.0 == id).map(|h| h.1.as_str()));
    for a in &mut back.acts {
        a.play = play(a.id);
    }
    for s in floors.iter_mut().flat_map(|f| &mut f.sets) {
        s.play = s.artist.and_then(play);
    }
    Ok(html(&EventPage {
        floors,
        opening,
        art,
        twins,
        page: match exhibition {
            true => Page::new(event.title.clone(), "museen", &person).back("/museen", "Museen"),
            false => Page::new(event.title.clone(), "aktuell", &person).back("/", "Aktuell"),
        }
        .of(&person, paper, ink, face),
        back,
        ticket,
        facts: Facts::of(&event, app.config.tz).beyond_the_sheet(),
        reasons,
        weigh: format!("/event/{id}/gewicht"),
        sources,
        share: share::link(&app, &event, &venue).await?,
        bands: plugins::bands(&app, id).await?,
        text,
        genres,
        trimming,
        company: person.who_goes(&event).unwrap_or_default(),
        watched: super::friends::watched(&app, &person.profile, &event).await?,
        merged,
        mine: app.store.is_theirs(&event, me.id).await?,
        sales: event
            .sales
            .iter()
            .map(|s| {
                let when = labels::sale(s, now, app.config.tz);
                (when, s.note.clone(), s.over(now))
            })
            .collect(),
        reread,
        saw: event
            .artists
            .iter()
            .map(|a| {
                let seen = person.saw.contains(&(event.id, a.id));
                (a.id, a.name.clone(), seen)
            })
            .collect(),
        been,
        liked: person.seen.get(&event.id).copied().flatten(),
        bought: person.ticket(&event),
        seen: (exhibition && event.start_date <= now).then(|| Seen::of(&person, event.id)),
        hidden: person.muted(&event).and_then(|m| {
            let all = mutes::hidden(&world, &person);
            all.into_iter().find(|h| h.id == m.id)
        }),
        dress,
        event,
    })?
    .into_response())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Picture {
    format: String,
}

/// The poster as a picture, to share it where links do not work.
pub async fn picture(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    Query(q): Query<Picture>,
) -> Result<Response> {
    let event = app
        .store
        .event_for(id, me.id)
        .await?
        .ok_or(AppError::NotFound)?;
    let world = World::load(&app, Some(me.id)).await?;
    let venue = world.place(&event).cloned().unwrap_or_default();
    let poster = share::poster(&event, &venue, app.config.tz);
    let format = match q.format.as_str() {
        "quer" => Format::Wide,
        _ => Format::Story,
    };
    let png = tokio::task::spawn_blocking(move || happenings_poster::png(&poster, format))
        .await?
        .ok_or(AppError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "private, max-age=600"),
        ],
        png,
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct AnswerForm {
    answer: String,
    /// `a4`, `a5`, `a6` or `line`: which component to send back.
    #[serde(default)]
    size: String,
}

#[derive(Serialize)]
struct Answered {
    html: String,
    toast: &'static str,
    going: usize,
}

/// Buttons are plain form buttons. With JavaScript the answer is the new state of the same
/// component, so there is one template and one truth about what a ticket looks like.
pub async fn answer(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Form(f): Form<AnswerForm>,
) -> Result<Response> {
    let answer: Answer = f
        .answer
        .parse()
        .map_err(|()| AppError::Invalid("Diese Antwort kenne ich nicht.".into()))?;
    let event = app
        .store
        .event_for(id, me.id)
        .await?
        .ok_or(AppError::NotFound)?;
    app.store.answer(me.id, id, answer, "web").await?;
    if headers.get("x-requested-with").is_none() {
        let back = return_path(&headers, "/");
        let back = super::museums::answered(&back, id, answer).unwrap_or(back);
        return Ok(Redirect::to(&back).into_response());
    }
    let mails = app.mailer.is_some() && !me.settings.invite_to.is_empty();
    let world = World::load(&app, Some(me.id)).await?;
    let mut person = Person::load(&app, me).await?;
    // The answer replaces a sheet on the wall of another city, with the distances there.
    let from = return_path(&headers, "/");
    if let Some((_, city)) = from.split_once("stadt=") {
        person.visit(&world, city.split('&').next().unwrap_or_default());
    } else if ["/", "/entdecken", "/wochenende"]
        .contains(&from.split('?').next().unwrap_or_default())
    {
        person.look_around();
    }
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: None,
    };
    let html = match f.size.as_str() {
        "line" => {
            let mut line = show.line(&event);
            if from == format!("/ort/{}", event.venue_id) {
                line.at_home();
            }
            line.render()?
        }
        size => show.ticket(&event, Size::parse(size)).render()?,
    };
    Ok(Json(Answered {
        html,
        toast: match (answer, mails) {
            (Answer::Yes, true) => "Dabei. Die Einladung geht an deinen Kalender",
            (Answer::Yes, false) => "Dabei",
            (Answer::Maybe, _) => "Vielleicht, steht unter Dabei",
            (Answer::No, _) => "Abgerissen. Ähnliches wird kleiner",
            (Answer::Open, _) => "",
        },
        going: Page::new("", "", &person).going,
    })
    .into_response())
}

/// Whom they saw. The list replaces the one before.
pub async fn saw(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<Redirect> {
    let known = app.store.event_for(id, me.id).await?;
    known.ok_or(AppError::NotFound)?;
    let artists: Vec<i64> = pairs
        .iter()
        .filter(|(key, _)| key == "artist")
        .filter_map(|(_, id)| id.parse().ok())
        .collect();
    app.store.set_saw(me.id, id, &artists).await?;
    Ok(Redirect::to(&format!("/event/{id}#gesehen")))
}

/// "I have a ticket", which also means yes.
pub async fn ticket(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    Form(f): Form<FollowForm>,
) -> Result<Redirect> {
    let known = app.store.event_for(id, me.id).await?;
    known.ok_or(AppError::NotFound)?;
    app.store.set_purchase(me.id, id, f.on == 1).await?;
    if f.on == 1 {
        app.store.answer(me.id, id, Answer::Yes, "web").await?;
    }
    Ok(Redirect::to(&format!("/event/{id}")))
}

#[derive(Deserialize)]
pub struct WeightForm {
    key: String,
    value: f64,
}

impl WeightForm {
    pub async fn save(&self, app: &App, profile: i64) -> Result<()> {
        if self.key.len() <= 80 && [0.0, 1.0, 2.0].contains(&self.value) {
            app.store.set_weight(profile, &self.key, self.value).await?;
        }
        Ok(())
    }
}

pub async fn weight(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    Form(f): Form<WeightForm>,
) -> Result<Redirect> {
    f.save(&app, me.id).await?;
    Ok(Redirect::to(&format!("/event/{id}#warum")))
}

#[derive(Template)]
#[template(path = "pages/artist.html")]
struct ArtistPage {
    page: Page,
    id: i64,
    name: String,
    motif: String,
    follows: bool,
    tickets: Vec<Ticket>,
    rest: Vec<Line>,
    feed: String,
    curator: bool,
    url: Option<String>,
    /// (address, name)
    links: Vec<(String, String)>,
    naming: super::artists::Naming,
    /// For curators, with those we read.
    rows: Vec<links::Link>,
    leaving: Option<links::Leaving>,
    elsewhere: Elsewhere,
    entry: super::artists::Entry,
    portrait: super::profiles::Portrait,
    /// What they do, in a few words.
    trade: String,
    /// For curators only.
    trimming: Option<Trimming>,
    /// Who is like them and plays soon within reach.
    kin: Vec<Kin>,
    /// Its genres come from the pages of their evenings here.
    by_evenings: bool,
    sample: Option<Ticket>,
    look: Look,
}

impl ArtistPage {
    fn path(&self) -> String {
        format!("/kuenstler/{}", self.id)
    }

    /// A page cannot be read: worth seeing at once.
    fn stuck(&self) -> bool {
        self.rows.iter().any(|l| l.trouble.is_some())
    }
}

pub async fn artist(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    Query(wanted): Query<super::artists::Wanted>,
    Query(away): Query<links::Away>,
) -> Result<Html<String>> {
    let artist = app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    let world = World::load(&app, Some(me.id)).await?;
    let feed = super::feeds::address(&app, &me, &format!("kuenstler/{id}"));
    let person = Person::load(&app, me).await?;
    let show = Presenter {
        world: &world,
        person: &person,
        tz: app.config.tz,
        host: Some(id),
    };
    // On their own wall the artist is the paper; the sheets show where they play.
    let dates: Vec<EventRow> = world
        .events
        .iter()
        .filter(|e| e.artists.iter().any(|a| a.id == id))
        .cloned()
        .collect();
    let naming =
        super::artists::naming(&app, id, &artist.name, &wanted.name, &world.events).await?;
    let elsewhere = super::artists::elsewhere(&app, &artist, &dates).await?;
    let touring = app.store.touring().await?;
    let followed = touring.iter().any(|a| a.id == id);
    let mut entry = super::artists::entry(&app, id, &artist.links).await?;
    let leaving = links::leaving_artist(&app, &artist, &away.weg).await?;
    let rows = links::of_artist(&app, &artist, followed).await?;
    // Whoever is looked at is next in line, within the budget.
    app.store.wonder(id, chrono::Utc::now()).await?;
    let portrait = super::profiles::portrait(&app, id).await?;
    if portrait.done {
        let own: Vec<String> = artist
            .links
            .lines()
            .map(super::artists::link_name)
            .collect();
        for l in &portrait.links {
            if !own.contains(&l.1) && !entry.links.iter().any(|(_, name)| *name == l.1) {
                entry.links.push(l.clone());
            }
        }
    }
    let trades = Trade::known(&app, None).await?;
    let kin = super::kin::near(&app, &show, id, &trades, chrono::Utc::now()).await?;
    let known = trades.get(&id);
    let genres = known.map(|t| t.genres.join(", "));
    let from = known.map(|t| t.from);
    let by_hand = app.store.artist_genres(Some(&[id])).await?;
    let by_hand = by_hand.get(&id).is_some_and(|k| k.by_hand.is_some());
    let trimming = Trimming {
        action: format!("/kuenstler/{id}/genres"),
        genres: known.map(|t| t.genres.clone()).unwrap_or_default(),
        by_hand,
        of: Vec::new(),
    };
    let what = Some(&portrait.what).filter(|w| portrait.done && !w.is_empty());
    let trade = match (what, genres) {
        // Its fields say the same and more.
        (Some(what), Some(_)) if from == Some(Teller::Web) => what.clone(),
        // What a page says after the colon was corrected here.
        (Some(what), g) if by_hand => {
            let what = what.split(':').next().unwrap_or_default();
            g.map_or(what.to_owned(), |g| format!("{what}: {g}"))
        }
        (Some(what), Some(g)) if !what.contains(':') => format!("{what}: {g}"),
        (Some(what), _) => what.clone(),
        (None, genres) => genres.unwrap_or_default(),
    };
    let (tickets, rest) = show.wall(dates.iter().collect());
    let sample = world
        .events
        .iter()
        .find(|e| e.artists.iter().any(|a| a.id == id))
        .map(|e| {
            let own = Presenter { host: None, ..show };
            let mut t = own.ticket(e, Size::A6);
            t.p.id = 0;
            t
        });
    let look = Look::of(
        artist.paper.as_deref(),
        artist.ink.as_deref(),
        artist.face.as_deref(),
    );
    html(&ArtistPage {
        page: Page::new(artist.name.clone(), "aktuell", &person)
            .of(
                &person,
                artist.paper.as_deref(),
                artist.ink.as_deref(),
                artist.face.as_deref(),
            )
            .lit(&person, tickets.first().and_then(|t| t.p.paper()))
            .back("/", "Aktuell"),
        motif: crate::present::emblem(
            &artist.name,
            artist.paper.as_deref(),
            artist.ink.as_deref(),
            person.profile.settings.quiet,
        ),
        curator: person.profile.role >= Role::Curator,
        url: artist.url,
        naming,
        rows,
        leaving,
        elsewhere,
        entry,
        portrait,
        trade,
        kin,
        trimming: (person.profile.role >= Role::Curator).then_some(trimming),
        by_evenings: from == Some(Teller::Evenings),
        links: artist
            .links
            .lines()
            .map(|l| (l.to_owned(), super::artists::link_name(l)))
            .collect(),
        sample,
        look,
        id,
        name: artist.name,
        follows: person.follows.artists.contains(&id),
        tickets,
        rest: show.lines(rest),
        feed,
    })
}

#[derive(Deserialize)]
pub struct DressForm {
    paper: String,
    ink: String,
    #[serde(default)]
    face: Face,
    /// `website`: take the look from there. `reset`: no colours. `dice`: only another motif.
    #[serde(default)]
    from: String,
    /// See `EventRow::motif`; empty for the first one that suits.
    #[serde(default)]
    motif: String,
}

impl DressForm {
    /// What the form asks for. `website` is where the look can be read from.
    async fn look(
        self,
        app: &App,
        website: Option<&str>,
    ) -> Result<Option<(String, String, Face)>> {
        let look = match self.from.as_str() {
            "reset" => return Ok(None),
            "website" => {
                let website = website.ok_or_else(|| {
                    AppError::Invalid("Trag zuerst die Adresse der Website ein.".into())
                })?;
                let style = crate::style::read(&app.reader, website)
                    .await
                    .map_err(|e| AppError::Invalid(e.to_string()))?;
                let (Some(paper), Some(ink)) = (style.paper, style.ink) else {
                    return Err(AppError::Invalid(
                        "Auf der Website ist keine eigene Farbe zu erkennen. Wähl sie von Hand."
                            .into(),
                    ));
                };
                (paper, ink, style.face)
            }
            _ => (self.paper, self.ink, self.face),
        };
        if !look::is_colour(&look.0) || !look::is_colour(&look.1) {
            return Err(AppError::Invalid(
                "Farben brauchen die Form #rrggbb.".into(),
            ));
        }
        Ok(Some(look))
    }
}

pub async fn dress_artist(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(f): Form<DressForm>,
) -> Result<Redirect> {
    let url = app.store.artist(id).await?.ok_or(AppError::NotFound)?.url;
    let look = f.look(&app, url.as_deref()).await?;
    let look = look
        .as_ref()
        .map(|(paper, ink, face)| (paper.as_str(), ink.as_str(), face.as_str()));
    app.store.dress_artist(id, url.as_deref(), look).await?;
    Ok(Redirect::to(&format!("/kuenstler/{id}#aussehen")))
}

/// A look for this event alone. Artist and venue stay as they are.
pub async fn dress(
    State(app): State<App>,
    _: Curator,
    Path(id): Path<i64>,
    Form(f): Form<DressForm>,
) -> Result<Redirect> {
    let event = app.store.event(id).await?.ok_or(AppError::NotFound)?;
    let number = event.motif.as_deref().and_then(|m| m.parse::<u32>().ok());
    if f.from == "dice" {
        // From the one that is shown while nobody has chosen, or from none to the first.
        let next = match (&event.motif, number) {
            (_, Some(n)) => (n + 1) % 1000,
            (None, _) if event.print().is_none() => 1,
            _ => 0,
        };
        app.store.set_motif(id, &next.to_string()).await?;
        return Ok(Redirect::to(&format!("/event/{id}#aussehen")));
    }
    let motif = match f.motif.as_str() {
        "" => None,
        "-" => Some("-".to_owned()),
        n => n.parse::<u32>().ok().map(|n| n.to_string()),
    };
    let motif = motif.filter(|_| f.from != "reset");
    let look = f.look(&app, event.url.as_deref()).await?;
    let look = look
        .as_ref()
        .map(|(paper, ink, face)| (paper.as_str(), Some(ink.as_str()), Some(face.as_str())));
    app.store.dress_event(id, look, motif.as_deref()).await?;
    Ok(Redirect::to(&format!("/event/{id}#aussehen")))
}

#[derive(Deserialize)]
pub struct FollowForm {
    #[serde(default)]
    pub on: u8,
}

pub async fn follow_artist(
    State(app): State<App>,
    Me(me): Me,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Form(f): Form<FollowForm>,
) -> Result<Redirect> {
    app.store.artist(id).await?.ok_or(AppError::NotFound)?;
    app.store
        .set_follow(me.id, "artist", &id.to_string(), f.on == 1)
        .await?;
    Ok(Redirect::to(&return_path(
        &headers,
        &format!("/kuenstler/{id}"),
    )))
}
