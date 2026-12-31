//! The whole way: a venue's website → events → wall → answer → calendar.

use crate::config::Config;
use crate::{invites, network, pages, schedule, App};
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::response::Html;
use axum::routing::get;
use axum::Router;
use chrono::{Duration, Utc};
use happenings_core::Answer;
use happenings_output_imip::Method;
use happenings_store::Store;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

mod asking;
mod backup;
mod budget;
mod circles;
mod cities;
mod door;
mod doubles;
mod entry;
mod errands;
mod festivals;
mod friends;
mod genres;
mod hints;
mod houses;
mod judge;
mod kin;
mod learning;
mod lineups;
mod links;
mod listens;
mod many;
mod mine;
mod misfits;
mod museums;
mod mutes;
mod names;
mod posters;
mod profiles;
mod push;
mod quiet;
mod recipes;
mod reminders;
mod series;
mod similar;
mod sources;
mod tickets;
mod tips;
mod wall;
mod weekend;
mod whereabouts;

async fn app(change: impl FnOnce(&mut Config)) -> App {
    let mut config = Config::for_tests();
    change(&mut config);
    App::new(config, Store::in_memory().await.unwrap()).unwrap()
}

struct Answered {
    status: StatusCode,
    location: String,
    cookie: String,
    body: String,
}

