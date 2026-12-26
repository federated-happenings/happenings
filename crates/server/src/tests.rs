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
    let page = r##"<html><head><meta property="og:site_name" content="Hof 12"><meta name="theme-color" content="#ff9fc6"><link rel="stylesheet" href="/stil.css"></head>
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
            && found.contains(r#"name="face" value="serif""#)
            && found.contains("Logo auf die Plakate")
    );
    assert!(app.store.venues().await.unwrap().is_empty());

    let made = post(
        &app,
        "/orte/anlegen",
        &format!("url={site}/&name=Hof+12&paper=%23ff9fc6&ink=%237a0019&face=serif&mark=1"),
    )
    .await;
    assert_eq!(made.location, "/ort/hof-12");
    let wall = open(&app, "/").await.body;
    assert!(wall.contains("--gp:#ff9fc6;--gi:#7a0019") && wall.contains(r#"data-face="serif""#));
    assert!(wall.contains(r#"class="hp-mark" role="img" aria-label="Hof 12""#));
    let mark = open(&app, "/ort/hof-12/zeichen.png").await;
    assert!(mark.status == StatusCode::OK && mark.body.contains("PNG"));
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
    post(
        &tal,
        "/orte/anlegen",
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
        quota: 1000,
    };
    let router = happenings_index::router(shelf.clone(), settings);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let index = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let (tal, berg) = (app(|_| {}).await, app(|_| {}).await);
    started(&tal).await;
    started(&berg).await;
    let form = format!("url={site}/&name=Hof+12&paper=%23ff9fc6&ink=%237a0019&face=round");
    post(&tal, "/orte/anlegen", &form).await;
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
    let form = format!("paper=%23000000&ink=%23000000&from=website&url={site}/");
    post(&app, &format!("{path}/aussehen"), &form).await;
    assert!(open(&app, &path).await.body.contains("--wall:#ff9fc6"));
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
        "/netzwerk",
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
    for path in ["/", "/?ansicht=liste", "/suche?q=abend", "/ort/ort-7"] {
        let start = std::time::Instant::now();
        let page = open(&app, path).await;
        println!(
            "{path}: {:?}, {} kB",
            start.elapsed(),
            page.body.len() / 1000
        );
    }
}
