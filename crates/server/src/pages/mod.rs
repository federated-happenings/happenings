//! Routes and what all pages share. One file per area; each page is a struct plus a template.

mod account;
mod agents;
mod app;
mod artists;
mod back;
mod backup;
mod circles;
mod doubles;
mod entry;
mod errands;
mod events;
pub mod feeds;
mod friends;
mod genres;
mod houses;
mod jobs;
pub(crate) mod join;
mod kin;
mod lineup;
mod links;
mod me;
mod members;
mod museums;
pub mod mutes;
mod network;
mod operate;
mod plugins;
mod profiles;
mod push;
mod recipes;
mod scene;
pub mod series;
mod similar;
mod slip;
mod suggest;
mod tips;
pub mod venues;
mod wall;
mod websearch;
mod weekend;

use crate::error::Result;
use crate::present::Person;
use crate::{assets, auth, labels, App};
use askama::Template;
use axum::extract::{DefaultBodyLimit, State};
use axum::middleware;
use axum::response::{Html, Redirect};
use axum::routing::{get, post};
use axum::Router;
use happenings_core::look::{self, Theme};
use happenings_core::Answer;
use happenings_store::Role;

pub fn router(app: App) -> Router {
    let _ = BASE.set(app.config.public_url.clone());
    Router::new()
        .route("/", get(wall::wall))
        .route("/entdecken", get(wall::discover))
        .route("/gebiet", post(wall::look_around))
        .route("/suche", get(wall::search))
        .route("/neu", get(entry::new).post(entry::create))
        .route(
            "/neu/lesen",
            post(entry::read).layer(DefaultBodyLimit::max(entry::MAX_PICTURE)),
        )
        .route(
            "/event/{id}/bearbeiten",
            get(entry::edit).post(entry::change),
        )
        .route("/event/{id}/loeschen", post(entry::delete))
        .route("/event/{id}", get(events::show))
        .route("/event/{id}/genres", post(genres::event))
        .route("/kuenstler/{id}/genres", post(genres::artist))
        .route("/ort/{id}/genres", post(genres::venue))
        .route("/event/{id}/antwort", post(events::answer))
        .route("/museen", get(museums::list))
        .route("/museen/ausstellungen", post(museums::choose))
        .route("/event/{id}/gesehen", post(museums::seen))
        .route("/event/{id}/vorschau.jpg", get(museums::picture))
        .route("/event/{id}/erlebt", post(events::saw))
        .route("/event/{id}/fuer-mich", post(friends::keep))
        .route("/kreise", post(circles::begin))
        .route("/kreise/{id}", get(circles::show).post(circles::change))
        .route(
            "/kreise/beitreten/{code}",
            get(circles::door).post(circles::join),
        )
        .route("/freunde", get(friends::show).post(friends::change))
        .route("/freunde/suchen", post(friends::find))
        .route("/freunde/findbar", post(friends::findable))
        .route("/freunde/mitzaehlen", post(friends::count))
        .route("/freunde/{key}", get(friends::meet).post(friends::ask))
        .route("/event/{id}/ticket", post(events::ticket))
        .route("/event/{id}/ausblenden", post(mutes::hide))
        .route("/staedte", post(me::add_city))
        .route("/staedte/entfernen", post(me::remove_city))
        .route("/ausblenden", post(mutes::add))
        .route("/ausblenden/{id}", post(mutes::change))
        .route("/event/{id}/gewicht", post(events::weight))
        .route("/einstellungen/geschmack/hoeren", post(me::listens))
        .route("/einstellungen/geschmack/gewicht", post(me::weight))
        .route("/event/{id}/aussehen", post(events::dress))
        .route("/kuenstler/neu", get(artists::new).post(artists::create))
        .route("/kuenstler/{id}/lesen", post(artists::read_now))
        .route("/kuenstler/{id}/wer", post(artists::who))
        .route("/kuenstler/{id}/link", post(links::add_to_artist))
        .route(
            "/kuenstler/{id}/link/entfernen",
            post(links::drop_from_artist),
        )
        .route("/ort/{id}/link", post(links::add_to_venue))
        .route("/ort/{id}/link/entfernen", post(links::drop_from_venue))
        .route("/kuenstler/{id}/name", post(artists::rename))
        .route("/kuenstler/{id}/entfernen", post(artists::remove))
        .route("/kuenstler/{id}/recherche", post(profiles::ask))
        .route("/kuenstler/{id}/profil", post(profiles::judge))
        .route("/kuenstler/{id}/auftrag", post(errands::seek))
        .route("/kuenstler/{id}", get(events::artist))
        .route("/kuenstler/{id}/folgen", post(events::follow_artist))
        .route("/kuenstler/{id}/aussehen", post(events::dress_artist))
        .route("/dabei", get(me::going))
        .route("/wochenende", get(weekend::show))
        .route("/einstellungen", get(me::settings))
        .route(
            "/einstellungen/{section}",
            get(me::section).post(me::save_settings),
        )
        // Its name until 0.8. Bookmarks still lead there.
        .route(
            "/mehr",
            get(|| async { Redirect::permanent("/einstellungen") }),
        )
        .route("/start", get(me::start).post(me::save_start))
        .route("/login", get(join::login).post(join::do_login))
        .route("/login/mail", post(join::mail_login))
        .route("/mail/{token}", get(join::ticket).post(join::use_ticket))
        .route("/beitreten", get(join::join).post(join::do_join))
        .route("/ueber", get(join::about))
        .route("/p/{secret}", get(join::enter))
        .route("/konto", get(account::show))
        .route("/konto/name", post(account::rename))
        .route("/konto/email", post(account::email))
        .route("/konto/post", get(account::sent))
        .route("/konto/passkey/entfernen", post(account::remove_passkey))
        .route("/konto/geraet/abmelden", post(account::close_device))
        .route("/konto/abmelden", post(account::sign_out))
        .route(
            "/konto/ueberall-abmelden",
            post(account::sign_out_everywhere),
        )
        .route("/konto/daten.json", get(account::export))
        .route("/konto/mitbringen", post(account::import))
        .route("/konto/loeschen", post(account::leave))
        .route(
            "/passkey/login",
            get(account::ask_login).post(account::use_passkey),
        )
        .route(
            "/passkey/neu",
            get(account::ask_new).post(account::add_passkey),
        )
        .route("/mitglieder", get(members::show))
        .route("/mitglieder/beitreten", post(members::door))
        .route("/mitglieder/einladung", post(members::invite))
        .route(
            "/mitglieder/einladung/{code}/zurueck",
            post(members::withdraw),
        )
        .route("/mitglieder/{id}/rolle", post(members::set_role))
        .route("/orte", get(venues::list))
        .route("/kuenstler", get(scene::artists))
        .route("/reihen", get(series::list))
        .route("/links", get(scene::links))
        .route("/orte/neu", get(venues::new).post(venues::create))
        .route("/orte/nicht-fuer-mich", post(tips::refuse))
        .route("/orte/vorschlagen", post(suggest::suggest))
        .route("/orte/vorschlaege", get(suggest::list))
        .route("/orte/vorschlaege/{id}/ablehnen", post(suggest::decline))
        .route("/ort/{id}", get(venues::show))
        .route("/ort/{id}/folgen", post(venues::follow))
        .route("/ort/{id}/reihe/{words}", get(series::show))
        .route("/ort/{id}/reihe/{words}/folgen", post(series::follow))
        .route("/ort/{id}/aussehen", post(venues::look))
        .route(
            "/ort/{id}/logo",
            post(venues::upload).layer(DefaultBodyLimit::max(venues::MAX_LOGO)),
        )
        .route("/ort/{id}/zeichen.png", get(venues::mark))
        .route("/ort/{id}/lesen", post(venues::read_now))
        .route("/ort/{id}/auftrag", post(errands::commission))
        .route("/ort/{id}/quelle/{channel}", post(venues::rules))
        .route("/ort/{id}/quelle/{channel}/antwort", post(venues::answer))
        .route("/ort/{id}/angaben", post(venues::save))
        .route("/ort/{id}/haeuser", get(houses::show).post(houses::add))
        .route(
            "/ort/{id}/rezept/{channel}",
            get(recipes::show).post(recipes::decide),
        )
        .route("/ort/{id}/haus-entfernen", post(houses::remove))
        .route("/ort/{id}/floors", post(houses::add_floors))
        .route("/event/{id}/haus", post(houses::choose))
        .route("/ort/{id}/entfernen", post(venues::delete))
        .route("/mitteilungen", get(push::show).post(push::choose))
        .route("/mitteilungen/geraet", post(push::add))
        .route("/mitteilungen/geraet/entfernen", post(push::remove))
        .route("/mitteilungen/probe", post(push::sample_now))
        .route("/jobs", get(jobs::show))
        .route("/jobs/nochmal", post(jobs::again))
        .route("/jobs/ki/{id}/zurueck", post(jobs::undo))
        .route("/event/{id}/lesen", post(events::read_again))
        .route("/jobs/{id}/nochmal", post(jobs::once_more))
        .route("/jobs/auftrag/{id}/antwort", post(errands::answer))
        .route("/jobs/auftrag/{id}/zurueck", post(errands::undo))
        .route("/jobs/quelle/{id}/auftrag", post(errands::once_more))
        .route("/doppelt", post(doubles::decide))
        .route("/event/{id}/trennen", post(doubles::separate))
        .route("/betreiben", get(operate::show))
        .route("/sicherung", get(backup::show).post(backup::choose))
        .route("/sicherung/jetzt", post(backup::now))
        .route("/sicherung/schluessel", post(backup::new_key))
        .route("/sicherung/laden", get(backup::download))
        .route("/sicherung/cloud", post(backup::connect))
        .route("/sicherung/cloud/jetzt", post(backup::upload))
        .route("/sicherung/cloud/trennen", post(backup::disconnect))
        .route("/sicherung/link", post(backup::new_link))
        .route("/sicherung/link/aus", post(backup::no_link))
        .route("/sicherung/abholen/{token}", get(backup::fetch))
        .route("/betreiben/angaben", post(operate::save))
        .route("/betreiben/lastfm", post(operate::lastfm))
        .route("/quellen", get(operate::sources))
        .route("/quellen/bilder", post(operate::pictures))
        .route("/betreiben/person", post(members::add))
        .route("/betreiben/person/{id}/entfernen", post(members::remove))
        .route("/app.webmanifest", get(app::manifest))
        .route("/app/{key}", get(app::enter))
        .route("/sw.js", get(app::worker))
        .route("/offline", get(app::offline))
        .route(
            "/favicon.ico",
            get(|| async { Redirect::permanent("/static/favicon.ico") }),
        )
        .route("/event/{id}/bild.png", get(events::picture))
        .route("/plugins", get(plugins::show))
        .route("/plugins/datei", post(plugins::upload))
        .route("/plugins/{name}/installieren", post(plugins::install))
        .route("/plugins/{name}/zustand", post(plugins::change))
        .route("/agenten", get(agents::show))
        .route("/agenten/modell", post(agents::set_model))
        .route("/agenten/modell/testen", post(agents::test_model))
        .route("/agenten/suche", post(websearch::set))
        .route("/agenten/aehnlich", post(similar::set))
        .route("/agenten/auftrag", post(errands::set))
        .route("/agenten/auftrag/testen", post(errands::test))
        .route("/agenten/schluessel", post(agents::set_key))
        .route("/agenten/verleihen", post(agents::lend))
        .route("/agenten/helfer", post(agents::helper))
        .route("/mcp", post(agents::mcp))
        .route(
            "/api/v1/venues",
            get(agents::venues).post(agents::add_venue),
        )
        .route("/api/v1/events", get(agents::events).post(agents::submit))
        .route("/netzwerk", get(network::show))
        .route("/netzwerk/teilen", post(network::share))
        .route("/netzwerk/folgen", post(network::follow))
        .route("/netzwerk/{id}/abgleichen", post(network::sync_now))
        .route("/netzwerk/{id}/entfernen", post(network::remove))
        .route(crate::network::CARD, get(network::card))
        .route(crate::network::RECORDS, get(network::records))
        .route("/feeds/{key}/{file}", get(feeds::me))
        .route("/feeds/{key}/ort/{file}", get(feeds::venue))
        .route("/feeds/{key}/ort/{venue}/reihe/{file}", get(feeds::series))
        .route("/feeds/{key}/kuenstler/{file}", get(feeds::artist))
        .route("/feeds/{key}/art/{file}", get(feeds::kind))
        .route("/static/{*path}", get(assets::serve))
        .route("/healthz", get(health))
        .fallback(|| async { crate::error::AppError::NotFound })
        .layer(middleware::from_fn_with_state(app.clone(), auth::guard))
        .with_state(app)
}