async fn call(app: &App, request: Request<Body>) -> Answered {
    let r = pages::router(app.clone()).oneshot(request).await.unwrap();
    let head = |n| {
        r.headers()
            .get(n)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    let (status, location, cookie) = (r.status(), head(header::LOCATION), head(header::SET_COOKIE));
    let bytes = axum::body::to_bytes(r.into_body(), usize::MAX)
        .await
        .unwrap();
    Answered {
        status,
        location,
        cookie,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

async fn open(app: &App, path: &str) -> Answered {
    call(app, Request::get(path).body(Body::empty()).unwrap()).await
}

async fn post(app: &App, path: &str, form: &str) -> Answered {
    let r = Request::post(path)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form.to_owned()))
        .unwrap();
    call(app, r).await
}

/// Reading goes on behind the scenes; tests wait for it.
async fn settled(app: &App) {
    for _ in 0..1000 {
        let channels = app.store.channels().await.unwrap();
        if channels.iter().all(|c| app.progress.step(c.id).is_none()) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("still reading");
}

async fn add(app: &App, form: &str) -> Answered {
    let answered = post(app, "/orte/neu", form).await;
    settled(app).await;
    answered
}

/// A small venue website on this machine. `feed` can be changed while it runs.
async fn website(feed: Arc<Mutex<String>>) -> String {
    let page = r##"<html><head><meta property="og:site_name" content="Hof 12"><meta name="theme-color" content="#ff9fc6"><link rel="stylesheet" href="/stil.css"><link rel="mask-icon" href="/zeichen.svg"></head>
        <body><a href="/"><img class="site-logo" src="/logo.svg"></a><a href="/kalender.ics">Kalender abonnieren</a></body></html>"##;
    let detail = include_str!("../../extract-jsonld/tests/fixtures/graph.html").replace(
        "2027-01-15",
        &(Utc::now() + Duration::days(9))
            .format("%Y-%m-%d")
            .to_string(),
    );
    let site = Router::new()
        .route("/", get(move || async move { Html(page) }))
        .route(
            "/stil.css",
            get(|| async { "body{background:#fff;color:#7a0019}h1{font-family:'Playfair Display',serif}" }),
        )
        .route(
            "/logo.svg",
            get(|| async { r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 60"><path d="M20 10h60v40H20z"/><circle cx="140" cy="30" r="20"/></svg>"## }),
        )
        .route(
            "/zeichen.svg",
            get(|| async { r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60"><path d="M5 5h12v50H5zM24 20h12v20H24zM43 5h12v50H43z"/></svg>"## }),
        )
        .route(
            "/kalender.ics",
            get(move || {
                let f = feed.lock().unwrap().clone();
                async move { f }
            }),
        )
        .route(
            "/club/",
            get(|| async { Html(r#"<a href="/club/event/moire">Moiré</a>"#) }),
        )
        .route(
            "/club/event/moire",
            get(move || async move { Html(detail) }),
        )
        .route("/leer", get(|| async { Html("<p>Bald mehr</p>") }))
        .route("/geheim/programm", get(|| async { Html("x") }))
        .route(
            "/robots.txt",
            get(|| async { "User-agent: *\nDisallow: /geheim/" }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    format!("http://{address}")
}

fn feed(day: i64) -> String {
    let at = |d: i64, h: u32| {
        (Utc::now() + Duration::days(d))
            .format(&format!("%Y%m%dT{h:02}0000Z"))
            .to_string()
    };
    format!(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:1\r\nSUMMARY:Hinterhof-Session <b>live</b>\r\nDTSTART:{}\r\nDTEND:{}\r\nLOCATION:Hof 12\\, Luisenstr. 12\r\nCATEGORIES:Konzert\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:2\r\nSUMMARY:Offener Chor\r\nDTSTART:{}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        at(day, 19), at(day, 22), at(5, 18)
    )
}

/// Past the first start.
async fn started(app: &App) -> i64 {
    assert_eq!(open(app, "/").await.location, "/start");
    post(app, "/start", "section=wand&place=Wuppertal&radius_km=10").await;
    assert_eq!(post(app, "/start", "section=kalender").await.location, "/");
    app.store.owner().await.unwrap().unwrap().id
}

/// The wall hangs what somebody follows.
async fn follow_all(app: &App, who: i64) {
    for v in app.store.venues().await.unwrap() {
        let done = app.store.set_follow(who, "venue", &v.id, true).await;
        done.unwrap();
    }
}

#[tokio::test]
async fn from_a_website_to_the_calendar() {
    let content = Arc::new(Mutex::new(feed(3)));
    let site = website(content.clone()).await;
    let app = app(|_| {}).await;
    let me = started(&app).await;

    // An address that does not work is no venue yet.
    let slip = post(&app, "/orte/neu", &format!("url={site}/fehlt&city=Hagen")).await;
    assert!(slip.body.contains("Status 404") && slip.body.contains(r#"value="Hagen""#));
    let slip = post(&app, "/orte/neu", &format!("url={site}/geheim/programm")).await;
    assert!(slip.body.contains("robots.txt"));
    assert!(app.store.venues().await.unwrap().is_empty());

    // Name, address, colours and logo come from the website.
    let made = add(&app, &format!("url={site}/&city=Wuppertal&mark=1")).await;
    assert_eq!(made.location, "/ort/hof-12");
    let page = open(&app, "/ort/hof-12").await.body;
    assert!(page.contains("2 Events gelesen, 2 neu") && page.contains("Luisenstr. 12"));
    // Once more is the same venue, without another visit.
    let again = post(&app, "/orte/neu", &format!("url={site}")).await;
    assert_eq!(again.location, "/ort/hof-12");
    assert_eq!(app.store.channels().await.unwrap().len(), 1);
    let wall = open(&app, "/").await.body;
    assert!(wall.contains("--gp:#ff9fc6;--gi:#7a0019") && wall.contains(r#"data-face="serif""#));
    assert!(wall.contains(r#"class="hp-mark" role="img" aria-label="Hof 12""#));
    let mark = open(&app, "/ort/hof-12/zeichen.png").await;
    assert!(mark.status == StatusCode::OK && mark.body.contains("PNG"));

    // The website has a written name and a symbol. Whoever runs this chooses.
    let marks = app.store.marks("hof-12").await.unwrap();
    assert_eq!(marks.len(), 2);
    let printed = || async { app.store.venue("hof-12").await.unwrap().unwrap().mark };
    assert_eq!(printed().await.as_ref(), Some(&marks[0].0));
    let page = open(&app, "/ort/hof-12").await.body;
    assert!(page.contains(&format!(r#"name="mark" value="{}""#, marks[1].0)));
    let look = "paper=%23ff9fc6&ink=%237a0019&face=serif";
    let form = |mark: &str| format!("{look}&mark={mark}");
    post(&app, "/ort/hof-12/aussehen", &form(&marks[1].0)).await;
    assert_eq!(printed().await.as_ref(), Some(&marks[1].0));
    // Reading the website again keeps the choice, and so does a made-up version.
    let again = format!("{}&from=website", form(&marks[1].0));
    post(&app, "/ort/hof-12/aussehen", &again).await;
    post(&app, "/ort/hof-12/aussehen", &form("erfunden")).await;
    assert_eq!(printed().await.as_ref(), Some(&marks[1].0));
    post(&app, "/ort/hof-12/aussehen", &form("")).await;
    assert_eq!(printed().await, None);
    assert_eq!(app.store.marks("hof-12").await.unwrap().len(), 2);
    assert!(
        wall.contains("Hinterhof-Session &#60;b&#62;live")
            || wall.contains("Hinterhof-Session &lt;b&gt;live"),
        "titles are escaped"
    );

    let events = app.store.upcoming(Utc::now()).await.unwrap();
    let id = events
        .iter()
        .find(|e| e.title.starts_with("Hinterhof"))
        .unwrap()
        .id;
    let event = open(&app, &format!("/event/{id}")).await.body;
    assert!(event.contains("Du folgst Hof 12.") && event.contains("Kalender-Feed"));
    let r = Request::post(format!("/event/{id}/antwort"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("x-requested-with", "happenings")
        .body(Body::from("answer=yes&size=a4"))
        .unwrap();
    let answered = call(&app, r).await.body;
    assert!(
        answered.contains(r#"data-answer=\"yes\""#) && answered.contains(r#""going":1"#),
        "{answered}"
    );
    assert!(open(&app, "/dabei")
        .await
        .body
        .contains("Hinterhof-Session"));

    let page = open(&app, "/dabei").await.body;
    let start = page.find("/feeds/").unwrap();
    let path = &page[start..start + page[start..].find('"').unwrap()];
    let ics = open(&app, path).await.body;
    assert!(ics.contains("BEGIN:VEVENT") && ics.contains(&format!("UID:event-{id}@happenings")));
    assert!(!ics.contains("Offener Chor"));
    assert_eq!(
        open(&app, "/feeds/falsch/me.ics").await.status,
        StatusCode::NOT_FOUND
    );

    // The venue moves the date: the strip appears and the answer is open again.
    *content.lock().unwrap() = feed(4);
    let channel = app.store.channels().await.unwrap().remove(0);
    let tally = schedule::run(&app, &channel).await.unwrap().unwrap();
    assert_eq!((tally.new, tally.changed), (0, 1));
    let page = open(&app, &format!("/event/{id}")).await.body;
    assert!(page.contains("statt ") && page.contains(r#"data-answer="open""#));
    assert!(app.store.answers(me).await.unwrap().is_empty());

    // Nothing changed: nothing is extracted.
    let channel = app.store.channels().await.unwrap().remove(0);
    assert_eq!(
        schedule::run(&app, &channel).await.unwrap().unwrap().found,
        0
    );
}

#[tokio::test]
async fn reads_event_pages_and_explains_what_does_not_work() {
    let site = website(Arc::default()).await;
    let app = app(|_| {}).await;
    let r = app.reader.read(&format!("{site}/club/")).await.unwrap();
    assert_eq!((r.extractor, r.candidates.len()), ("jsonld", 1));
    for (path, reason) in [
        ("/leer", "Kein Kalender-Feed"),
        ("/geheim/programm", "robots.txt"),
        ("/fehlt", "404"),
    ] {
        let e = app
            .reader
            .read(&format!("{site}{path}"))
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains(reason), "{path}: {e}");
    }
}

#[tokio::test]
async fn the_local_network_stays_closed() {
    let site = website(Arc::default()).await;
    let app = app(|c| c.allow_private = false).await;
    assert!(app
        .reader
        .read(&site)
        .await
        .unwrap_err()
        .to_string()
        .contains("lokalen Netz"));
}

#[tokio::test]
async fn a_token_closes_the_door_and_links_open_it() {
    let app = app(|c| c.admin_token = Some("richtig".into())).await;
    assert_eq!(open(&app, "/").await.location, "/login");
    assert_eq!(open(&app, "/healthz").await.body, "ok");
    assert!(post(&app, "/login", "token=falsch").await.cookie.is_empty());
    let cookie = post(&app, "/login", "token=richtig").await.cookie;
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"));

    let with = |cookie: &str, path: &str| {
        Request::get(path)
            .header(header::COOKIE, cookie.split(';').next().unwrap())
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(
        call(&app, with(&cookie, "/betreiben")).await.status,
        StatusCode::OK
    );

    let jana = app.store.create_profile("Jana", false).await.unwrap();
    let hers = open(&app, &format!("/p/{}", jana.secret)).await.cookie;
    assert_eq!(call(&app, with(&hers, "/")).await.location, "/start");
    assert_eq!(
        call(&app, with(&hers, "/betreiben")).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, with(&hers, "/orte/vorschlaege")).await.status,
        StatusCode::FORBIDDEN
    );
    // The owner's secret is not a link.
    let owner = app.store.owner().await.unwrap().unwrap();
    assert_eq!(
        open(&app, &format!("/p/{}", owner.secret)).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn foreign_pages_cannot_answer_for_you() {
    let app = app(|_| {}).await;
    let r = Request::post("/einstellungen/wand")
        .header(header::ORIGIN, "https://evil.example")
        .header(header::HOST, "happenings.test")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&app, r).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn invitations_go_out_once_and_follow_changes() {
    let content = Arc::new(Mutex::new(feed(3)));
    let site = website(content.clone()).await;
    let app = app(|_| {}).await;
    let me = started(&app).await;
    add(&app, &format!("url={site}/&name=Hof+12")).await;
    let mut settings = app.store.owner().await.unwrap().unwrap().settings;
    settings.invite_to = "ich@kalender.example".into();
    app.store.save_settings(me, &settings).await.unwrap();
    let due = || async {
        invites::due(&app, &app.store.owner().await.unwrap().unwrap())
            .await
            .unwrap()
    };
    assert!(due().await.is_empty(), "no suggestions unless wanted");

    let id = app.store.upcoming(Utc::now()).await.unwrap()[0].id;
    app.store.answer(me, id, Answer::Yes, "web").await.unwrap();
    let first = due().await;
    assert_eq!((first.len(), first[0].1), (1, Method::Request));
    app.store
        .record_invitation(me, id, first[0].0.sequence, false, false)
        .await
        .unwrap();
    assert!(due().await.is_empty(), "only once");

    // Someone else cannot answer, the invited address can.
    let uid = invites::uid(id, me);
    assert!(
        !invites::take_reply(&app, &uid, "fremd@example.org", Answer::No)
            .await
            .unwrap()
    );
    assert!(
        invites::take_reply(&app, &uid, "Ich@Kalender.example", Answer::Maybe)
            .await
            .unwrap()
    );
    assert_eq!(app.store.answers(me).await.unwrap()[&id], Answer::Maybe);

    *content.lock().unwrap() = feed(4);
    let channel = app.store.channels().await.unwrap().remove(0);
    schedule::run(&app, &channel).await.unwrap().unwrap();
    assert_eq!(due().await[0].0.sequence, 1, "the new date goes out");

    // Suggestions: the followed venue's other event, within the cap.
    settings.suggest = true;
    settings.weekly_cap = 1;
    app.store.save_settings(me, &settings).await.unwrap();
    assert_eq!(due().await.iter().filter(|d| d.2).count(), 1);
}

/// Puts an instance on a real port, as peers see it.
async fn online(app: &App) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = pages::router(app.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}")
}

#[tokio::test]
async fn two_instances_tell_each_other_what_they_read() {
    let content = Arc::new(Mutex::new(feed(3)));
    let site = website(content.clone()).await;
    let (tal, berg) = (app(|_| {}).await, app(|_| {}).await);
    let me = started(&tal).await;
    started(&berg).await;
    add(
        &tal,
        &format!("url={site}/&name=Hof+12&paper=%23ff9fc6&ink=%237a0019"),
    )
    .await;
    let first = tal.store.upcoming(Utc::now()).await.unwrap()[0].id;
    tal.store
        .answer(me, first, Answer::Yes, "web")
        .await
        .unwrap();
    let address = online(&tal).await;
    let follow = format!("url={address}/irgendwo");

    // Nobody shares unless they want to.
    let refused = post(&berg, "/netzwerk/folgen", &follow).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.body.contains("die teilt"), "{}", refused.body);
    assert!(berg.store.peers().await.unwrap().is_empty());

    post(&tal, "/netzwerk/teilen", "share=1&name=Tal").await;
    let given = open(&tal, "/net/v1/records").await.body;
    assert!(given.contains("Offener Chor") && !given.contains("yes"));
    let met = post(&berg, "/netzwerk/folgen", &follow).await;
    assert_eq!(met.location, "/netzwerk?neu=2");
    let page = open(&berg, "/netzwerk").await.body;
    assert!(page.contains("<b>Tal</b>") && page.contains("2 Events"));

    // The venue comes along with its colours, and the event says where it is from.
    let events = berg.store.upcoming(Utc::now()).await.unwrap();
    let hof = open(&berg, "/ort/hof-12").await.body;
    assert!(hof.contains("--wall:#ff9fc6") && hof.contains("Aus dem Netzwerk"));
    let event = open(&berg, &format!("/event/{}", events[0].id)).await.body;
    assert!(event.contains("Kalender-Feed, über Tal"));
    // Everybody speaks for themselves: berg does not repeat what tal said.
    post(&berg, "/netzwerk/teilen", "share=1&name=Berg").await;
    assert!(!open(&berg, "/net/v1/records").await.body.contains("Chor"));

    // A new date travels on.
    *content.lock().unwrap() = feed(4);
    let channel = tal.store.channels().await.unwrap().remove(0);
    schedule::run(&tal, &channel).await.unwrap().unwrap();
    let peer = berg.store.peers().await.unwrap().remove(0);
    let tally = network::sync(&berg, &peer, false).await.unwrap();
    assert_eq!((tally.new, tally.changed), (0, 1));
    let peer = berg.store.peers().await.unwrap().remove(0);
    let tally = network::sync(&berg, &peer, false).await.unwrap();
    assert_eq!(tally.found, 0, "unchanged: nothing is sent");

    // Berg adds the same website: one venue, and tal's reading counts for a while.
    let own = berg
        .store
        .add_channel("hof-12", &format!("{site}/"), "web", 72)
        .await
        .unwrap();
    let own = berg.store.channel(own).await.unwrap().unwrap();
    let by = network::already_read(&berg, &own).await.unwrap();
    assert_eq!(by.as_deref(), Some("Tal"));

    // Someone else at the same address is not tal.
    tal.store
        .set_instance("seed", &"0c".repeat(32))
        .await
        .unwrap();
    let e = network::sync(&berg, &peer, true).await.unwrap_err();
    assert!(e.to_string().contains("andere Instanz"));

    post(&berg, &format!("/netzwerk/{}/entfernen", peer.id), "").await;
    assert!(berg.store.upcoming(Utc::now()).await.unwrap().is_empty());
}

/// Two instances nobody can reach, and an index both of them call.
#[tokio::test]
async fn through_an_index_without_an_open_port() {
    let content = Arc::new(Mutex::new(feed(3)));
    let site = website(content.clone()).await;
    let shelf = happenings_index::Store::in_memory().await.unwrap();
    let settings = happenings_index::Settings {
        name: "Bergisch".into(),
        open: false,
        token: None,
        url: "http://index.test".into(),
        tz: chrono_tz::Europe::Berlin,
        quota: 1000,
        outlets: Vec::new(),
        contact: None,
    };
    let router = happenings_index::router(shelf.clone(), settings);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let index = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let (tal, berg) = (app(|_| {}).await, app(|_| {}).await);
    started(&tal).await;
    started(&berg).await;
    let form = format!("url={site}/&name=Hof+12&paper=%23ff9fc6&ink=%237a0019&face=round");
    add(&tal, &form).await;
    let share = |name: &str| format!("share=1&name={name}&index={index}/");

    post(&tal, "/netzwerk/teilen", &share("Tal")).await;
    let page = open(&tal, "/netzwerk").await.body;
    assert!(page.contains("Wartet auf Freischaltung"), "{page}");
    let key = network::identity(&tal).await.unwrap().key();
    shelf.set_state(&key, "open").await.unwrap();
    crate::publish::publish(&tal).await.unwrap();
    let page = open(&tal, "/netzwerk").await.body;
    let address = format!("{index}/i/{key}");
    assert!(page.contains("Verbunden") && page.contains(&address));

    // Berg finds tal in the index and follows; tal never hears of it.
    post(
        &berg,
        "/netzwerk/teilen",
        &format!("name=Berg&index={index}"),
    )
    .await;
    let page = open(&berg, "/netzwerk").await.body;
    assert!(page.contains("Auch in deiner Gegend") && page.contains(&address));
    let met = post(&berg, "/netzwerk/folgen", &format!("url={address}")).await;
    assert_eq!(met.location, "/netzwerk?neu=2", "{}", met.body);
    let hof = open(&berg, "/ort/hof-12").await.body;
    assert!(hof.contains(r#"data-face="round""#) && hof.contains("--wall:#ff9fc6"));

    // A look somebody gave to one event travels along, until it is taken back there or
    // changed here.
    let first = |app: &App| {
        let app = app.clone();
        async move { app.store.upcoming(Utc::now()).await.unwrap()[0].id }
    };
    let dress = |app: &App, form: &'static str| {
        let app = app.clone();
        async move {
            let path = format!("/event/{}/aussehen", first(&app).await);
            post(&app, &path, form).await;
        }
    };
    let arrives = || async {
        crate::publish::publish(&tal).await.unwrap();
        let peer = berg.store.peers().await.unwrap().remove(0);
        network::sync(&berg, &peer, false).await.unwrap();
        open(&berg, &format!("/event/{}", first(&berg).await))
            .await
            .body
    };
    dress(&tal, "paper=%23123456&ink=%23ffffff").await;
    assert!(arrives().await.contains("--gp:#123456"));
    dress(&tal, "paper=%23234567&ink=%23ffffff").await;
    assert!(arrives().await.contains("--gp:#234567"));
    dress(&tal, "paper=%23000000&ink=%23000000&from=reset").await;
    assert!(arrives().await.contains("--gp:#ff9fc6"));
    dress(&berg, "paper=%23345678&ink=%23ffffff").await;
    dress(&tal, "paper=%23123456&ink=%23ffffff").await;
    assert!(arrives().await.contains("--gp:#345678"));
    dress(&berg, "paper=%23000000&ink=%23000000&from=reset").await;
    assert!(arrives().await.contains("--gp:#ff9fc6"));

    // Sharing leads to the index, from the reader and from the follower, never home.
    for (who, app) in [("tal", &tal), ("berg", &berg)] {
        let id = app.store.upcoming(Utc::now()).await.unwrap()[0].id;
        let page = open(app, &format!("/event/{id}")).await.body;
        let link = format!(r#"data-copy="{address}/e/"#);
        assert!(page.contains(&link), "{who}: {page}");
        assert!(!page.contains("happenings.test/event"));
        let start = page.find(&link).unwrap() + r#"data-copy=""#.len();
        let url = &page[start..start + page[start..].find('"').unwrap()];
        let shown = app.reader.text(url, None).await.unwrap().unwrap().0;
        assert!(shown.contains("og:image") && shown.contains("Hof 12"));
    }

    // Only what changed goes there and back.
    let again = |fresh| {
        let berg = berg.clone();
        async move {
            let peer = berg.store.peers().await.unwrap().remove(0);
            let t = network::sync(&berg, &peer, fresh).await.unwrap();
            (t.found, t.changed)
        }
    };
    crate::publish::publish(&tal).await.unwrap();
    assert_eq!(again(false).await, (0, 0));
    *content.lock().unwrap() = feed(4);
    let channel = tal.store.channels().await.unwrap().remove(0);
    schedule::run(&tal, &channel).await.unwrap().unwrap();
    crate::publish::publish(&tal).await.unwrap();
    assert_eq!(again(false).await, (1, 1), "one of two events moved");

    // Tal stops sharing: everything is taken back, there and at berg.
    post(&tal, "/netzwerk/teilen", &format!("name=Tal&index={index}")).await;
    again(false).await;
    assert!(berg.store.upcoming(Utc::now()).await.unwrap().is_empty());
}

#[tokio::test]
async fn the_fediverse_needs_an_own_yes() {
    let home = app(|_| {}).await;
    let networks = || async {
        let me = network::identity(&home).await.unwrap();
        let said = network::hello(&home, &me).await.unwrap();
        match said.open(&me.key()).unwrap().body {
            happenings_network::Body::Instance { networks, .. } => networks,
            other => panic!("{other:?}"),
        }
    };
    assert!(networks().await.is_empty(), "off by default");
    post(&home, "/netzwerk/teilen", "share=1").await;
    assert!(networks().await.is_empty(), "sharing alone is not enough");
    post(&home, "/netzwerk/teilen", "share=1&fediverse=1").await;
    assert_eq!(networks().await, ["activitypub"]);
    let page = open(&home, "/netzwerk").await.body;
    assert!(page.contains(r#"name="fediverse" value="1" checked"#));
    post(&home, "/netzwerk/teilen", "fediverse=1").await;
    assert!(networks().await.is_empty(), "nothing shared, nothing shown");
}

#[tokio::test]
async fn invented_events_stay_among_test_instances() {
    let tal = app(|c| (c.demo, c.share) = (true, true)).await;
    crate::demo::seed(&tal).await.unwrap();
    for c in tal.store.channels().await.unwrap() {
        schedule::run(&tal, &c).await.unwrap().unwrap();
    }
    let address = online(&tal).await;
    for demo in [false, true] {
        let berg = app(|c| c.demo = demo).await;
        let peer = network::follow(&berg, &address).await.unwrap();
        let tally = network::sync(&berg, &peer, true).await.unwrap();
        assert_eq!(tally.new > 10, demo);
    }
    let peer = network::follow(&tal, &address).await.unwrap();
    let e = network::sync(&tal, &peer, true).await.unwrap_err();
    assert!(e.to_string().contains("selbst"));
}

#[tokio::test]
async fn an_artist_dresses_page_and_posters() {
    let site = website(Arc::default()).await;
    let app = app(|c| c.demo = true).await;
    crate::demo::seed(&app).await.unwrap();
    for c in app.store.channels().await.unwrap() {
        schedule::run(&app, &c).await.unwrap().unwrap();
    }
    started(&app).await;
    let event = app.store.upcoming(Utc::now()).await.unwrap();
    let event = event.iter().find(|e| !e.artists.is_empty()).unwrap();
    let path = format!("/kuenstler/{}", event.artists[0].id);
    post(
        &app,
        &format!("{path}/aussehen"),
        "paper=%23102a72&ink=%23ffe34d",
    )
    .await;
    assert!(open(&app, &path).await.body.contains("--wall:#102a72"));
    let poster = open(&app, &format!("/event/{}", event.id)).await.body;
    assert!(poster.contains("--gp:#102a72;--gi:#ffe34d"));
    // Or in the colour their website gives itself.
    post(&app, &format!("{path}/link"), &format!("url={site}/")).await;
    let form = "paper=%23000000&ink=%23000000&from=website";
    post(&app, &format!("{path}/aussehen"), form).await;
    assert!(open(&app, &path).await.body.contains("--wall:#ff9fc6"));
}

#[tokio::test]
async fn one_event_has_a_look_of_its_own() {
    let app = app(|c| c.demo = true).await;
    crate::demo::seed(&app).await.unwrap();
    for c in app.store.channels().await.unwrap() {
        schedule::run(&app, &c).await.unwrap().unwrap();
    }
    started(&app).await;
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    let event = events.iter().find(|e| !e.artists.is_empty()).unwrap();
    let (path, artist) = (format!("/event/{}", event.id), event.artists[0].id);
    let artist = format!("/kuenstler/{artist}/aussehen");
    post(&app, &artist, "paper=%23102a72&ink=%23ffe34d").await;
    let page = open(&app, &path).await.body;
    assert!(page.contains(&format!("Gerade wie {}.", event.artists[0].name)));

    // It comes before the artist's, on this sheet only, and on its picture too.
    let form = "paper=%23123456&ink=%23ffffff&face=mono";
    let saved = post(&app, &format!("{path}/aussehen"), form).await;
    assert_eq!(saved.location, format!("{path}#aussehen"));
    let page = open(&app, &path).await.body;
    assert!(page.contains("--gp:#123456;--gi:#ffffff") && page.contains("eigenes Aussehen"));
    let dressed = app.store.event(event.id).await.unwrap().unwrap();
    let venue = app.store.venue(&event.venue_id).await.unwrap().unwrap();
    let poster = crate::share::poster(&dressed, &venue, app.config.tz);
    assert_eq!(
        (poster.paper.as_str(), poster.face.as_str()),
        ("#123456", "mono")
    );
    for other in events.iter().filter(|e| e.id != event.id) {
        let page = open(&app, &format!("/event/{}", other.id)).await.body;
        // Down in the timetable it may well hang, in its own colours.
        let own = page.split("hp-lines").next().unwrap();
        assert!(!own.contains("#123456"));
    }
    // Reading the programme again does not touch it.
    for c in app.store.channels().await.unwrap() {
        schedule::run(&app, &c).await.unwrap().unwrap();
    }
    assert!(open(&app, &path).await.body.contains("--gp:#123456"));

    // Nonsense stays out, and back to the artist's.
    let bad = post(&app, &format!("{path}/aussehen"), "paper=red&ink=blue").await;
    assert!(bad.body.contains("#rrggbb"));
    let form = "paper=%23000000&ink=%23000000&from=reset";
    post(&app, &format!("{path}/aussehen"), form).await;
    assert!(open(&app, &path).await.body.contains("--gp:#102a72"));
}

#[tokio::test]
async fn artists_are_added_by_hand() {
    let app = app(|_| {}).await;
    started(&app).await;
    let page = open(&app, "/suche?q=Die+Probe").await.body;
    assert!(page.contains("/kuenstler/neu?name=Die%20Probe"));
    let form =
        "name=+Die++Probe+&links=probe.example%0D%0Ainstagram.com/probe%0D%0Aprobe.bandcamp.com";
    let added = post(&app, "/kuenstler/neu", form).await;
    assert!(added.location.starts_with("/kuenstler/"));
    let page = open(&app, &added.location).await.body;
    for part in [
        "Die Probe",
        "Nicht mehr folgen",
        "https://probe.example/",
        ">Instagram</a>",
        ">Bandcamp</a>",
    ] {
        assert!(page.contains(part), "{part}");
    }
    // Without a single date they are listed, found, and survive tidying.
    app.store.tidy(Utc::now()).await.unwrap();
    for path in ["/kuenstler", "/suche?q=probe"] {
        assert!(open(&app, path).await.body.contains(&added.location));
    }
    // The same name again is the same artist and keeps what is known.
    let again = post(&app, "/kuenstler/neu", "name=die+probe").await;
    assert_eq!(again.location, added.location);
    assert!(open(&app, &added.location)
        .await
        .body
        .contains(">Instagram</a>"));
    let bad = post(&app, "/kuenstler/neu", "name=X&links=javascript:alert(1)").await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}

/// On a phone the search floats beside the places and the settings are at the top, so both are in
/// the markup for every width. The start pages have no navigation at all.
#[tokio::test]
async fn phones_reach_search_and_settings() {
    let app = app(|_| {}).await;
    for (path, key) in [("/suche", "find"), ("/einstellungen", "gear")] {
        let page = open(&app, path).await.body;
        for (class, href, label) in [
            ("find", "/suche", "Suche"),
            ("gear", "/einstellungen", "Einstellungen"),
        ] {
            let here = if class == key {
                r#" aria-current="page""#
            } else {
                ""
            };
            let link = format!(r#"<a class="{class}" href="{href}" aria-label="{label}"{here}>"#);
            assert!(page.contains(&link), "{path}: {link}");
        }
    }
    let add = r#"<a class="find add" href="/neu" aria-label="Event hinzufügen">"#;
    for (path, there) in [
        ("/orte", true),
        ("/neu", false),
        ("/einstellungen/wand", false),
    ] {
        assert_eq!(open(&app, path).await.body.contains(add), there, "{path}");
    }
    let start = open(&app, "/start?schritt=1").await.body;
    assert!(!start.contains(r#"class="find"#) && !start.contains(r#"class="gear""#));
}

#[tokio::test]
async fn every_page_renders_with_sample_data() {
    let app = app(|c| c.demo = true).await;
    crate::demo::seed(&app).await.unwrap();
    for c in app.store.channels().await.unwrap() {
        schedule::run(&app, &c).await.unwrap().unwrap();
    }
    started(&app).await;
    let event = app
        .store
        .upcoming(Utc::now())
        .await
        .unwrap()
        .into_iter()
        .find(|e| !e.artists.is_empty())
        .unwrap();
    let artist = event.artists[0].id;
    for path in [
        "/",
        "/?ansicht=liste",
        "/?ansicht=kalender",
        "/?wann=heute&was=join&frei=1",
        "/?tag=2020-01-01",
        "/entdecken",
        &format!("/entdecken?rueckseite={}", event.id),
        "/suche",
        "/suche?q=moir%C3%A9",
        "/dabei",
        "/orte",
        "/orte/neu",
        "/kuenstler",
        "/reihen",
        "/links",
        "/jobs",
        "/kuenstler/neu",
        "/ort/hof-12",
        "/einstellungen",
        "/einstellungen/wand",
        "/einstellungen/ansicht",
        "/einstellungen/kalender",
        "/betreiben",
        "/quellen",
        "/agenten",
        "/netzwerk",
        "/mitglieder",
        "/konto",
        "/ueber",
        "/orte/vorschlaege",
        "/plugins",
        "/start?schritt=1",
        "/start?schritt=2",
        "/start?schritt=3",
        "/login",
        &format!("/event/{}", event.id),
        &format!("/kuenstler/{artist}"),
        "/static/happenings.css",
        "/static/fonts/Bricolage-Narrow-latin.woff2",
    ] {
        assert_eq!(open(&app, path).await.status, StatusCode::OK, "{path}");
    }
    assert_eq!(open(&app, "/mehr").await.location, "/einstellungen");
    for (old, new) in [
        ("ort", "/einstellungen/wand"),
        ("ausgeblendet", "/einstellungen/wand#ausgeblendet"),
        ("folgst", "/orte"),
        ("app", "/einstellungen/ansicht#app"),
    ] {
        let old = format!("/einstellungen/{old}");
        assert_eq!(open(&app, &old).await.location, new);
    }
    for path in ["/event/99999", "/einstellungen/konto", "/einstellungen/nix"] {
        assert_eq!(
            open(&app, path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}

/// Not a test but a measurement: `cargo test --release -p happenings-server -- --ignored many --nocapture`
#[tokio::test]
#[ignore = "takes a minute"]
async fn many_events_and_artists() {
    let app = app(|_| {}).await;
    started(&app).await;
    for v in 0..500 {
        let id = format!("ort-{v}");
        let venue = happenings_store::Venue {
            id: id.clone(),
            name: format!("Ort {v}"),
            ..Default::default()
        };
        app.store.save_venue(&venue).await.unwrap();
        let c = app
            .store
            .add_channel(&id, &format!("https://{id}.example"), "web", 72)
            .await
            .unwrap();
        for e in 0..20 {
            let n = v * 20 + e;
            let start = Utc::now() + Duration::hours(30 * e + 5);
            let event = happenings_core::EventCandidate {
                source_uid: Some(n.to_string()),
                performers: (0..4).map(|p| format!("Name {}", n * 4 + p)).collect(),
                ..happenings_core::EventCandidate::new(format!("Abend {n}"), start)
            };
            app.store.observe(c, &id, &event).await.unwrap();
        }
    }
    for path in [
        "/",
        "/?ansicht=liste",
        "/?ansicht=kalender",
        "/suche?q=abend",
        "/ort/ort-7",
    ] {
        let start = std::time::Instant::now();
        let page = open(&app, path).await;
        println!(
            "{path}: {:?}, {} kB",
            start.elapsed(),
            page.body.len() / 1000
        );
    }
}

/// A venue that writes its programme by hand, one click away from the start page, and a model
/// that reads it. The model counts how often it is asked and invents one event.
async fn handmade(lines: Arc<Mutex<String>>) -> (String, String, Arc<Mutex<u32>>) {
    let asked = Arc::new(Mutex::new(0));
    let count = asked.clone();
    let day = (Utc::now() + Duration::days(6)).with_timezone(&chrono_tz::Europe::Berlin);
    let (printed, iso) = (
        day.format("%d.%m.").to_string(),
        day.format("%Y-%m-%d").to_string(),
    );
    let text = move || format!("{}, {printed}, 20 Uhr", lines.lock().unwrap());
    let site = Router::new()
        .route(
            "/",
            get(|| async { Html("<h1>Laden</h1><p>Willkommen im Laden, schön, dass du hier bist. Wir freuen uns auf dich.</p><a href=/termine>Termine</a>") }),
        )
        .route(
            "/termine",
            get(move || {
                let t = text();
                async move { Html(format!("<h1>Termine im Laden an der Ecke, Eintritt frei, einfach kommen</h1><p>{t}</p>")) }
            }),
        )
        .route("/menue", get(|| async { Html("<nav><a href=/tickets>Tickets</a> <a href=/haus>Das Haus</a> <a href=/kontakt>Kontakt</a></nav><div id=root></div><script>draw()</script><footer>Laden an der Ecke, Luisenstr. 12, 42103 Wuppertal, Impressum, Datenschutz</footer>") }))
        .route("/app", get(|| async { Html("<div id=root></div><script>draw()</script>") }))
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |axum::Json(q): axum::Json<serde_json::Value>| {
                *count.lock().unwrap() += 1;
                let question = q["messages"][1]["content"].as_str().unwrap().to_owned();
                let strict = q["response_format"]["type"] == "json_schema";
                let answer = if question.contains("Termine [0]") {
                    r#"{"events":[],"open":[0]}"#.to_owned()
                } else {
                    let title = if question.contains("Quizabend") { "Quizabend" } else { "Plattenabend" };
                    format!(r#"{{"events":[{{"title":"{title}","start":"{iso}T20:00","kind":"SocialEvent","price":"frei"}},{{"title":"Feuerwerk","start":"{iso}T22:00"}}],"open":[]}}"#)
                };
                async move {
                    assert!(strict);
                    axum::Json(serde_json::json!({"choices":[{"message":{"content":answer}}]}))
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address.clone(), format!("{address}/v1"), asked)
}

#[tokio::test]
async fn the_agent_finds_the_programme_and_asks_only_about_news() {
    let lines = Arc::new(Mutex::new("Plattenabend".to_owned()));
    let (site, model, asked) = handmade(lines.clone()).await;
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(model), Some("test-8b".into()));
        c.llm_daily = 4;
    })
    .await;
    started(&app).await;
    add(&app, &format!("url={site}/&name=Laden")).await;
    assert_eq!(*asked.lock().unwrap(), 2, "start page and programme, once");
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(
        (events.len(), events[0].title.as_str()),
        (1, "Plattenabend")
    );
    let page = open(&app, &format!("/event/{}", events[0].id)).await.body;
    assert!(page.contains("(test-8b)"));

    // It goes straight to the programme, and asks nobody if that is the same.
    let run = || async {
        let c = app.store.channels().await.unwrap().remove(0);
        assert!(c.pages.as_deref().unwrap().ends_with("/termine"));
        schedule::run(&app, &c).await.unwrap()
    };
    run().await.unwrap();
    assert_eq!(*asked.lock().unwrap(), 2);
    *lines.lock().unwrap() = "Quizabend".into();
    assert_eq!(run().await.unwrap().new, 1);
    assert_eq!(*asked.lock().unwrap(), 3);

    // The day's budget: one more, then it stops and says so.
    *lines.lock().unwrap() = "Plattenabend und Tee".into();
    run().await.unwrap();
    *lines.lock().unwrap() = "Plattenabend und Kaffee".into();
    let e = run().await.unwrap_err().to_string();
    assert!(e.contains("Tageslimit"), "{e}");
    assert_eq!(*asked.lock().unwrap(), 4);
    assert!(open(&app, "/agenten").await.body.contains("test-8b"));
}

/// The page has text, but its programme comes from a script.
#[tokio::test]
async fn a_page_without_visible_events_waits_for_an_agent() {
    let (site, model, asked) = handmade(Arc::new(Mutex::new("Plattenabend".into()))).await;
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("test-8b".into()))).await;
    started(&app).await;
    let form = format!("url={site}/menue&name=Laden");
    post(&app, "/orte/neu", &form).await;
    settled(&app).await;
    let channel = || async { app.store.channels().await.unwrap().remove(0) };
    let waits = || async {
        let page = open(&app, "/agenten").await.body;
        page.contains("Im Text der Seite stehen keine kommenden Termine")
    };
    assert!(waits().await);

    // The same page again: it still waits, and the model is not asked again.
    let before = *asked.lock().unwrap();
    let again = schedule::run(&app, &channel().await).await.unwrap();
    assert!(again.is_err() && waits().await);
    assert_eq!(*asked.lock().unwrap(), before);
    let due = |hours| app.store.due_channels(Utc::now() + Duration::hours(hours));
    assert!(due(7).await.unwrap().is_empty(), "no hurry");
    assert_eq!(due(73).await.unwrap().len(), 1);

    // An agent brings the programme, and nobody waits any more.
    let day = (Utc::now() + Duration::days(3)).format("%Y-%m-%d");
    let parcel = serde_json::from_value(serde_json::json!({
        "venue": "laden", "events": [{"title": "Lotte Fluss", "start": format!("{day}T20:00")}]
    }));
    let thanks = crate::desk::submit(&app, parcel.unwrap()).await;
    assert_eq!(thanks.ok().map(|t| t.new), Some(1));
    assert!(!waits().await);
}

/// A model that takes its time, and a site that leads to its programme in three ways.
#[tokio::test]
async fn a_venue_is_there_at_once_and_read_once_behind_the_scenes() {
    let day = Utc::now() + Duration::days(6);
    let (printed, iso) = (day.format("%d.%m."), day.format("%Y-%m-%d"));
    let programme = format!("<h1>Programm im Keller, jeden Monat neu, Eintritt frei</h1><p>Plattenabend, {printed}, 20 Uhr</p>");
    let answer = format!(
        r#"{{"events":[{{"title":"Plattenabend","start":"{iso}T20:00"}}],"open":[0,1,2]}}"#
    );
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let asked = Arc::new(Mutex::new(0));
    let (wait, count, twin) = (gate.clone(), asked.clone(), programme.clone());
    let links = "<a href=/programm/>Alle</a><a href=/alt>Alt</a><a href='/programm?ansicht=liste'>Liste</a>";
    let site = Router::new()
        .route(
            "/programm",
            get(move || async move { Html(format!("{programme}{links}")) }),
        )
        .route(
            "/programm/",
            get(move || async move { Html(format!("{twin}{links}")) }),
        )
        .route(
            "/alt",
            get(|| async { axum::response::Redirect::to("/programm") }),
        )
        .route(
            "/v1/chat/completions",
            axum::routing::post(move || async move {
                *count.lock().unwrap() += 1;
                wait.acquire().await.unwrap().forget();
                axum::Json(serde_json::json!({"choices":[{"message":{"content":answer}}]}))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let site_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let model = format!("{site_url}/v1");
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("slow".into()))).await;
    started(&app).await;

    // The model has not said a word, but the venue is there.
    let form = format!("url={site_url}/programm&name=Keller");
    assert_eq!(post(&app, "/orte/neu", &form).await.location, "/ort/keller");
    while *asked.lock().unwrap() == 0 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let page = open(&app, "/ort/keller").await.body;
    assert!(
        page.contains("data-reading") && page.contains("Das Sprachmodell liest Seite 1."),
        "{page}"
    );
    assert!(open(&app, "/orte")
        .await
        .body
        .contains("wird gerade gelesen"));
    // Neither the scheduler nor an impatient person starts a second visit.
    let c = app.store.channels().await.unwrap().remove(0);
    assert!(matches!(
        schedule::run(&app, &c).await.unwrap(),
        Err(crate::reader::ReadError::Busy)
    ));
    post(&app, "/ort/keller/lesen", "").await;
    post(&app, "/orte/neu", &form).await;

    // Meanwhile the next venue can be added. It waits for the model.
    let next = format!("url={site_url}/programm?b&name=Boden");
    assert_eq!(post(&app, "/orte/neu", &next).await.location, "/ort/boden");
    for _ in 0..500 {
        let page = open(&app, "/ort/boden").await.body;
        if page.contains("Dieser kommt danach dran") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let page = open(&app, "/ort/boden").await.body;
    assert!(page.contains("Dieser kommt danach dran"), "{page}");
    assert_eq!(*asked.lock().unwrap(), 1);

    gate.add_permits(10);
    settled(&app).await;
    assert_eq!(
        *asked.lock().unwrap(),
        2,
        "one page each, however it is called"
    );
    let page = open(&app, "/ort/keller").await.body;
    assert!(!page.contains("data-reading") && page.contains("1 Event gelesen, 1 neu"));
    assert!(page.contains("Plattenabend"));
}

#[tokio::test]
async fn an_admin_sets_the_model_in_the_app() {
    let (_, address, asked) = handmade(Arc::new(Mutex::new("Plattenabend".into()))).await;
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some("http://127.0.0.1:9/v1".into()), Some("alt-1b".into()));
        c.llm_key = Some("geheim-alt".into());
    })
    .await;
    started(&app).await;
    let page = open(&app, "/agenten").await.body;
    assert!(page.contains("alt-1b") && !page.contains("geheim-alt"));
    let tested = post(&app, "/agenten/modell/testen", "").await.body;
    assert!(tested.contains("keine Verbindung"), "{tested}");

    // Another server: it counts at once, and does not get the old key.
    let form = |more: &str| format!("url={address}&name=test-8b&limit=7{more}");
    let r = post(&app, "/agenten/modell", &form("")).await;
    assert_eq!(r.location, "/agenten?modell=ohne#modell");
    let model = app.model().unwrap();
    assert_eq!((model.limit, model.key.as_deref()), (7, None));
    let tested = post(&app, "/agenten/modell/testen", "").await.body;
    assert!(tested.contains("liest richtig"), "{tested}");
    assert_eq!(*asked.lock().unwrap(), 1);

    // A key stays when the field is empty, is never shown, and can be taken away.
    let key = || app.model().unwrap().key.clone();
    post(&app, "/agenten/modell", &form("&key=geheim-neu")).await;
    post(&app, "/agenten/modell", &form("&key=")).await;
    assert_eq!(key().as_deref(), Some("geheim-neu"));
    assert!(!open(&app, "/agenten").await.body.contains("geheim-neu"));

    // It survives a restart, also when it is off, until the .env counts again.
    let restarted = || async {
        let again = App::new(app.config.clone(), app.store.clone()).unwrap();
        crate::agent::restore(&again).await.unwrap();
        again.model().map(|m| (m.name.clone(), m.key.clone()))
    };
    assert_eq!(
        restarted().await,
        Some(("test-8b".into(), Some("geheim-neu".into())))
    );
    post(&app, "/agenten/modell", &form("&no_key=1")).await;
    assert_eq!(key(), None);
    post(&app, "/agenten/modell", "set=off").await;
    assert!(app.model().is_none() && restarted().await.is_none());
    post(&app, "/agenten/modell", "set=env").await;
    assert_eq!(app.model().unwrap().name, "alt-1b");

    // What cannot be right changes nothing and stays in the form.
    let wrong = post(&app, "/agenten/modell", "url=nas:11434&name=neu-8b&limit=7").await;
    assert!(wrong.body.contains("muss mit http://") && wrong.body.contains("neu-8b"));
    assert_eq!(app.model().unwrap().name, "alt-1b");
}

#[tokio::test]
async fn an_agent_from_outside_brings_events() {
    let (site, _, _) = handmade(Arc::default()).await;
    let app = app(|_| {}).await;
    started(&app).await;
    add(&app, &format!("url={site}/app&name=Hof+12")).await;
    assert!(open(&app, "/agenten").await.body.contains("Hof 12"));
    let page = open(&app, "/ort/hof-12").await.body;
    assert!(page.contains("Kein Kalender-Feed") && page.contains("andere Adresse nehmen"));

    let say = |key: String, method: &str, params: serde_json::Value| {
        let body = serde_json::json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        let r = Request::post("/mcp")
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let app = app.clone();
        async move { call(&app, r).await }
    };
    let none = serde_json::json!({});
    let closed = say(String::new(), "tools/list", none.clone()).await;
    assert_eq!(closed.status, StatusCode::UNAUTHORIZED, "closed at first");
    post(&app, "/agenten/schluessel", "key=new").await;
    let key = app.store.instance("agent_key").await.unwrap().unwrap();
    assert_eq!(
        say("falsch".into(), "tools/list", none.clone())
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let hello = say(
        key.clone(),
        "initialize",
        serde_json::json!({"protocolVersion":"2025-03-26"}),
    );
    assert!(hello
        .await
        .body
        .contains(r#""protocolVersion":"2025-03-26""#));
    assert!(say(key.clone(), "tools/list", none)
        .await
        .body
        .contains("submit_events"));

    let tool = |name: &str, arguments: serde_json::Value| {
        let params = serde_json::json!({"name":name,"arguments":arguments});
        let answer = say(key.clone(), "tools/call", params);
        async move {
            let v: serde_json::Value = serde_json::from_str(&answer.await.body).unwrap();
            let text = v["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned();
            (text, v["result"]["isError"].as_bool().unwrap())
        }
    };
    let (list, _) = tool("list_venues", serde_json::json!({"only_waiting":true})).await;
    assert!(
        list.contains(r#""id":"hof-12""#) && list.contains("Kein Kalender-Feed"),
        "{list}"
    );
    let day = (Utc::now() + Duration::days(3))
        .format("%Y-%m-%d")
        .to_string();
    let parcel = serde_json::json!({"venue":"hof-12","source":format!("{site}/app"),"model":"hermes","events":[
        {"title":"Lotte Fluss","start":format!("{day}T20:00"),"kind":"MusicEvent","artists":["Lotte Fluss"],"url":"javascript:alert(1)"},
        {"title":"Gestern","start":"2020-01-01"},
        {"title":"Irgendwann","start":"bald"}]});
    let (thanks, failed) = tool("submit_events", parcel.clone()).await;
    assert!(
        !failed && thanks.contains(r#""new":1"#) && thanks.contains(r#""taken":1"#),
        "{thanks}"
    );
    assert!(thanks.contains("it is over") && thanks.contains("YYYY-MM-DD"));
    let (again, _) = tool("submit_events", parcel).await;
    assert!(again.contains(r#""new":0"#), "{again}");
    let (list, _) = tool("list_venues", serde_json::json!({"only_waiting":true})).await;
    assert_eq!(list, "[]", "nobody waits any more");
    let (hits, _) = tool("search_events", serde_json::json!({"q":"konzert lotte"})).await;
    assert!(
        hits.contains("Lotte Fluss") && !hits.contains("javascript"),
        "{hits}"
    );
    let (_, failed) = tool("submit_events", serde_json::json!({"venue":"gibtsnicht"})).await;
    assert!(failed);

    // The same desk without MCP.
    let r = Request::get("/api/v1/events?q=lotte")
        .header(header::AUTHORIZATION, format!("Bearer {key}"))
        .body(Body::empty())
        .unwrap();
    assert!(call(&app, r).await.body.contains("Lotte Fluss"));
    post(&app, "/agenten/schluessel", "key=none").await;
    assert_eq!(
        say(key, "ping", serde_json::json!({})).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn the_app_can_be_installed_and_opens_signed_in() {
    let app = app(|c| (c.admin_token, c.demo) = (Some("richtig".into()), true)).await;
    crate::demo::seed(&app).await.unwrap();
    for c in app.store.channels().await.unwrap() {
        schedule::run(&app, &c).await.unwrap().unwrap();
    }
    let as_json = |a: Answered| serde_json::from_str::<serde_json::Value>(&a.body).unwrap();
    let stranger = as_json(open(&app, "/app.webmanifest").await);
    assert_eq!(stranger["start_url"], "/");
    assert!(stranger.get("share_target").is_none());

    let jana = app.store.create_profile("Jana", false).await.unwrap();
    let with = |path: &str| {
        let cookie = format!("happenings={}", jana.secret);
        let r = Request::get(path).header(header::COOKIE, cookie);
        r.body(Body::empty()).unwrap()
    };
    let hers = as_json(call(&app, with("/app.webmanifest")).await);
    let start = hers["start_url"].as_str().unwrap().to_owned();
    assert!(start.starts_with("/app/") && !start.contains(&jana.secret));
    let opened = open(&app, &start).await;
    assert!(opened.location == "/" && !opened.cookie.is_empty());
    assert!(!opened.cookie.contains(&jana.secret));
    assert_eq!(open(&app, "/app/falsch").await.location, "/login");
    // Every picture the manifest and the pages name is there.
    let mut files: Vec<String> = ["icons", "screenshots"]
        .iter()
        .flat_map(|k| hers[*k].as_array().unwrap().clone())
        .map(|i| i["src"].as_str().unwrap().to_owned())
        .collect();
    let page = open(&app, "/login").await.body;
    files.extend(
        page.split("href=\"/static/")
            .skip(1)
            .map(|p| format!("/static/{}", p.split(['"', '?']).next().unwrap())),
    );
    for f in files {
        assert_eq!(open(&app, &f).await.status, StatusCode::OK, "{f}");
    }
    let worker = open(&app, "/sw.js").await.body;
    assert!(worker.contains(env!("CARGO_PKG_VERSION")) && !worker.contains("@VERSION@"));
    assert_eq!(open(&app, "/offline").await.status, StatusCode::OK);

    // Without an index the picture is always there, and no private link.
    let id = app.store.upcoming(Utc::now()).await.unwrap()[0].id;
    let picture = call(&app, with(&format!("/event/{id}/bild.png"))).await;
    assert!(picture.body.contains("PNG"));
    assert_eq!(
        open(&app, &format!("/event/{id}/bild.png")).await.location,
        "/login"
    );
}

#[tokio::test]
async fn a_website_shared_with_the_app_fills_the_form() {
    let app = app(|_| {}).await;
    started(&app).await;
    let shared = "/orte/neu?title=Hof&text=Schau+mal+https%3A%2F%2Fhof.example%2Fprogramm";
    assert!(open(&app, shared)
        .await
        .body
        .contains(r#"value="https://hof.example/programm""#));
}

/// Somebody in front of a browser.
struct Browser<'a> {
    app: &'a App,
    cookie: String,
}

impl<'a> Browser<'a> {
    fn new(app: &'a App) -> Self {
        Browser {
            app,
            cookie: String::new(),
        }
    }

    async fn send(&mut self, r: axum::http::request::Builder, body: Vec<u8>) -> Answered {
        let r = r.header(header::COOKIE, &self.cookie);
        let a = call(self.app, r.body(Body::from(body)).unwrap()).await;
        if !a.cookie.is_empty() {
            self.cookie = a.cookie.split(';').next().unwrap().to_owned();
        }
        a
    }

    async fn open(&mut self, path: &str) -> Answered {
        self.send(Request::get(path), Vec::new()).await
    }

    async fn post(&mut self, path: &str, form: &str) -> Answered {
        let r =
            Request::post(path).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        self.send(r, form.as_bytes().to_vec()).await
    }
}

/// A mail server that keeps what it gets.
async fn post_office() -> (String, Arc<Mutex<Vec<String>>>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let box_ = Arc::new(Mutex::new(Vec::new()));
    let kept = box_.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let kept = kept.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.split();
                let mut lines = BufReader::new(read).lines();
                write.write_all(b"220 hi\r\n").await.unwrap();
                let (mut letter, mut inside) = (String::new(), false);
                while let Ok(Some(l)) = lines.next_line().await {
                    if inside && l != "." {
                        letter += &(l + "\n");
                        continue;
                    }
                    let answer = match l.split(' ').next().unwrap() {
                        "." => {
                            inside = false;
                            kept.lock().unwrap().push(std::mem::take(&mut letter));
                            "250 ok"
                        }
                        "DATA" => {
                            inside = true;
                            "354 go"
                        }
                        "QUIT" => "221 bye",
                        _ => "250 ok",
                    };
                    let _ = write.write_all(format!("{answer}\r\n").as_bytes()).await;
                }
            });
        }
    });
    (format!("smtp://127.0.0.1:{port}"), box_)
}

/// The path of the link in the n-th mail.
async fn link(mails: &Arc<Mutex<Vec<String>>>, n: usize) -> String {
    for _ in 0..100 {
        if let Some(m) = mails.lock().unwrap().get(n - 1) {
            let m = m.replace("=\n", "");
            let i = m.find("/mail/").unwrap();
            return m[i..].split_whitespace().next().unwrap().to_owned();
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("no mail");
}

const DOOR: &str = "operator=Verein%2C+Weg+1&contact=hallo%40verein.example&rules=Nett+sein";

#[tokio::test]
async fn invited_people_get_a_role_and_suggest_venues() {
    let site = website(Arc::new(Mutex::new(feed(3)))).await;
    let app = app(|c| c.admin_token = Some("richtig".into())).await;
    let mut admin = Browser::new(&app);
    admin.post("/login", "token=richtig").await;

    // At first nobody can join, whatever they try.
    let mut kim = Browser::new(&app);
    assert_eq!(
        kim.open("/beitreten").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert!(!kim.open("/login").await.body.contains("/beitreten"));
    let early = admin
        .post("/mitglieder/einladung", "role=member&uses=1")
        .await;
    assert_eq!(early.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Open needs a mailbox.
    admin.post("/betreiben/angaben", DOOR).await;
    let r = admin.post("/mitglieder/beitreten", "signup=open").await;
    assert!(r.body.contains("HAPPENINGS_SMTP_URL"));

    admin.post("/mitglieder/beitreten", "signup=invite").await;
    admin
        .post("/mitglieder/einladung", "role=member&uses=1")
        .await;
    let code = app.store.invites().await.unwrap()[0].code.clone();
    assert!(admin.open("/mitglieder").await.body.contains(&code));
    assert!(kim
        .open(&format!("/beitreten?code={code}"))
        .await
        .body
        .contains("Nett sein"));
    let form = format!("code={code}&name=Kim");
    let no = kim.post("/beitreten", &form).await;
    assert_eq!(no.status, StatusCode::UNPROCESSABLE_ENTITY, "rules");
    let form = format!("{form}&agreed=1");
    assert_eq!(kim.post("/beitreten", &form).await.location, "/konto?neu=1");
    assert!(kim
        .open("/konto?neu=1")
        .await
        .body
        .contains("Willkommen, Kim"));
    // Used up.
    let again = Browser::new(&app).post("/beitreten", &form).await;
    assert!(again.cookie.is_empty() && again.location.is_empty());

    // Members may add a name to follow, but no addresses for everybody to see.
    let added = kim
        .post("/kuenstler/neu", "name=Moira&links=x.example%0Ay.example")
        .await
        .location;
    let page = kim.open(&added).await.body;
    assert!(page.contains("Nicht mehr folgen") && !page.contains(".example/"));
    let status = kim.post(&format!("{added}/link"), "url=x.example").await;
    assert_eq!(status.status, StatusCode::FORBIDDEN);

    // A member may do nothing to others.
    for path in [
        "/betreiben",
        "/quellen",
        "/mitglieder",
        "/agenten",
        "/netzwerk",
        "/orte/vorschlaege",
        "/links",
    ] {
        assert_eq!(kim.open(path).await.status, StatusCode::FORBIDDEN, "{path}");
    }
    let id = app.store.profiles().await.unwrap()[1].id;
    for (path, form) in [
        ("/orte/neu", "url=https%3A%2F%2Fx.example"),
        (&format!("/mitglieder/{id}/rolle"), "role=admin"),
        ("/mitglieder/beitreten", "signup=invite"),
        ("/betreiben/angaben", DOOR),
        ("/quellen/bilder", ""),
        ("/betreiben/person", "name=X"),
        ("/betreiben/person/1/entfernen", ""),
        ("/orte/vorschlaege/1/ablehnen", ""),
    ] {
        let a = kim.post(path, form).await.status;
        assert!(
            a == StatusCode::FORBIDDEN || a == StatusCode::UNPROCESSABLE_ENTITY,
            "{path} {a}"
        );
    }
    assert_eq!(
        app.store.profiles().await.unwrap()[1].role,
        happenings_store::Role::Member
    );

    // Suggest, check, there it is, and Kim follows.
    assert!(kim.open("/orte/neu").await.body.contains("Ort vorschlagen"));
    kim.post("/orte/vorschlagen", &format!("url={site}/&note=Toll"))
        .await;
    admin
        .post(&format!("/mitglieder/{id}/rolle"), "role=curator")
        .await;
    let list = kim.open("/orte/vorschlaege").await.body;
    assert!(list.contains("Toll") && list.contains("vorschlag=1"));
    let form = kim.open("/orte/neu?vorschlag=1").await.body;
    assert!(form.contains(r#"name="vorschlag" value="1""#));
    let r = admin
        .post("/orte/neu", &format!("url={site}/&name=Hof+12&vorschlag=1"))
        .await;
    assert!(r.location.starts_with("/start") || r.location == "/ort/hof-12");
    assert!(app
        .store
        .follows(id)
        .await
        .unwrap()
        .venues
        .contains("hof-12"));
    assert!(app.store.suggestions(None).await.unwrap().is_empty());

    // Signing out ends it on the server, too.
    let old = kim.cookie.clone();
    assert_eq!(
        kim.post("/konto/ueberall-abmelden", "").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    kim.post("/konto/abmelden", "").await;
    kim.cookie = old;
    assert_eq!(kim.open("/konto").await.location, "/login");
}

#[tokio::test]
async fn an_open_door_needs_a_confirmed_address() {
    let (smtp, mails) = post_office().await;
    let app = app(|c| {
        c.admin_token = Some("richtig".into());
        c.smtp_url = Some(smtp);
        c.mail_from = Some("wand@verein.example".into());
        c.signup = crate::community::Signup::Open;
    })
    .await;
    // The environment says open, but nobody answers for it yet.
    assert!(!open(&app, "/login").await.body.contains("/beitreten"));
    let mut admin = Browser::new(&app);
    admin.post("/login", "token=richtig").await;
    admin.post("/betreiben/angaben", DOOR).await;
    admin.post("/mitglieder/beitreten", "signup=open").await;
    assert!(open(&app, "/login").await.body.contains("/beitreten"));
    // As long as everybody may join, it has to say who runs it.
    let r = admin.post("/betreiben/angaben", "name=Verein").await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(open(&app, "/ueber").await.body.contains("Verein, Weg 1"));

    let mut kim = Browser::new(&app);
    let sent = kim
        .post("/beitreten", "name=Kim&email=Kim%40Mail.example&agreed=1")
        .await;
    assert!(sent.body.contains("Schau in dein Postfach"));
    assert_eq!(app.store.profiles().await.unwrap().len(), 1, "not yet");
    let l = link(&mails, 1).await;
    assert!(
        !mails.lock().unwrap()[0].contains("Kim"),
        "no words of strangers in mails"
    );
    // A mail program looks first. That uses nothing up.
    assert!(open(&app, &l).await.body.contains("Du trittst"));
    assert_eq!(kim.post(&l, "").await.location, "/start");
    assert!(Browser::new(&app)
        .post(&l, "")
        .await
        .body
        .contains("gilt nicht mehr"));

    // Known or not: the page says the same.
    let mut other = Browser::new(&app);
    let known = other
        .post("/login/mail", "email=kim%40mail.example")
        .await
        .body;
    let unknown = other
        .post("/login/mail", "email=kim%40post.example")
        .await
        .body;
    assert_eq!(
        known.replace("mail.example", ""),
        unknown.replace("post.example", "")
    );
    let l = link(&mails, 2).await;
    assert_eq!(other.post(&l, "").await.location, "/");
    assert!(other.open("/konto").await.body.contains("Kim"));

    // Joining twice signs in instead, and pestering stops.
    for _ in 0..5 {
        Browser::new(&app)
            .post("/beitreten", "name=Eve&email=kim%40mail.example&agreed=1")
            .await;
    }
    link(&mails, 4).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(mails.lock().unwrap().len(), 4);
    let l = link(&mails, 4).await;
    assert!(open(&app, &l).await.body.contains("Du meldest dich"));

    // Invitations only to the confirmed address.
    let calendar = "/einstellungen/kalender";
    let strange = "invite_to=opfer%40mail.example";
    assert_eq!(
        kim.post(calendar, strange).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let own = "invite_to=kim%40mail.example";
    assert!(kim.post(calendar, own).await.location.starts_with(calendar));

    // Everywhere means everywhere.
    kim.post("/konto/ueberall-abmelden", "").await;
    assert_eq!(other.open("/konto").await.location, "/login");
}

#[tokio::test]
async fn personal_links_end_with_an_own_way_in() {
    let app = app(|c| c.admin_token = Some("richtig".into())).await;
    let jana = app.store.create_profile("Jana", false).await.unwrap();
    let path = format!("/p/{}", jana.secret);
    assert_eq!(open(&app, &path).await.location, "/");
    app.store
        .set_email(jana.id, Some("jana@mail.example"))
        .await
        .unwrap();
    let a = open(&app, &path).await;
    assert!(a.location == "/login" && a.cookie.is_empty());
}

#[tokio::test]
async fn an_installed_app_is_a_device_of_its_own() {
    let app = app(|c| c.admin_token = Some("richtig".into())).await;
    let mut me = Browser::new(&app);
    me.post("/login", "token=richtig").await;
    let m: serde_json::Value =
        serde_json::from_str(&me.open("/app.webmanifest").await.body).unwrap();
    let start = m["start_url"].as_str().unwrap().to_owned();
    let mut phone = Browser::new(&app);
    assert_eq!(phone.open(&start).await.location, "/");
    assert!(phone.cookie != me.cookie);
    // Starting again signs in nobody a second time.
    assert!(phone.open(&start).await.cookie.is_empty());
    let owner = app.store.owner().await.unwrap().unwrap();
    assert_eq!(app.store.sessions(owner.id).await.unwrap().len(), 2);
    me.post("/konto/abmelden", "").await;
    assert_eq!(phone.open(&start).await.location, "/");
    assert_eq!(open(&app, &start).await.location, "/login");
}

#[tokio::test]
async fn people_can_move_to_another_instance_and_leave() {
    let demo = |c: &mut Config| (c.demo, c.admin_token) = (true, Some("richtig".into()));
    let (there, here) = (app(demo).await, app(demo).await);
    for a in [&there, &here] {
        crate::demo::seed(a).await.unwrap();
        for c in a.store.channels().await.unwrap() {
            schedule::run(a, &c).await.unwrap().unwrap();
        }
    }
    let jana = there.store.create_profile("Jana", false).await.unwrap();
    let event = there.store.upcoming(Utc::now()).await.unwrap().remove(0);
    there
        .store
        .answer(jana.id, event.id, Answer::Yes, "web")
        .await
        .unwrap();
    there
        .store
        .set_follow(jana.id, "venue", "hof-12", true)
        .await
        .unwrap();
    let artist = there.store.artist_named("Moiré Test").await.unwrap();
    there
        .store
        .set_follow(jana.id, "artist", &artist.to_string(), true)
        .await
        .unwrap();
    there
        .store
        .save_venue(&happenings_store::Venue {
            id: "nur-dort".into(),
            name: "Nur dort".into(),
            url: Some("https://nur-dort.example/a?b=c&d".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    there
        .store
        .set_follow(jana.id, "venue", "nur-dort", true)
        .await
        .unwrap();
    let mut b = Browser::new(&there);
    b.open(&format!("/p/{}", jana.secret)).await;
    let file = b.open("/konto/daten.json").await.body;
    assert!(!file.contains(&jana.secret));

    let new = here.store.create_profile("J", false).await.unwrap();
    let mut c = Browser::new(&here);
    c.open(&format!("/p/{}", new.secret)).await;
    let upload = |content: &str| {
        let body = format!("--x\r\nContent-Disposition: form-data; name=\"datei\"; filename=\"a.json\"\r\n\r\n{content}\r\n--x--\r\n");
        let r = Request::post("/konto/mitbringen")
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x");
        (r, body.into_bytes())
    };
    let (r, body) = upload("{}");
    assert_eq!(
        c.send(r, body).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (r, body) = upload(&file);
    let done = c.send(r, body).await.body;
    assert!(
        done.contains("1 Ort, 1 Künstler*in und 1 Antwort"),
        "{done}"
    );
    assert!(done.contains("nur-dort.example%2Fa%3Fb%3Dc%26d"), "{done}");
    let follows = here.store.follows(new.id).await.unwrap();
    assert!(follows.venues.contains("hof-12") && follows.artists.len() == 1);
    assert!(here
        .store
        .answers(new.id)
        .await
        .unwrap()
        .values()
        .any(|a| *a == Answer::Yes));

    assert_eq!(
        b.post("/konto/loeschen", "").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    b.post("/konto/loeschen", "sure=1").await;
    assert!(there
        .store
        .profile_by_secret(&jana.secret)
        .await
        .unwrap()
        .is_none());
    assert!(there
        .store
        .follows(jana.id)
        .await
        .unwrap()
        .venues
        .is_empty());
    let mut owner = Browser::new(&there);
    owner.post("/login", "token=richtig").await;
    owner.post("/konto/loeschen", "sure=1").await;
    assert!(there.store.owner().await.unwrap().is_some());
}

/// An index on this machine that lets everybody in.
async fn open_index() -> String {
    let shelf = happenings_index::Store::in_memory().await.unwrap();
    let settings = happenings_index::Settings {
        name: "Bergisch".into(),
        open: true,
        token: None,
        url: "http://index.test".into(),
        tz: chrono_tz::Europe::Berlin,
        quota: 1000,
        outlets: Vec::new(),
        contact: None,
    };
    let router = happenings_index::router(shelf, settings);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    address
}

#[tokio::test]
async fn an_instance_with_a_model_reads_for_one_without() {
    let lines = Arc::new(Mutex::new("Plattenabend".to_owned()));
    let (site, model, asked) = handmade(lines.clone()).await;
    let index = open_index().await;
    let (small, home) = (
        app(|_| {}).await,
        app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("test-8b".into()))).await,
    );
    for (a, name) in [(&small, "Klein"), (&home, "Zuhause")] {
        started(a).await;
        post(a, "/netzwerk/teilen", &format!("name={name}&index={index}")).await;
    }
    let count = || *asked.lock().unwrap();

    // Without help the venue waits, and nobody hears of it.
    add(&small, &format!("url={site}/&name=Laden")).await;
    assert!(small.store.wishes().await.unwrap().is_empty());
    crate::lend::round(&home).await.unwrap();
    assert_eq!(count(), 0);

    // One offers, the other accepts.
    assert!(open(&small, "/agenten")
        .await
        .body
        .contains("bietet das gerade niemand an"));
    post(&home, "/agenten/verleihen", "on=1&per_day=20").await;
    let page = open(&small, "/agenten").await.body;
    assert!(page.contains("Zuhause") && page.contains("test-8b") && page.contains("Annehmen"));
    let key = network::identity(&home).await.unwrap().key();
    post(
        &small,
        "/agenten/helfer",
        &format!("key={key}&name=Zuhause&on=1"),
    )
    .await;
    assert!(open(&small, "/agenten")
        .await
        .body
        .contains("Gerade gefragt: 1 Ort"));

    crate::lend::round(&home).await.unwrap();
    assert_eq!(count(), 2, "start page and programme");
    assert!(open(&home, "/agenten")
        .await
        .body
        .contains("Heute 2 von 20 Fragen"));
    assert!(
        home.store.venues().await.unwrap().is_empty(),
        "nothing stays with the helper"
    );
    crate::lend::round(&small).await.unwrap();
    let events = small.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(
        (events.len(), events[0].title.as_str()),
        (1, "Plattenabend")
    );
    let page = open(&small, &format!("/event/{}", events[0].id)).await.body;
    assert!(page.contains("test-8b, über Zuhause"), "{page}");
    assert!(small.store.wishes().await.unwrap().is_empty());
    // Answered is answered.
    crate::lend::round(&home).await.unwrap();
    assert_eq!(count(), 2);

    // The same page: nobody is asked. A new one: straight to the programme.
    let run = || async {
        let c = small.store.channels().await.unwrap().remove(0);
        schedule::run(&small, &c).await.unwrap()
    };
    assert_eq!(run().await.unwrap().found, 0);
    assert!(small.store.wishes().await.unwrap().is_empty());
    *lines.lock().unwrap() = "Quizabend".into();
    assert!(matches!(run().await, Err(crate::reader::ReadError::Asked)));
    let c = small.store.channels().await.unwrap().remove(0);
    assert!(c.last_error.is_none(), "still has its events");
    crate::lend::round(&home).await.unwrap();
    assert_eq!(count(), 3);
    crate::lend::round(&small).await.unwrap();
    let titles: Vec<_> = small.store.upcoming(Utc::now()).await.unwrap();
    assert!(titles.iter().any(|e| e.title == "Quizabend"));

    // No longer accepted: not asked. No longer offered: not shown.
    *lines.lock().unwrap() = "Plattenabend und Tee".into();
    post(&small, "/agenten/helfer", &format!("key={key}&on=0")).await;
    assert!(matches!(
        run().await,
        Err(crate::reader::ReadError::Nothing)
    ));
    post(&home, "/agenten/verleihen", "per_day=20").await;
    assert!(open(&small, "/agenten")
        .await
        .body
        .contains("bietet das gerade niemand an"));
}

#[tokio::test]
async fn lending_stops_at_its_limit_and_strangers_cannot_answer() {
    use happenings_network as net;
    let (site, model, asked) = handmade(Arc::new(Mutex::new("Plattenabend".into()))).await;
    let index = open_index().await;
    let small = app(|_| {}).await;
    let home = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("m".into()))).await;
    for a in [&small, &home] {
        started(a).await;
        post(a, "/netzwerk/teilen", &format!("name=X&index={index}")).await;
    }
    post(&home, "/agenten/verleihen", "on=1&per_day=2").await;
    let key = network::identity(&home).await.unwrap().key();
    post(&small, "/agenten/helfer", &format!("key={key}&name=Z&on=1")).await;
    for (name, path) in [("A", "/"), ("B", "/?b"), ("C", "/?c")] {
        add(&small, &format!("url={site}{path}&name={name}")).await;
    }
    assert_eq!(small.store.wishes().await.unwrap().len(), 3);

    // Somebody nobody asked sends an answer with a real title.
    let eve = net::Identity::from_seed(&"0e".repeat(32)).unwrap();
    let (channel, at) = small.store.wishes().await.unwrap()[0];
    let wish = format!("wish/{channel}");
    let answer = net::Answer {
        to: network::identity(&small).await.unwrap().key(),
        wish: wish.clone(),
        asked: at,
        events: vec![happenings_core::EventCandidate::new(
            "Plattenabend",
            Utc::now() + Duration::days(6),
        )],
        pages: vec![format!("{site}/termine")],
        model: "x".into(),
        problem: None,
    };
    let signed = eve.sign("a", Utc::now(), net::Body::Answer(Box::new(answer)));
    crate::publish::send(&small, &index, eve.key(), vec![signed])
        .await
        .unwrap();
    crate::lend::round(&small).await.unwrap();
    assert_eq!(small.store.wishes().await.unwrap().len(), 3);
    assert!(small.store.upcoming(Utc::now()).await.unwrap().is_empty());

    crate::lend::round(&home).await.unwrap();
    crate::lend::round(&home).await.unwrap();
    assert_eq!(*asked.lock().unwrap(), 2, "two questions, one venue");
    crate::lend::round(&small).await.unwrap();
    assert_eq!(small.store.wishes().await.unwrap().len(), 2);
}

/// A plugin that has one thing to say about everything, or never stops.
fn a_plugin(name: &str, version: &str, run: &str) -> Vec<u8> {
    a_plugin_with(name, version, run, "")
}

/// `more`: the rest of the manifest.
fn a_plugin_with(name: &str, version: &str, run: &str, more: &str) -> Vec<u8> {
    let more = more.replace('\n', "\\0a");
    let note = r#"{"text":"Nur ein <b>Test</b>"}"#;
    let manifest = format!(
        "[plugin]\\0aname='{name}'\\0atitle='Test {name}'\\0aversion='{version}'\\0akind='enrichment'\\0a[reads]\\0afields=['title']\\0a[writes]\\0anamespace='{name}'\\0a{more}"
    );
    let run = run.replace(
        "NOTE",
        &format!("(i64.const {})", (8u64 << 32) | note.len() as u64),
    );
    let text = format!(
        r#"(module (memory (export "memory") 1) (data (i32.const 8) "{}")
        (func (export "alloc") (param i32) (result i32) (i32.const 4096))
        (func (export "run") (param i32 i32) (result i64) {run})
        (@custom "happenings" "{manifest}"))"#,
        note.replace('"', "\\22")
    );
    wat::parse_str(text).unwrap()
}

#[tokio::test]
async fn plugins_come_in_by_hand_and_as_listed() {
    let shelf: Arc<Mutex<(Vec<u8>, String)>> = Arc::default();
    let (files, list) = (shelf.clone(), shelf.clone());
    let site = Router::new()
        .route(
            "/p.wasm",
            get(move || async move { files.lock().unwrap().0.clone() }),
        )
        .route(
            "/index.json",
            get(move || async move { list.lock().unwrap().1.clone() }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let list = |module: &[u8], version: &str, reads: &str| {
        use sha2::{Digest, Sha256};
        let sum: String = Sha256::digest(module)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!(
            r#"{{"format":1,"plugins":[{{"new":"kind"}},{{"name":"eins","title":"Eins","description":"Sagt etwas","version":"{version}","reads":["{reads}"],"url":"{at}/p.wasm","sha256":"{sum}","source":"https://code.example/eins"}}]}}"#
        )
    };
    let app = app(|c| (c.demo, c.plugins) = (true, Some(format!("{at}/index.json")))).await;
    crate::demo::seed(&app).await.unwrap();
    for c in app.store.channels().await.unwrap() {
        schedule::run(&app, &c).await.unwrap().unwrap();
    }
    started(&app).await;
    let event = app.store.upcoming(Utc::now()).await.unwrap()[0].id;
    let page = || async { open(&app, &format!("/event/{event}")).await.body };

    let good = a_plugin("eins", "1.0.0", "NOTE");
    *shelf.lock().unwrap() = (good.clone(), list(&good, "1.0.0", "title"));
    let shown = open(&app, "/plugins").await.body;
    assert!(
        shown.contains("Sagt etwas") && shown.contains("Liest Titel"),
        "{shown}"
    );
    assert!(
        app.store.plugins().await.unwrap().is_empty(),
        "looking installs nothing"
    );

    // Not the file that was listed, or one that reads more than it says.
    let other = a_plugin("eins", "1.0.0", "(i64.const 1) drop NOTE");
    shelf.lock().unwrap().0 = other;
    let no = post(&app, "/plugins/eins/installieren", "").await;
    assert!(
        no.body.contains("nicht die, die im Verzeichnis steht"),
        "{}",
        no.body
    );
    *shelf.lock().unwrap() = (good.clone(), list(&good, "1.0.0", "price"));
    post(&app, "/plugins/eins/installieren", "").await;
    assert!(app.store.plugins().await.unwrap().is_empty());

    shelf.lock().unwrap().1 = list(&good, "1.0.0", "title");
    assert_eq!(
        post(&app, "/plugins/eins/installieren", "").await.location,
        "/plugins"
    );
    let shown = page().await;
    assert!(
        shown.contains("Nur ein &#60;b&#62;Test") && shown.contains("Test eins"),
        "{shown}"
    );

    // A new version waits for the button.
    let newer = a_plugin("eins", "1.1.0", "NOTE");
    *shelf.lock().unwrap() = (newer.clone(), list(&newer, "1.1.0", "title"));
    crate::plugins::round(&app).await.unwrap();
    assert!(open(&app, "/plugins")
        .await
        .body
        .contains("Auf 1.1.0 aktualisieren"));
    assert_eq!(app.store.plugins().await.unwrap()[0].version, "1.0.0");
    post(&app, "/plugins/eins/installieren", "").await;
    assert_eq!(app.store.plugins().await.unwrap()[0].version, "1.1.0");

    // Off hides the notes, gone removes them.
    post(&app, "/plugins/eins/zustand", "zustand=aus").await;
    assert!(!page().await.contains("Test eins"));
    post(&app, "/plugins/eins/zustand", "zustand=an").await;
    assert!(page().await.contains("Test eins"));
    post(&app, "/plugins/eins/zustand", "zustand=weg").await;
    assert!(app.store.annotated("eins").await.unwrap().is_empty());

    // From a file. One that crashes switches itself off, and the app goes on.
    let mut body =
        b"--x\r\nContent-Disposition: form-data; name=\"datei\"; filename=\"a.wasm\"\r\n\r\n"
            .to_vec();
    body.extend(a_plugin("zwei", "0.1.0", "unreachable"));
    body.extend(b"\r\n--x--\r\n");
    let r = Request::post("/plugins/datei")
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x")
        .body(Body::from(body))
        .unwrap();
    assert_eq!(call(&app, r).await.location, "/plugins");
    let p = app.store.plugins().await.unwrap().remove(0);
    assert!(!p.enabled && !p.listed && p.last_error.is_some());
    assert!(!page().await.contains("Test zwei"));
}

/// Tour page, language model and map of a small world on this machine.
async fn tour_site(questions: Arc<Mutex<Vec<String>>>) -> String {
    let day = |n: i64| {
        (Utc::now() + Duration::days(n))
            .format("%Y-%m-%d")
            .to_string()
    };
    let (a, b, c) = (day(20), day(24), day(30));
    let page = format!(
        "<h1>Welttournee, alle Termine auf einen Blick, Karten überall im Vorverkauf</h1>
        <p>{a} Cologne, Germany<br>Palladium <a href='https://tickets.example/k'>Tickets</a></p>
        <p>{b} Wuppertal, Germany<br>Alte Halle</p><p>{c} Prague, Czech Republic<br>Forum</p>"
    );
    let answer = serde_json::json!({"open": [], "events": [
        {"title": "", "start": a, "venue": "Palladium", "city": "Cologne", "link": 0},
        {"title": "", "start": b, "venue": "Alte Halle", "city": "Wuppertal"},
        {"title": "", "start": c, "venue": "Forum", "city": "Prague"},
        {"title": "", "start": c, "venue": "Forum", "city": "Atlantis"}
    ]})
    .to_string();
    let asked = questions.clone();
    let site = Router::new()
        .route("/tour", get(move || async move { Html(page) }))
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |axum::Json(q): axum::Json<serde_json::Value>| {
                let question = q["messages"][1]["content"].as_str().unwrap().to_owned();
                asked.lock().unwrap().push(question);
                async move {
                    axum::Json(serde_json::json!({"choices":[{"message":{"content":answer}}]}))
                }
            }),
        )
        .route(
            "/karte",
            get(move |uri: axum::http::Uri| async move {
                let q = uri.query().unwrap_or_default().to_owned();
                questions.lock().unwrap().push(q.clone());
                let at = [
                    ("Cologne", ("50.94", "6.96")),
                    ("Wuppertal", ("51.25", "7.15")),
                    ("Prague", ("50.08", "14.42")),
                ];
                let hit = at.iter().find(|(name, _)| q.contains(name));
                axum::Json(match hit {
                    Some((_, (lat, lon))) => serde_json::json!([{"lat": lat, "lon": lon}]),
                    None => serde_json::json!([]),
                })
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    address
}

#[tokio::test]
async fn a_tour_brings_only_what_is_near() {
    let questions = Arc::new(Mutex::new(Vec::new()));
    let site = tour_site(questions.clone()).await;
    let app = app(|c| {
        c.geocoder_url = format!("{site}/karte");
        c.llm_url = Some(format!("{site}/v1"));
        c.llm_model = Some("klein".into());
    })
    .await;
    started(&app).await;
    // The hall in Cologne is known under its German city, with the same concert.
    let hall = happenings_store::Venue {
        id: "palladium".into(),
        name: "Palladium".into(),
        city: "Köln".into(),
        lat: Some(50.97),
        lon: Some(7.01),
        ..Default::default()
    };
    app.store.save_venue(&hall).await.unwrap();
    let own = app
        .store
        .add_channel("palladium", "https://palladium.example/", "web", 72)
        .await
        .unwrap();
    let when = (Utc::now() + Duration::days(20)).date_naive();
    let concert = happenings_core::EventCandidate {
        source_uid: Some("1".into()),
        ..happenings_core::EventCandidate::new(
            "Die Probe: Welttournee",
            when.and_hms_opt(19, 0, 0).unwrap().and_utc(),
        )
    };
    app.store.observe(own, "palladium", &concert).await.unwrap();

    let form = format!("name=Die+Probe&links={site}/tour");
    let path = post(&app, "/kuenstler/neu", &form).await.location;
    assert!(crate::tour::round(&app).await.unwrap());

    let events = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(events.len(), 2, "one merged, one new, none in Prague");
    assert_eq!(events[0].title, "Die Probe: Welttournee", "the hall leads");
    assert_eq!(events[0].artists[0].name, "Die Probe");
    let new = app.store.venue(&events[1].venue_id).await.unwrap().unwrap();
    assert_eq!(
        (new.name.as_str(), new.city.as_str()),
        ("Alte Halle", "Wuppertal")
    );
    let page = open(&app, &path).await.body;
    assert!(page.contains("Anderswo") && page.contains("Forum, Prague"));
    assert!(!page.contains("Palladium, Cologne"));
    let venue = open(&app, &format!("/ort/{}", new.id)).await.body;
    assert!(venue.contains("Von der eigenen Website"));
    assert!(
        !venue.contains("Jetzt lesen"),
        "it has no source of its own"
    );
    // Nobody is told that we read the hall.
    assert_eq!(app.store.shared_events(Utc::now()).await.unwrap().len(), 1);

    // Nothing is asked twice, neither the model nor the map.
    let before = questions.lock().unwrap().len();
    assert!(!crate::tour::round(&app).await.unwrap());
    app.store.hurry_tour(1).await.unwrap();
    crate::tour::round(&app).await.unwrap();
    assert!(questions.lock().unwrap().len() <= before + 1);
    assert_eq!(app.store.upcoming(Utc::now()).await.unwrap().len(), 2);

    // The new hall is read itself later and knows the time: the same evening, not a new date.
    let me = app.store.owner().await.unwrap().unwrap().id;
    app.store
        .answer(me, events[1].id, Answer::Yes, "web")
        .await
        .unwrap();
    let own = app
        .store
        .add_channel(&new.id, "https://halle.example/", "web", 72)
        .await
        .unwrap();
    let evening = events[1].start_date + Duration::hours(20);
    let concert = happenings_core::EventCandidate::new("Die Probe", evening);
    app.store.observe(own, &new.id, &concert).await.unwrap();
    let known = app.store.event(events[1].id).await.unwrap().unwrap();
    assert_eq!(
        (known.start_date, known.all_day, known.previous_start),
        (evening, false, None)
    );
    assert_eq!(app.store.answers(me).await.unwrap().len(), 1);

    // Without followers the website is left alone.
    post(&app, &format!("{path}/folgen"), "on=0").await;
    assert!(app.store.touring().await.unwrap().is_empty());
}

/// A programme whose events have pages of their own. The model says how many questions run at
/// the same time, and how often it is asked about an event's page.
async fn with_event_pages() -> (String, String, Arc<Mutex<(u32, u32, u32)>>) {
    let counts = Arc::new(Mutex::new((0, 0, 0)));
    let busy = counts.clone();
    let day = |n| Utc::now() + Duration::days(n);
    let (a, b, c) = (day(3), day(5), day(8));
    let list = [
        ("Lotte Fluss", "/lotte", a),
        ("Quizabend", "/quiz", b),
        ("Altes Kino", "/weg", c),
    ];
    let programme: String = list
        .iter()
        .map(|(t, l, d)| format!("<p><a href={l}>{t}</a>, {}, 20 Uhr</p>", d.format("%d.%m.")))
        .collect();
    let found: Vec<_> = list
        .iter()
        .enumerate()
        .map(|(i, (t, _, d))| serde_json::json!({"title": t, "start": format!("{}T20:00", d.format("%Y-%m-%d")), "link": i}))
        .collect();
    let site = Router::new()
        .route("/", get(move || async move { Html(format!("<h1>Programm im Hof, alles bei freiem Eintritt und mit Bar</h1>{programme}")) }))
        .route("/lotte", get(|| async { Html("<h1>Lotte Fluss</h1><p>Lotte Fluss singt leise Lieder über laute Städte und bringt ihre Band mit. Indie-Folk aus Köln.</p>") }))
        .route("/quiz", get(|| async { Html("<h1>Quizabend</h1><p>Zwanzig Fragen, drei Runden und ein Preis für den letzten Platz. Kommt gern allein.</p>") }))
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |axum::Json(q): axum::Json<serde_json::Value>| async move {
                let question = q["messages"][1]["content"].as_str().unwrap().to_owned();
                {
                    let mut n = busy.lock().unwrap();
                    n.0 += 1;
                    n.1 = n.1.max(n.0);
                }
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                let mut n = busy.lock().unwrap();
                n.0 -= 1;
                let answer = if question.starts_with("Event: ") {
                    n.2 += 1;
                    if question.contains("Lotte") {
                        serde_json::json!({"description":"Lotte Fluss singt leise Lieder über laute Städte.","genres":["Indie-Folk","Schlager"]})
                    } else {
                        serde_json::json!({"description":"Zwanzig Fragen, drei Runden und ein Preis für den letzten Platz.","genres":[]})
                    }
                } else {
                    serde_json::json!({"events": found, "open": []})
                };
                axum::Json(serde_json::json!({"choices":[{"message":{"content":answer.to_string()}}]}))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address.clone(), format!("{address}/v1"), counts)
}

async fn research_all(app: &App) {
    for _ in 0..20 {
        let rest = crate::research::next(app).await.unwrap();
        if rest > std::time::Duration::from_secs(5) {
            return;
        }
    }
    panic!("never done");
}

#[tokio::test]
async fn every_event_is_a_job_and_its_page_is_read_once() {
    let (site, model, counts) = with_event_pages().await;
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("test-8b".into()))).await;
    started(&app).await;
    add(&app, &format!("url={site}/&name=Hof")).await;
    let page = open(&app, "/jobs").await.body;
    assert!(
        page.contains("Lotte Fluss") && page.contains("data-live"),
        "{page}"
    );
    assert_eq!(app.store.due_research(Utc::now()).await.unwrap().len(), 3);

    // Two workers, one model: the questions queue up.
    tokio::join!(research_all(&app), research_all(&app));
    let (_, at_once, asked) = *counts.lock().unwrap();
    assert_eq!((at_once, asked), (1, 2));
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    let lotte = open(&app, &format!("/event/{}", events[0].id)).await.body;
    assert!(
        lotte.contains("leise Lieder über laute Städte.") && lotte.contains("<li>Indie-Folk</li>")
    );
    assert!(!lotte.contains("<li>Schlager"), "not on the page");
    assert!(lotte.contains("Eventseite, Sprachmodell (test-8b)"));
    assert!(
        events[0].description.is_none(),
        "the event itself stays as it was read"
    );
    let page = open(&app, "/jobs").await.body;
    assert!(
        page.contains("Klemmt</h2>") && page.contains("Status 404"),
        "{page}"
    );

    assert!(page.contains("1 Programm gelesen") && page.contains("Eventseiten gelesen"));
    // In three days the programme is read again.
    let day = (Utc::now() + Duration::days(3)).with_timezone(&app.config.tz);
    let page = open(&app, &format!("/jobs?tag={}", day.date_naive()))
        .await
        .body;
    assert!(page.contains("alle 3 Tage"), "{page}");
    assert!(!page.contains("1 Programm gelesen"));

    // Read again, the programme changes nothing for the jobs. A button starts one anew.
    post(&app, "/ort/hof/lesen", "").await;
    settled(&app).await;
    research_all(&app).await;
    assert_eq!(counts.lock().unwrap().2, 2);
    post(&app, &format!("/jobs/{}/nochmal", events[1].id), "").await;
    research_all(&app).await;
    assert_eq!(counts.lock().unwrap().2, 3);
}

#[tokio::test]
async fn details_stop_before_the_days_questions_are_gone() {
    let (site, model, counts) = with_event_pages().await;
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(model), Some("m".into()));
        c.llm_daily = 3;
    })
    .await;
    started(&app).await;
    add(&app, &format!("url={site}/&name=Hof")).await;
    research_all(&app).await;
    assert_eq!(
        counts.lock().unwrap().2,
        2,
        "3 less a quarter, rounded, one for the programme"
    );
}

/// What one instance has found out, others on the index take over: no model needed.
#[tokio::test]
async fn what_the_index_knows_is_not_asked_again() {
    let (site, model, counts) = with_event_pages().await;
    let index = open_index().await;
    let home =
        app(|c| (c.llm_url, c.llm_model) = (Some(model.clone()), Some("test-8b".into()))).await;
    // It has a model, too, but needs it only for the programme. They do not follow each other.
    let other = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("andere".into()))).await;
    for (a, name) in [(&home, "Zuhause"), (&other, "Andere")] {
        started(a).await;
        post(
            a,
            "/netzwerk/teilen",
            &format!("share=1&name={name}&index={index}"),
        )
        .await;
    }
    add(&home, &format!("url={site}/&name=Hof")).await;
    research_all(&home).await;
    crate::publish::publish(&home).await.unwrap();
    assert_eq!(counts.lock().unwrap().2, 2);

    add(&other, &format!("url={site}/&name=Hof")).await;
    research_all(&other).await;
    assert_eq!(counts.lock().unwrap().2, 2, "nobody asks twice");
    let id = other.store.upcoming(Utc::now()).await.unwrap()[0].id;
    let page = open(&other, &format!("/event/{id}")).await.body;
    assert!(
        page.contains("leise Lieder") && page.contains("(test-8b), über Zuhause"),
        "{page}"
    );
    assert!(open(&other, "/jobs")
        .await
        .body
        .contains("schon bekannt von Zuhause"));

    // Who follows gets it along with the event and need not ask the index.
    let third = app(|_| {}).await;
    started(&third).await;
    let key = network::identity(&home).await.unwrap().key();
    post(&third, "/netzwerk/folgen", &format!("url={index}/i/{key}")).await;
    research_all(&third).await;
    let id = third.store.upcoming(Utc::now()).await.unwrap()[0].id;
    let page = open(&third, &format!("/event/{id}")).await.body;
    assert!(
        page.contains("leise Lieder") && page.contains("über Zuhause"),
        "{page}"
    );
}

/// A server that is busy: with the first `busy` questions, then it answers.
async fn busy_model(busy: usize) -> (String, Arc<Mutex<usize>>) {
    let asked = Arc::new(Mutex::new(0));
    let (count, day) = (asked.clone(), Utc::now() + Duration::days(4));
    let programme = format!("<p>Quizabend, {}, 20 Uhr. Der Eintritt ist frei, die Bar hat offen, kommt gern vorbei.</p>", day.format("%d.%m."));
    let answer = serde_json::json!({"open": [], "events": [
        {"title": "Quizabend", "start": format!("{}T20:00", day.format("%Y-%m-%d"))}
    ]})
    .to_string();
    let site = Router::new()
        .route("/", get(move || async move { Html(programme) }))
        .route(
            "/v1/chat/completions",
            axum::routing::post(move || async move {
                let mut n = count.lock().unwrap();
                *n += 1;
                if *n <= busy {
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                }
                Ok(axum::Json(
                    serde_json::json!({"choices":[{"message":{"content":answer}}]}),
                ))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address, asked)
}

#[tokio::test]
async fn a_busy_model_does_not_fail_the_venue() {
    let (site, asked) = busy_model(2).await;
    let model = format!("{site}/v1");
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("m".into()))).await;
    started(&app).await;
    add(&app, &format!("url={site}/&name=Hof")).await;
    assert_eq!(*asked.lock().unwrap(), 3);
    assert_eq!(app.store.upcoming(Utc::now()).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_venue_that_failed_is_a_failed_job() {
    let (site, asked) = busy_model(4).await;
    let model = format!("{site}/v1");
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("m".into()))).await;
    started(&app).await;
    add(&app, &format!("url={site}/&name=Hof")).await;
    assert_eq!(*asked.lock().unwrap(), 4, "it gives up");
    let page = open(&app, "/jobs").await.body;
    assert!(
        page.contains("Status 503") && page.contains("/ort/hof/lesen"),
        "{page}"
    );
    assert!(
        crate::schedule::due(&app, Utc::now())
            .await
            .unwrap()
            .is_empty(),
        "not at once"
    );

    post(&app, "/jobs/nochmal", "").await;
    let page = open(&app, "/jobs").await.body;
    assert!(
        !page.contains("Status 503") && page.contains("Programm"),
        "it waits"
    );
    let due = crate::schedule::due(&app, Utc::now()).await.unwrap();
    crate::schedule::run(&app, &due[0]).await.unwrap().unwrap();
    assert_eq!(app.store.upcoming(Utc::now()).await.unwrap().len(), 1);
    assert!(!open(&app, "/jobs").await.body.contains("Klemmt</h2>"));
}

/// A small MusicBrainz: two bands called Nebel, one singer, one entry without content.
async fn small_musicbrainz(asked: Arc<Mutex<Vec<String>>>) -> String {
    let id = |n: u8| format!("00000000-0000-4000-8000-00000000000{n}");
    let entry = |n: u8, name: &str, about: &str, genre: &str, links: &[(&str, &str)]| {
        let links: Vec<_> = links
            .iter()
            .map(|(kind, url)| serde_json::json!({"type": kind, "ended": false, "url": {"resource": url}}))
            .collect();
        let genres: Vec<_> = [genre]
            .iter()
            .filter(|g| !g.is_empty())
            .map(|g| serde_json::json!({"name": g, "count": 3}))
            .collect();
        serde_json::json!({"id": id(n), "name": name, "disambiguation": about, "area": {"name": "Germany"},
            "aliases": [], "genres": genres, "relations": links})
    };
    let all = vec![
        entry(
            1,
            "Nebel",
            "shoegaze band",
            "shoegaze",
            &[("official homepage", "https://nebel.example/")],
        ),
        entry(2, "Nebel", "techno duo", "techno", &[]),
        entry(
            3,
            "Lotte Fluss",
            "",
            "folk",
            &[
                ("official homepage", "https://lotte.example/"),
                ("social network", "https://www.instagram.com/lottefluss/"),
                ("discogs", "https://www.discogs.com/artist/1"),
            ],
        ),
        entry(4, "Leer", "", "", &[]),
    ];
    let (list, one) = (all.clone(), all);
    let more = asked.clone();
    let site = Router::new()
        .route(
            "/artist",
            get(move |uri: axum::http::Uri| async move {
                asked.lock().unwrap().push(uri.to_string());
                axum::Json(serde_json::json!({"artists": list}))
            }),
        )
        .route(
            "/artist/{id}",
            get(
                move |axum::extract::Path(id): axum::extract::Path<String>| async move {
                    more.lock().unwrap().push(id.clone());
                    match one.iter().find(|e| e["id"] == id.as_str()) {
                        Some(e) => Ok(axum::Json(e.clone())),
                        None => Err(StatusCode::NOT_FOUND),
                    }
                },
            ),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    address
}

async fn concert(app: &App, artist: &str, uid: &str, page: Option<&str>) -> i64 {
    let hall = happenings_store::Venue {
        id: "halle".into(),
        name: "Halle".into(),
        ..Default::default()
    };
    app.store.save_venue(&hall).await.unwrap();
    let channel = app
        .store
        .add_channel("halle", "https://halle.example/", "web", 72)
        .await
        .unwrap();
    let concert = happenings_core::EventCandidate {
        source_uid: Some(uid.into()),
        schema_type: happenings_core::SchemaType::MusicEvent,
        performers: vec![artist.into()],
        url: page.map(str::to_owned),
        ..happenings_core::EventCandidate::new(
            format!("Konzert: {artist}"),
            Utc::now() + Duration::days(4),
        )
    };
    app.store.observe(channel, "halle", &concert).await.unwrap();
    let read = happenings_store::RunResult::Read {
        extractor: "test".into(),
        raw_hash: String::new(),
        feed_url: None,
        pages: None,
    };
    app.store.finish_run(channel, &read).await.unwrap();
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    let event = events.iter().find(|e| e.title.ends_with(artist)).unwrap();
    event.id
}

/// What an event's page said.
async fn read_page(app: &App, event: i64, genres: &str, links: &str) {
    let now = Utc::now();
    let page = happenings_store::Research {
        sales: String::new(),
        lineup: String::new(),
        poster: String::new(),
        again: false,
        slots: String::new(),
        late: false,
        event_id: event,
        url: "https://halle.example/e".into(),
        state: "done".into(),
        note: String::new(),
        tries: 0,
        next_at: now,
        changed_at: now,
        description: None,
        genres: genres.into(),
        source: String::new(),
        model: None,
        raw_hash: String::new(),
        via: None,
        links: links.into(),
    };
    app.store.save_research(&page).await.unwrap();
}

async fn name_all(app: &App) {
    for _ in 0..20 {
        if app.store.due_matches(Utc::now()).await.unwrap().is_empty() {
            return;
        }
        crate::musicbrainz::next(app).await.unwrap();
    }
    panic!("never done");
}

#[tokio::test]
async fn artists_are_looked_up_once_and_never_guessed() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let address = small_musicbrainz(asked.clone()).await;
    let app = app(|c| c.musicbrainz_url = Some(address)).await;
    started(&app).await;
    let lotte = concert(&app, "Lotte Fluss", "1", None).await;
    let nebel = concert(&app, "Nebel", "2", None).await;
    concert(&app, "Leer", "3", None).await;
    concert(&app, "Support", "4", None).await;
    let artist = |events: Vec<happenings_store::EventRow>, id: i64| {
        let event = events.into_iter().find(|e| e.id == id).unwrap();
        event.artists[0].id
    };
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    let (lotte_id, nebel_id) = (artist(events.clone(), lotte), artist(events, nebel));
    name_all(&app).await;

    // Even a single entry of that name may be somebody else.
    let state = |id| {
        let app = app.clone();
        async move { app.store.artist_match(id).await.unwrap().unwrap().state }
    };
    assert_eq!(
        (state(lotte_id).await, state(nebel_id).await),
        ("open".into(), "open".into())
    );
    assert!(app
        .store
        .artist(lotte_id)
        .await
        .unwrap()
        .unwrap()
        .url
        .is_none());
    let jobs = open(&app, "/jobs").await.body;
    assert!(
        jobs.contains("0 erkannt, 2 unklar, 2 nicht gefunden"),
        "{jobs}"
    );

    // The event's page links to her profile: that is her.
    read_page(&app, lotte, "", "https://instagram.com/lottefluss").await;
    name_all(&app).await;
    assert_eq!(state(lotte_id).await, "done");
    let page = open(&app, &format!("/kuenstler/{lotte_id}")).await.body;
    assert!(
        page.contains("Folk")
            && page.contains(">Instagram<")
            && page.contains("https://lotte.example/")
    );
    assert!(!page.contains("discogs") && page.contains("CC BY-NC-SA"));
    let page = open(&app, &format!("/event/{lotte}")).await.body;
    assert!(page.contains("Folk") && page.contains("Genre von Lotte Fluss"));

    // Of two bands one plays the genre on the page.
    read_page(&app, nebel, "Techno", "").await;
    name_all(&app).await;
    let page = open(&app, &format!("/kuenstler/{nebel_id}")).await.body;
    assert!(
        page.contains("Techno") && page.contains("am Genre"),
        "{page}"
    );

    // Nobody is asked about again, and a person has the last word.
    let before = asked.lock().unwrap().len();
    name_all(&app).await;
    assert_eq!(asked.lock().unwrap().len(), before);
    post(&app, &format!("/kuenstler/{lotte_id}/wer"), "mbid=").await;
    name_all(&app).await;
    assert_eq!(state(lotte_id).await, "none");
    assert!(app
        .store
        .artist(lotte_id)
        .await
        .unwrap()
        .unwrap()
        .url
        .is_none());
}

#[tokio::test]
async fn a_person_says_who_it_is_and_followers_hear_of_it() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let address = small_musicbrainz(asked.clone()).await;
    let (index, api) = (open_index().await, Some(address));
    let home = app(|c| c.musicbrainz_url = api.clone()).await;
    let other = app(|c| c.musicbrainz_url = api).await;
    for a in [&home, &other] {
        started(a).await;
    }
    post(
        &home,
        "/netzwerk/teilen",
        &format!("share=1&name=Zuhause&index={index}"),
    )
    .await;
    let event = concert(&home, "Nebel", "1", None).await;
    let id = home.store.event(event).await.unwrap().unwrap().artists[0].id;
    name_all(&home).await;
    let page = open(&home, &format!("/kuenstler/{id}")).await.body;
    assert!(page.contains("shoegaze band, Germany") && page.contains("Niemand davon"));
    let wrong = post(&home, &format!("/kuenstler/{id}/wer"), "mbid=x").await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    let first = "mbid=00000000-0000-4000-8000-000000000001";
    post(&home, &format!("/kuenstler/{id}/wer"), first).await;
    name_all(&home).await;
    let page = open(&home, &format!("/kuenstler/{id}")).await.body;
    assert!(page.contains("Von Hand zugeordnet") && page.contains("https://nebel.example/"));

    crate::publish::publish(&home).await.unwrap();
    let key = network::identity(&home).await.unwrap().key();
    post(&other, "/netzwerk/folgen", &format!("url={index}/i/{key}")).await;
    asked.lock().unwrap().clear();
    name_all(&other).await;
    assert_eq!(asked.lock().unwrap().len(), 1, "no search, only the entry");
    let events = other.store.upcoming(Utc::now()).await.unwrap();
    let there = events[0].artists[0].id;
    let page = open(&other, &format!("/kuenstler/{there}")).await.body;
    assert!(
        page.contains("Shoegaze") && page.contains("andere Instanz"),
        "{page}"
    );
}

/// Five events with pages. The model answers about each as `status` says.
async fn moody_model(
    status: impl Fn(&str, bool) -> (StatusCode, &'static str) + Clone + Send + Sync + 'static,
) -> App {
    let site = Router::new()
        .route("/{page}", get(|axum::extract::Path(page): axum::extract::Path<String>| async move {
            Html(format!("<h1>Konzert: {page}</h1><p>Ein langer Abend mit viel Musik und noch mehr Leuten, die gern zusammen sind und tanzen.</p>"))
        }))
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |axum::Json(q): axum::Json<serde_json::Value>| async move {
                let question = q["messages"][1]["content"].as_str().unwrap();
                let strict = q["response_format"]["type"] == "json_schema";
                let (status, error) = status(question.lines().next().unwrap(), strict);
                let answer = r#"{"description":"Ein langer Abend mit viel Musik","genres":[]}"#;
                (status, axum::Json(serde_json::json!({"error": error, "choices":[{"message":{"content":answer}}]})))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let model = format!("{address}/v1");
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("m".into()))).await;
    started(&app).await;
    let hall = happenings_store::Venue {
        id: "halle".into(),
        name: "Halle".into(),
        ..Default::default()
    };
    app.store.save_venue(&hall).await.unwrap();
    let channel = app
        .store
        .add_channel("halle", "https://halle.example/", "web", 72)
        .await
        .unwrap();
    for (n, name) in ["Eins", "Zwei", "Drei", "Vier", "Fuenf"].iter().enumerate() {
        let event = happenings_core::EventCandidate {
            source_uid: Some(name.to_string()),
            url: Some(format!("{address}/{name}")),
            ..happenings_core::EventCandidate::new(
                format!("Konzert: {name}"),
                Utc::now() + Duration::days(n as i64 + 2),
            )
        };
        app.store.observe(channel, "halle", &event).await.unwrap();
    }
    app
}

async fn states(app: &App) -> Vec<String> {
    let jobs = app.store.jobs(Utc::now()).await.unwrap();
    jobs.into_iter().map(|j| j.state).collect()
}

#[tokio::test]
async fn events_the_model_fails_do_not_hold_up_the_others() {
    let fails = |q: &str| q.contains("Eins") || q.contains("Zwei");
    let app = moody_model(move |q, _| match fails(q) {
        true => (StatusCode::INTERNAL_SERVER_ERROR, "kaputt"),
        false => (StatusCode::OK, ""),
    })
    .await;
    let rests = [
        crate::research::next(&app).await.unwrap(),
        crate::research::next(&app).await.unwrap(),
    ];
    assert!(
        rests[0].as_secs() < 5 && rests[1].as_secs() == 300,
        "{rests:?}"
    );
    research_all(&app).await;
    assert_eq!(
        states(&app).await,
        ["waiting", "waiting", "done", "done", "done"]
    );
    let first = app.store.jobs(Utc::now()).await.unwrap()[0].event_id;
    assert_eq!(app.store.research(first).await.unwrap().unwrap().tries, 1);
}

#[tokio::test]
async fn an_answer_in_the_wrong_format_is_asked_for_less_strictly() {
    let app = moody_model(|q, strict| match q.contains("Eins") && strict {
        true => (StatusCode::BAD_GATEWAY, "structured_output_failed"),
        false => (StatusCode::OK, ""),
    })
    .await;
    research_all(&app).await;
    assert_eq!(states(&app).await, ["done"; 5]);
}
