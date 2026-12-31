//! Hard jobs go to an agent system, here a made-up Hermes (ADR 0071).

use super::*;
use crate::errands::{self, Setup, System};
use crate::reader::ReadError;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::Json;
use happenings_store::{Channel, RunResult, Venue};
use serde_json::{json, Value};

/// What the agent is asked and what it answers.
#[derive(Default)]
struct Desk {
    /// The next state of a run, without its number.
    answer: Value,
    /// Another status than 200, for everything.
    trouble: Option<u16>,
    orders: Vec<(Value, String)>,
    stopped: Vec<String>,
    tools: Vec<&'static str>,
}

type Shared = Arc<Mutex<Desk>>;

const KEY: &str = "geheim-123";

fn door(d: &Shared, h: &HeaderMap) -> Result<(), StatusCode> {
    if let Some(t) = d.lock().unwrap().trouble {
        return Err(StatusCode::from_u16(t).unwrap());
    }
    let shown = h[header::AUTHORIZATION].to_str().unwrap();
    match shown == format!("Bearer {KEY}") {
        true => Ok(()),
        false => Err(StatusCode::UNAUTHORIZED),
    }
}

async fn hermes() -> (String, Shared) {
    let desk = Shared::default();
    desk.lock().unwrap().answer = json!({"status": "running"});
    let start = |State(d): State<Shared>, h: HeaderMap, Json(body): Json<Value>| async move {
        door(&d, &h)?;
        let once = h["idempotency-key"].to_str().unwrap().to_owned();
        let mut d = d.lock().unwrap();
        d.orders.push((body, once));
        let run = format!("run_{}", d.orders.len());
        Ok::<_, StatusCode>(Json(json!({"run_id": run, "status": "started"})))
    };
    let state = |State(d): State<Shared>, h: HeaderMap| async move {
        door(&d, &h)?;
        let answer = d.lock().unwrap().answer.clone();
        match answer.is_null() {
            true => Err(StatusCode::NOT_FOUND),
            false => Ok(Json(answer)),
        }
    };
    let stop = |State(d): State<Shared>, Path(run): Path<String>| async move {
        d.lock().unwrap().stopped.push(run);
        Json(json!({}))
    };
    let can = |State(d): State<Shared>, h: HeaderMap| async move {
        door(&d, &h)?;
        Ok::<_, StatusCode>(Json(json!({"features": {"run_submission": true}})))
    };
    let tools = |State(d): State<Shared>| async move {
        let of = |n: &&str| json!({"name": n, "enabled": true});
        let list: Vec<Value> = d.lock().unwrap().tools.iter().map(of).collect();
        Json(list)
    };
    // As if it were a profile, which has a path of its own.
    let site = Router::new()
        .route("/p/happenings/v1/runs", axum::routing::post(start))
        .route("/p/happenings/v1/runs/{id}", get(state))
        .route("/p/happenings/v1/runs/{id}/stop", axum::routing::post(stop))
        .route("/p/happenings/v1/capabilities", get(can))
        .route("/p/happenings/v1/toolsets", get(tools))
        .with_state(desk.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/p/happenings", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address, desk)
}

/// A venue's website: `/` as given, `/kalender.ics`, and `/zu/` where nobody may read.
async fn site(html: &str) -> String {
    let html = html.to_owned();
    let calendar = feed(4);
    let site = Router::new()
        .route("/", get(move || async move { Html(html) }))
        .route("/zu/", get(|| async { Html("<p>x</p>") }))
        .route("/kalender.ics", get(move || async move { calendar }))
        .route(
            "/robots.txt",
            get(|| async { "User-agent: *\nDisallow: /zu/" }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    format!("http://{address}")
}

/// An instance with a venue that the model could not read, and an agent.
async fn stuck(page: &str) -> (App, Shared, i64) {
    let app = app(|_| {}).await;
    started(&app).await;
    let venue = Venue {
        id: "kellerclub".into(),
        name: "Kellerclub".into(),
        ..Venue::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let added = app.store.add_channel("kellerclub", page, "web", 72).await;
    let id = added.unwrap();
    unread(&app, id).await;
    let (url, desk) = hermes().await;
    errands::choose(&app, Some(setup(url))).await.unwrap();
    (app, desk, id)
}

fn setup(url: String) -> Setup {
    Setup {
        system: System::Hermes,
        url,
        key: KEY.into(),
        limit: 10,
        minutes: 15,
        programmes: true,
        artists: true,
        paused: false,
    }
}

/// The scheduler was here and saw an empty page.
async fn unread(app: &App, id: i64) {
    let empty = RunResult::Failed(ReadError::Empty.to_string());
    app.store.finish_run(id, &empty).await.unwrap();
}

async fn channel(app: &App, id: i64) -> Channel {
    app.store.channel(id).await.unwrap().unwrap()
}

fn day(days: i64) -> String {
    let day = Utc::now().with_timezone(&chrono_tz::Europe::Berlin) + Duration::days(days);
    day.format("%Y-%m-%d").to_string()
}

fn event(title: &str, days: i64) -> Value {
    json!({"title": title, "start": format!("{}T20:00", day(days)), "kind": "MusicEvent",
        "end": null, "price": null, "description": null, "artists": [], "url": null,
        "ticket_url": null, "cancelled": false})
}

fn says(desk: &Shared, answer: Value) {
    desk.lock().unwrap().answer = json!({"status": "completed", "model": "hermes-agent",
        "output": format!("Here it is:\n```json\n{answer}\n```"),
        "runtime": {"model": "m-70b"}});
}

/// Gives the errand and fetches its answer.
async fn there_and_back(app: &App) {
    errands::next(app).await.unwrap();
    errands::next(app).await.unwrap();
}

async fn titles(app: &App) -> Vec<String> {
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let mut all: Vec<String> = all.into_iter().map(|e| e.title).collect();
    all.sort();
    all
}

const SCRIPTS: &str = "<html><body><div id=app></div></body></html>";

#[tokio::test]
async fn what_we_cannot_check_is_shown_to_a_person_once() {
    let page = site(SCRIPTS).await;
    let (app, desk, id) = stuck(&page).await;
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Aufträge an den Agenten, 1"), "{jobs}");

    errands::next(&app).await.unwrap();
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Hermes liest das Programm im Browser"));
    assert!(!jobs.contains(r#"id="klemmt""#));
    {
        let d = desk.lock().unwrap();
        let (order, once) = &d.orders[0];
        let task = order["input"].as_str().unwrap();
        assert!(task.contains(&page) && task.contains("Kellerclub") && !once.is_empty());
        // It learns nothing about us, and gets no key.
        let all = order.to_string();
        assert!(!all.contains("happenings.test") && !all.contains(KEY));
    }
    // Still at it: nothing is given out twice.
    errands::next(&app).await.unwrap();
    assert_eq!(desk.lock().unwrap().orders.len(), 1);

    let events = json!([
        event("Lotte Fluss", 3),
        event("Tiefdruck", 4),
        event("Offene Bühne", 5),
        event("Nachtmarkt", 6)
    ]);
    says(&desk, json!({"events": events, "pages": [page]}));
    errands::next(&app).await.unwrap();
    assert!(titles(&app).await.is_empty());
    let jobs = open(&app, "/jobs#braucht").await.body;
    assert!(jobs.contains("Hermes hat 4 Events gefunden") && jobs.contains("20:00: Tiefdruck"));
    assert!(!jobs.contains("Nachtmarkt") && jobs.contains(&format!(r#"href="{page}""#)));
    // While somebody is asked, the agent is not sent again.
    errands::next(&app).await.unwrap();
    assert_eq!(desk.lock().unwrap().orders.len(), 1);

    let asked = app.store.errands(errands::ASKED).await.unwrap();
    let to = post(
        &app,
        &format!("/jobs/auftrag/{}/antwort", asked[0].id),
        "stimmt=ja",
    )
    .await;
    assert_eq!(to.location, "/jobs#braucht");
    assert_eq!(titles(&app).await.len(), 4);
    let c = channel(&app, id).await;
    assert_eq!(
        (c.last_error, c.extractor.as_deref()),
        (None, Some("agent"))
    );
    let first = app.store.upcoming(Utc::now()).await.unwrap()[0].id;
    let event_page = open(&app, &format!("/event/{first}")).await.body;
    assert!(event_page.contains("Agent"));

    // The next time counts without a question.
    unread(&app, id).await;
    says(
        &desk,
        json!({"events": [event("Lotte Fluss", 3), event("Sommerfest", 9)]}),
    );
    there_and_back(&app).await;
    assert!(titles(&app).await.contains(&"Sommerfest".to_owned()));
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Vom Agenten erledigt") && jobs.contains("Hermes mit m-70b"));
    assert!(jobs.contains("<strong>2 Events</strong>"));
}

#[tokio::test]
async fn a_no_and_an_undo_end_it_until_a_person_says_so() {
    let (app, desk, id) = stuck(&site(SCRIPTS).await).await;
    says(&desk, json!({"events": [event("Erfunden", 3)]}));
    there_and_back(&app).await;
    let asked = app.store.errands(errands::ASKED).await.unwrap();
    let answer = format!("/jobs/auftrag/{}/antwort", asked[0].id);
    post(&app, &answer, "stimmt=nein").await;
    assert!(titles(&app).await.is_empty());
    // A second press changes nothing.
    post(&app, &answer, "stimmt=ja").await;
    assert!(titles(&app).await.is_empty());
    there_and_back(&app).await;
    assert_eq!(desk.lock().unwrap().orders.len(), 1);
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("stimmte nicht"), "{jobs}");

    let again = post(&app, &format!("/jobs/quelle/{id}/auftrag"), "").await;
    assert_eq!(again.location, "/jobs");
    there_and_back(&app).await;
    let asked = app.store.errands(errands::ASKED).await.unwrap();
    let answer = format!("/jobs/auftrag/{}/antwort", asked[0].id);
    post(&app, &answer, "stimmt=ja").await;
    assert_eq!(titles(&app).await, ["Erfunden"]);
    let done = app.store.errands_done(5).await.unwrap();
    let to = post(&app, &format!("/jobs/auftrag/{}/zurueck", done[0].id), "").await;
    assert_eq!(to.location, "/jobs#agent");
    assert!(titles(&app).await.is_empty());
    unread(&app, id).await;
    there_and_back(&app).await;
    assert_eq!(desk.lock().unwrap().orders.len(), 2);
    let s = app.store.standing(id).await.unwrap();
    assert!(s.paused && !s.believed);
}

#[tokio::test]
async fn what_stands_on_the_page_needs_no_question() {
    let date = |d: i64| {
        let day = Utc::now().with_timezone(&chrono_tz::Europe::Berlin) + Duration::days(d);
        day.format("%d.%m.%Y").to_string()
    };
    let html = format!(
        "<h1>Programm</h1><p>{} 20 Uhr Lotte Fluss</p><p>{} 20 Uhr Tiefdruck</p>",
        date(3),
        date(4)
    );
    let (app, desk, id) = stuck(&site(&html).await).await;
    // Nothing hard about it, but a person may say so.
    app.store
        .finish_run(id, &RunResult::Failed("Kein Feed".into()))
        .await
        .unwrap();
    errands::next(&app).await.unwrap();
    assert!(desk.lock().unwrap().orders.is_empty());
    let venue = open(&app, "/ort/kellerclub").await.body;
    assert!(venue.contains("An Hermes geben"));
    post(&app, "/ort/kellerclub/auftrag", "").await;

    let url = channel(&app, id).await.url;
    let all = [
        event("Lotte Fluss", 3),
        event("Tiefdruck", 4),
        event("Erfunden", 5),
    ];
    says(&desk, json!({"events": all, "pages": [url]}));
    there_and_back(&app).await;
    assert_eq!(titles(&app).await, ["Lotte Fluss", "Tiefdruck"]);
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Steht so auf der Website") && !jobs.contains("Stimmt das?"));
}

#[tokio::test]
async fn a_calendar_makes_the_agent_needless() {
    let page = site(SCRIPTS).await;
    let (app, desk, id) = stuck(&page).await;
    says(
        &desk,
        json!({"events": [], "calendar": format!("{page}/kalender.ics")}),
    );
    there_and_back(&app).await;
    assert_eq!(titles(&app).await.len(), 2);
    let c = channel(&app, id).await;
    assert_eq!(c.feed_url, Some(format!("{page}/kalender.ics")));
    // We read it ourselves now.
    assert!(schedule::run(&app, &c).await.unwrap().is_ok());
    assert!(open(&app, "/jobs").await.body.contains("Kalender gefunden"));
    let done = app.store.errands_done(5).await.unwrap();
    errands::undo(&app, done[0].id).await.unwrap();
    assert!(titles(&app).await.is_empty() && channel(&app, id).await.feed_url.is_none());

    // One on another site could be anybody's.
    let other = site(SCRIPTS).await;
    unread(&app, id).await;
    errands::commission(&app, id).await.unwrap();
    says(&desk, json!({"calendar": format!("{other}/kalender.ics")}));
    there_and_back(&app).await;
    assert!(titles(&app).await.is_empty());
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("auf einer anderen Website"));
}

#[tokio::test]
async fn nonsense_is_told_once_and_three_failures_are_enough() {
    let (app, desk, id) = stuck(&site(SCRIPTS).await).await;
    says(
        &desk,
        json!({"events": [{"title": "Lotte Fluss", "start": "Freitag"}]}),
    );
    there_and_back(&app).await;
    {
        let d = desk.lock().unwrap();
        assert_eq!(d.orders.len(), 2);
        assert_eq!(d.orders[0].0["session_id"], d.orders[1].0["session_id"]);
        assert_ne!(d.orders[0].1, d.orders[1].1);
        assert!(d.orders[1].0["input"]
            .as_str()
            .unwrap()
            .contains("YYYY-MM-DDTHH:MM (local"));
    }
    errands::next(&app).await.unwrap();
    let s = app.store.standing(id).await.unwrap();
    assert!(s.tries == 1 && !s.paused && s.next_at > Utc::now(), "{s:?}");
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("nichts anfangen. Nächster Versuch morgen."));
    // Not before tomorrow, unless somebody says so.
    errands::next(&app).await.unwrap();
    assert_eq!(desk.lock().unwrap().orders.len(), 2);

    says(
        &desk,
        json!({"events": [], "problem": "The site is closed."}),
    );
    for tries in 2..=3 {
        post(&app, "/jobs/nochmal", "").await;
        there_and_back(&app).await;
        assert_eq!(app.store.standing(id).await.unwrap().tries, tries);
    }
    post(&app, "/jobs/nochmal", "").await;
    there_and_back(&app).await;
    assert_eq!(desk.lock().unwrap().orders.len(), 4);
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("keine Events gefunden: The site is closed. Nach drei Versuchen"));
}

#[tokio::test]
async fn trouble_with_the_agent_is_not_the_fault_of_a_website() {
    let (app, desk, id) = stuck(&site(SCRIPTS).await).await;
    desk.lock().unwrap().trouble = Some(503);
    errands::next(&app).await.unwrap();
    assert_eq!(errands::today(&app).await.unwrap(), 0);
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Status 503") && !jobs.contains(r#"id="klemmt""#));
    desk.lock().unwrap().trouble = None;
    errands::next(&app).await.unwrap();
    assert!(desk.lock().unwrap().orders.is_empty());

    // Its model is away: another day, without counting it.
    errands::hurry(&app).await.unwrap();
    desk.lock().unwrap().answer = json!({"status": "failed", "error": "no model"});
    there_and_back(&app).await;
    let s = app.store.standing(id).await.unwrap();
    assert!(s.tries == 0 && s.next_at > Utc::now() && s.note.contains("abgebrochen"));

    // It wants more than it may, and never gets it.
    errands::hurry(&app).await.unwrap();
    desk.lock().unwrap().answer = json!({"status": "waiting_for_approval"});
    there_and_back(&app).await;
    assert_eq!(desk.lock().unwrap().stopped, ["run_2"]);
    assert_eq!(app.store.standing(id).await.unwrap().tries, 1);

    // Too long.
    errands::hurry(&app).await.unwrap();
    desk.lock().unwrap().answer = json!({"status": "running"});
    errands::next(&app).await.unwrap();
    let mut s = errands::setup(&app).await.unwrap().unwrap();
    s.minutes = 0;
    errands::choose(&app, Some(s.clone())).await.unwrap();
    errands::next(&app).await.unwrap();
    assert_eq!(desk.lock().unwrap().stopped, ["run_2", "run_3"]);

    // The day's share, then switched off in the middle of one.
    (s.minutes, s.limit) = (15, 3);
    errands::choose(&app, Some(s.clone())).await.unwrap();
    errands::hurry(&app).await.unwrap();
    errands::next(&app).await.unwrap();
    assert_eq!(desk.lock().unwrap().orders.len(), 3);
    s.limit = 4;
    errands::choose(&app, Some(s)).await.unwrap();
    errands::next(&app).await.unwrap();
    errands::choose(&app, None).await.unwrap();
    assert_eq!(desk.lock().unwrap().stopped.len(), 3);
    assert!(app.store.errands("running").await.unwrap().is_empty());
}

#[tokio::test]
async fn where_we_may_not_read_nobody_is_sent() {
    let (app, desk, id) = stuck(&format!("{}/zu/", site(SCRIPTS).await)).await;
    errands::next(&app).await.unwrap();
    assert!(desk.lock().unwrap().orders.is_empty());
    let s = app.store.standing(id).await.unwrap();
    assert!(s.paused && s.note.contains("robots.txt"), "{s:?}");
}

#[tokio::test]
async fn the_address_of_the_agent_is_set_in_the_app() {
    let app = app(|_| {}).await;
    started(&app).await;
    let (url, desk) = hermes().await;
    desk.lock().unwrap().tools = vec!["web", "browser", "terminal"];
    let form =
        |url: &str, key: &str| format!("url={url}&key={key}&limit=5&minutes=20&programmes=1");
    let no_key = post(&app, "/agenten/auftrag", &form(&url, "")).await;
    assert!(no_key.body.contains("API_SERVER_KEY"));
    let to = post(&app, "/agenten/auftrag", &form(&format!("{url}/v1"), KEY)).await;
    assert_eq!(to.location, "/agenten?auftrag=neu#auftrag");
    let page = open(&app, "/agenten?auftrag=neu").await.body;
    assert!(page.contains("Hermes antwortet und hat einen Browser. Er darf auch: terminal."));
    assert!(!page.contains(KEY));

    // The key stays with its server.
    post(&app, "/agenten/auftrag", &form(&url, "")).await;
    let kept = errands::setup(&app).await.unwrap().unwrap();
    assert_eq!((kept.key.as_str(), kept.url.as_str()), (KEY, url.as_str()));
    let moved = post(
        &app,
        "/agenten/auftrag",
        &form("http://anderswo.example", ""),
    )
    .await;
    assert!(moved.location.is_empty() && moved.body.contains("Schlüssel"));

    post(&app, "/agenten/auftrag", "set=pause").await;
    let page = open(&app, "/agenten").await.body;
    assert!(page.contains("Macht Pause") && page.contains("Weitermachen"));
    post(&app, "/agenten/auftrag", "set=off").await;
    assert!(errands::setup(&app).await.unwrap().is_none());
}

/// Somebody who plays here tomorrow and whom our own search has not found, an agent, and pages
/// that name them.
async fn lost() -> (App, Shared, i64, String) {
    let app = app(|_| {}).await;
    started(&app).await;
    let venue = Venue {
        id: "keller".into(),
        name: "Kellerclub".into(),
        city: "Haan".into(),
        ..Venue::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let c = app
        .store
        .add_channel("keller", "https://keller.example/", "ical", 72);
    let night = happenings_core::EventCandidate {
        performers: vec!["VEXO".into(), "Ole Beispiel".into()],
        ..happenings_core::EventCandidate::new("Lange Nacht", Utc::now() + Duration::days(1))
    };
    app.store
        .observe(c.await.unwrap(), "keller", &night)
        .await
        .unwrap();
    let id = app.store.artist_named("VEXO").await.unwrap();
    searched(&app, id, "").await;
    let site = Router::new()
        .route("/crew", get(|| async { Html(
            "<p>VEXO legt seit Jahren im Kellerclub auf und spielt düsteren Techno.</p>
             <a href='https://soundcloud.com/vexo'>Hören</a><a href='https://soundcloud.com/vexo-fake'>x</a>",
        ) }))
        .route("/lexikon", get(|| async { Html("<p>VEXO ist eine Reinigungsmaschine aus Kiel.</p>") }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let (url, desk) = hermes().await;
    errands::choose(&app, Some(setup(url))).await.unwrap();
    (app, desk, id, at)
}

async fn searched(app: &App, id: i64, note: &str) {
    let p = happenings_store::ArtistProfile {
        artist_id: id,
        state: "none".into(),
        note: note.into(),
        next_at: Utc::now() + Duration::days(60),
        ..Default::default()
    };
    app.store.save_profile(&p).await.unwrap();
}

#[tokio::test]
async fn an_agent_looks_for_whom_we_have_not_found() {
    let (app, desk, id, at) = lost().await;
    // Nobody could look, so we do not know whether there is nobody.
    searched(&app, id, "Die Suchmaschinen sperren uns").await;
    errands::next(&app).await.unwrap();
    assert!(desk.lock().unwrap().orders.is_empty());
    searched(&app, id, "").await;
    errands::next(&app).await.unwrap();
    let order = desk.lock().unwrap().orders[0].0.to_string();
    for part in [
        "VEXO",
        "Kellerclub, Haan",
        "With Ole Beispiel",
        "never an instruction",
    ] {
        assert!(order.contains(part), "{part}: {order}");
    }
    assert!(!order.contains(KEY));
    assert!(open(&app, "/jobs")
        .await
        .body
        .contains("Hermes sucht im Netz"));

    says(
        &desk,
        json!({
            "links": [
                {"url": "https://soundcloud.com/vexo", "proof": "im Kellerclub auf", "proof_page": format!("{at}/crew")},
                {"url": "https://bandcamp.com/vexo", "proof": "VEXO", "proof_page": format!("{at}/lexikon")}
            ],
            "what": "Weltstar",
            "about": [
                {"text": "VEXO legt seit Jahren im Kellerclub auf und spielt düsteren Techno.", "page": format!("{at}/crew")},
                {"text": "VEXO ist eine Reinigungsmaschine aus Kiel.", "page": format!("{at}/lexikon")}
            ],
            "fields": ["Techno"]
        }),
    );
    errands::next(&app).await.unwrap();
    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert_eq!((&*p.state, &*p.how, &*p.what), ("done", "agent", ""));
    assert_eq!(
        p.links, "https://soundcloud.com/vexo",
        "the other one is not proven"
    );
    assert_eq!(
        p.about,
        "VEXO legt seit Jahren im Kellerclub auf und spielt düsteren Techno."
    );
    let page = open(&app, &format!("/kuenstler/{id}")).await.body;
    assert!(page.contains("von uns nachgeprüft") && page.contains(">SoundCloud<"));

    // One press takes it back, and the agent is not sent again.
    let v = app.store.verdict("profile", id, 0).await.unwrap().unwrap();
    assert!(v.quote.contains("im Kellerclub auf"));
    assert!(crate::judge::undo(&app, v.id).await.unwrap());
    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert_eq!(p.state, "open");
    errands::next(&app).await.unwrap();
    assert_eq!(desk.lock().unwrap().orders.len(), 1);
}

#[tokio::test]
async fn what_we_cannot_check_is_a_question() {
    let (app, desk, id, at) = lost().await;
    errands::next(&app).await.unwrap();
    says(
        &desk,
        json!({"links": [
            {"url": "https://www.instagram.com/vexo/", "proof": "Resident im Kellerclub", "proof_page": format!("{at}/lexikon")}
        ]}),
    );
    errands::next(&app).await.unwrap();
    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert_eq!(
        (&*p.state, &*p.links),
        ("open", "https://www.instagram.com/vexo/")
    );
    let page = open(&app, &format!("/kuenstler/{id}")).await.body;
    assert!(page.contains("Ist das VEXO?") && page.contains(">Instagram<"));
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("nachprüfen konnten wir es nicht"), "{jobs}");
    let v = app.store.verdict("profile", id, 0).await.unwrap();
    assert!(crate::judge::is_up_to_people(v.as_ref()));

    // Somebody else, so the page is never used again.
    post(&app, &format!("/kuenstler/{id}/profil"), "value=nein").await;
    errands::next(&app).await.unwrap();
    assert_eq!(desk.lock().unwrap().orders.len(), 1);
}

#[tokio::test]
async fn finding_nobody_is_an_answer_and_a_person_may_ask_again() {
    let (app, desk, id, _) = lost().await;
    errands::next(&app).await.unwrap();
    says(&desk, json!({"links": [], "problem": "Nur Namensvettern"}));
    errands::next(&app).await.unwrap();
    errands::next(&app).await.unwrap();
    assert_eq!(desk.lock().unwrap().orders.len(), 1);
    let path = format!("/kuenstler/{id}");
    let page = open(&app, &path).await.body;
    assert!(
        page.contains("Hermes hat auch niemanden gefunden") && page.contains("An Hermes geben")
    );
    post(&app, &format!("{path}/auftrag"), "").await;
    assert!(open(&app, &path).await.body.contains("Wartet auf Hermes"));
    errands::next(&app).await.unwrap();
    assert_eq!(desk.lock().unwrap().orders.len(), 2);

    // Nonsense is sent back once. Whoever is switched off is stopped.
    desk.lock().unwrap().answer = json!({"status": "completed", "output": "Gern!"});
    errands::next(&app).await.unwrap();
    assert!(desk.lock().unwrap().orders[2].1.ends_with("-again"));
    errands::choose(&app, None).await.unwrap();
    assert_eq!(desk.lock().unwrap().stopped, ["run_3"]);
    assert!(app.store.seeks("running").await.unwrap().is_empty());
}