async fn health(State(app): State<App>) -> Result<&'static str> {
    app.store.ping().await?;
    Ok("ok")
}

pub struct MenuItem {
    pub key: &'static str,
    pub href: &'static str,
    pub label: &'static str,
    pub current: bool,
    /// Shows how many events the person goes to.
    pub counts: bool,
    /// Not a place but about the person: sits apart, at the bottom left on a desktop.
    pub apart: bool,
}

/// The areas of the settings: key, address, name. A new one is a line here, an icon in
/// `labels::sign` and, if it lives in `settings.html`, a branch there. The order is the
/// order of the list. The first is open when somebody comes to the settings.
const YOURS: [(&str, &str, &str); 7] = [
    ("wand", "/einstellungen/wand", "Deine Wand"),
    ("geschmack", "/einstellungen/geschmack", "Dein Geschmack"),
    ("freunde", "/freunde", "Leute und Kreise"),
    ("ansicht", "/einstellungen/ansicht", "Darstellung"),
    ("kalender", "/einstellungen/kalender", "Kalender"),
    ("mitteilungen", "/mitteilungen", "Mitteilungen"),
    ("konto", "/konto", "Konto"),
];

/// The same for whoever runs the instance. Who looks after venues sees the first one.
const INSTANCE: [(&str, &str, &str); 8] = [
    ("jobs", "/jobs", "Jobs"),
    ("betreiben", "/betreiben", "Instanz"),
    ("sicherung", "/sicherung", "Sicherung"),
    ("mitglieder", "/mitglieder", "Mitglieder"),
    ("quellen", "/quellen", "Bilder, Doppelte"),
    ("agenten", "/agenten", "Sprachmodell"),
    ("netzwerk", "/netzwerk", "Netzwerk"),
    ("plugins", "/plugins", "Plugins"),
];

