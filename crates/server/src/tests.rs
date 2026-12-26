//! The whole way: a venue's website → events → wall → answer → calendar.

use crate::config::Config;
use crate::{invites, pages, schedule, App};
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

/// A small venue website on this machine. `feed` can be changed while it runs.
async fn website(feed: Arc<Mutex<String>>) -> String {
    let page = r##"<html><head><meta property="og:site_name" content="Hof 12"><meta name="theme-color" content="#ff9fc6"></head>
        <body><a href="/kalender.ics">Kalender abonnieren</a></body></html>"##;
    let detail = include_str!("../../extract-jsonld/tests/fixtures/graph.html").replace(
        "2027-01-15",
        &(Utc::now() + Duration::days(9))
            .format("%Y-%m-%d")
            .to_string(),
    );
    let site = Router::new()
        .route("/", get(move || async move { Html(page) }))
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
    post(app, "/start", "section=ort&place=Wuppertal&radius_km=10").await;
    assert_eq!(post(app, "/start", "section=kalender").await.location, "/");
    app.store.owner().await.unwrap().unwrap().id
}

#[tokio::test]
async fn from_a_website_to_the_calendar() {
    let content = Arc::new(Mutex::new(feed(3)));
    let site = website(content.clone()).await;
    let app = app(|_| {}).await;
    let me = started(&app).await;

    // The test run shows what it found and saves nothing.
    let found = post(&app, "/orte/neu", &format!("url={site}/")).await.body;
    assert!(found.contains("2 Events gefunden"), "{found}");
    assert!(
        found.contains("value=\"Hof 12\"")
            && found.contains("Luisenstr. 12")
            && found.contains("#ff9fc6")
    );
    assert!(app.store.venues().await.unwrap().is_empty());

    let made = post(
        &app,
        "/orte/anlegen",
        &format!("url={site}/&name=Hof+12&paper=%23ff9fc6&ink=%237a0019"),
    )
    .await;
    assert_eq!(made.location, "/ort/hof-12");
    let wall = open(&app, "/").await.body;
    assert!(wall.contains("--gp:#ff9fc6;--gi:#7a0019"));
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
        call(&app, with(&hers, "/orte/neu")).await.status,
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
    let r = Request::post("/mehr")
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
    post(&app, "/orte/anlegen", &format!("url={site}/&name=Hof+12")).await;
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
        "/?wann=heute&was=join&frei=1",
        "/?tag=2020-01-01",
        "/entdecken",
        &format!("/entdecken?rueckseite={}", event.id),
        "/suche",
        "/suche?q=moir%C3%A9",
        "/dabei",
        "/orte",
        "/orte/neu",
        "/ort/hof-12",
        "/mehr",
        "/betreiben",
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
    assert_eq!(
        open(&app, "/event/99999").await.status,
        StatusCode::NOT_FOUND
    );
}