/// What belongs to *Szene*: (key, address, name). Anybody can look at the first ones, the others
/// are for curators.
const SCENE: [(&str, &str, &str); 3] = [
    ("orte", "/orte", "Orte"),
    ("kuenstler", "/kuenstler", "Künstler*innen"),
    ("reihen", "/reihen", "Reihen"),
];
const SOURCES: [(&str, &str, &str); 2] = [
    ("links", "/links", "Links"),
    ("vorschlaege", "/orte/vorschlaege", "Vorschläge"),
];

/// One entry in the list beside a page: of the settings, or of *Szene*.
#[derive(Debug, Clone)]
pub struct Section {
    pub key: &'static str,
    pub href: &'static str,
    pub label: &'static str,
    /// Heading of the group that begins here.
    pub group: Option<&'static str>,
    /// How it stands, for the list on a phone.
    pub about: String,
    /// How many there are.
    pub count: Option<usize>,
    pub current: bool,
}

static BASE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The same for all pages and known at the start, so no page has to be told.
fn base() -> &'static str {
    BASE.get().map_or("", String::as_str)
}

/// The frame around every page.
#[derive(Debug, Clone, Default)]
pub struct Page {
    pub title: String,
    /// Public address of the instance, for the preview picture.
    pub base: &'static str,
    /// Which entry of the main menu is current.
    pub nav: &'static str,
    pub theme: String,
    pub text: String,
    pub going: usize,
    /// Looks after venues, so the jobs are in the menu.
    pub curator: bool,
    /// Without menu: login, first start, errors.
    pub bare: bool,
    /// The page belongs to a guest and wears their colours (DESIGN.md, Guests).
    pub guest: Option<Theme>,
    pub face: &'static str,
    /// The colour of the first sheet on the wall behind it, by day and by night.
    pub flood: Option<(String, String)>,
    /// The list of settings or of *Szene*, on every page that belongs to them.
    pub sections: Vec<Section>,
    /// Where "Zurück" leads if there is no history: (address, name).
    pub back: Option<(String, String)>,
}

impl Page {
    pub fn new(title: impl Into<String>, nav: &'static str, person: &Person) -> Page {
        let s = &person.profile.settings;
        Page {
            title: title.into(),
            base: base(),
            nav,
            theme: s.theme.clone(),
            text: s.text.clone(),
            going: person
                .answers
                .values()
                .filter(|a| **a == Answer::Yes)
                .count(),
            curator: person.profile.role >= Role::Curator,
            ..Page::default()
        }
    }

    /// A page of the settings, with their list beside it. `section` is a key of `YOURS` or
    /// `INSTANCE`.
    pub fn section(title: impl Into<String>, section: &str, person: &Person) -> Page {
        let group = |name, all: &'static [(&'static str, &'static str, &'static str)]| {
            all.iter()
                .enumerate()
                .map(move |(i, &(key, href, label))| Section {
                    key,
                    href,
                    label,
                    group: (i == 0).then_some(name),
                    about: String::new(),
                    count: None,
                    current: false,
                })
        };
        let mut sections: Vec<Section> = group("Du", &YOURS).collect();
        let shown = match person.profile.role {
            Role::Admin => INSTANCE.len(),
            Role::Curator => 1,
            _ => 0,
        };
        sections.extend(group("Diese Instanz", &INSTANCE[..shown]));
        for s in &mut sections {
            s.current = s.key == section;
        }
        Page {
            sections,
            ..Page::new(title, "einstellungen", person)
        }
        .back("/einstellungen", "Einstellungen")
    }

    /// A page of *Szene*. Its list is a strip above the page on a phone.
    pub async fn scene(app: &App, title: &str, section: &str, person: &Person) -> Result<Page> {
        let counts = scene::counts(app, person).await?;
        let curator = person.profile.role >= Role::Curator;
        let sources = SOURCES.iter().filter(|_| curator);
        let groups = [
            ("Szene", SCENE.iter().collect::<Vec<_>>()),
            ("Woher es kommt", sources.collect()),
        ];
        let sections = groups.into_iter().flat_map(|(name, all)| {
            let first = all.first().map(|s| s.0);
            all.into_iter().map(move |&(key, href, label)| Section {
                key,
                href,
                label,
                group: (first == Some(key)).then_some(name),
                about: String::new(),
                count: None,
                current: key == section,
            })
        });
        let sections = sections.map(|s| Section {
            count: counts.get(s.key).copied(),
            ..s
        });
        Ok(Page {
            sections: sections.collect(),
            ..Page::new(title, "szene", person)
        })
    }

    /// A page of the settings in the colour of the wall somebody comes from.
    pub async fn settings(
        app: &App,
        title: impl Into<String>,
        section: &str,
        person: &Person,
    ) -> Result<Page> {
        let first = wall::first(app, person).await?;
        let paper = first.first().and_then(|t| t.p.paper());
        let mut page = Page::section(title, section, person).lit(person, paper);
        page.count_questions(app).await?;
        Ok(page)
    }

    /// Says beside *Jobs* how much waits for an answer.
    pub async fn count_questions(&mut self, app: &App) -> Result<()> {
        if let Some(s) = self.sections.iter_mut().find(|s| s.key == "jobs") {
            s.count = Some(jobs::questions(app).await?.len());
        }
        Ok(())
    }

    pub fn bare(title: impl Into<String>) -> Page {
        Page {
            title: title.into(),
            base: base(),
            bare: true,
            ..Page::default()
        }
    }

    /// Dresses the page in the colours of whoever it is about, unless the person wants it quiet.
    pub fn of(
        mut self,
        person: &Person,
        paper: Option<&str>,
        ink: Option<&str>,
        face: Option<&str>,
    ) -> Page {
        self.guest = paper
            .filter(|_| !person.profile.settings.quiet)
            .and_then(|p| look::theme(p, ink));
        self.face = face
            .filter(|_| self.guest.is_some())
            .and_then(|f| f.parse::<look::Face>().ok())
            .unwrap_or_default()
            .as_str();
        self
    }

    /// The wall takes on the colour of what hangs first on it, unless the page
    /// already has colours of its own or the person wants it quiet.
    pub fn lit(mut self, person: &Person, paper: Option<&str>) -> Page {
        self.flood = paper
            .filter(|_| self.guest.is_none() && !person.profile.settings.quiet)
            .filter(|p| look::is_colour(p))
            .map(|p| {
                (
                    look::flood(p, "#ffffff", "#524e47", 0.55),
                    look::flood(p, "#161818", "#b9bebb", 0.15),
                )
            });
        self
    }

    /// Length of the longest word in the title, for headlines that have to fit.
    pub fn word(&self) -> usize {
        look::fit(&self.title).0
    }

    pub fn back(mut self, href: impl Into<String>, name: impl Into<String>) -> Page {
        self.back = Some((href.into(), name.into()));
        self
    }

    pub fn menu(&self) -> Vec<MenuItem> {
        [
            ("aktuell", "/", "Aktuell"),
            ("entdecken", "/entdecken", "Entdecken"),
            ("museen", "/museen", "Museen"),
            ("dabei", "/dabei", "Dabei"),
            ("szene", "/orte", "Szene"),
            ("einstellungen", "/einstellungen", "Einstellungen"),
        ]
        .into_iter()
        .map(|(key, href, label)| MenuItem {
            key,
            href,
            label,
            current: key == self.nav,
            counts: key == "dabei",
            apart: key == "einstellungen",
        })
        .collect()
    }

    pub fn icon(&self, key: &str) -> &'static str {
        labels::sign(key)
    }

    pub fn version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }
}

pub fn html(t: &impl Template) -> Result<Html<String>> {
    Ok(Html(t.render()?))
}

/// "Buchladen Ölberg" becomes `buchladen-oelberg`.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ if !out.ends_with('-') && !out.is_empty() => out.push('-'),
            _ => {}
        }
    }
    out.truncate(60);
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "ort".into()
    } else {
        out.to_owned()
    }
}

/// Forms without JavaScript return to where they came from, but only within this instance.
pub fn return_path(headers: &axum::http::HeaderMap, fallback: &str) -> String {
    headers
        .get(axum::http::header::REFERER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| url::Url::parse(v).ok())
        .map(|u| match u.query() {
            Some(q) => format!("{}?{q}", u.path()),
            None => u.path().to_owned(),
        })
        .filter(|p| p.starts_with('/') && !p.starts_with("//"))
        .unwrap_or_else(|| fallback.to_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn slugs() {
        assert_eq!(super::slug("Buchladen Ölberg"), "buchladen-oelberg");
        assert_eq!(super::slug("  Laden & Bar!  "), "laden-bar");
        assert_eq!(super::slug("東京"), "ort");
    }
}
