//! What the model decides in the place of a person (ADR 0065).

use super::*;
use crate::judge;
use happenings_core::EventCandidate;
use happenings_store::{Match, Namesake, Verdict};

type Said = Arc<Mutex<String>>;

/// A model that always gives the answer it is told to, and what it was asked.
async fn model(reply: &str) -> (String, Said, Arc<Mutex<Vec<String>>>) {
    let said: Said = Arc::new(Mutex::new(reply.to_owned()));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (answer, questions) = (said.clone(), asked.clone());
    let site = Router::new().route(
        "/v1/chat/completions",
        axum::routing::post(
            move |axum::Json(q): axum::Json<serde_json::Value>| async move {
                let question = q["messages"][1]["content"].as_str().unwrap();
                questions.lock().unwrap().push(question.to_owned());
                let content = answer.lock().unwrap().clone();
                axum::Json(serde_json::json!({"choices": [{"message": {"content": content}}]}))
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address, said, asked)
}

fn with(c: &mut Config, address: String) {
    (c.llm_url, c.llm_model) = (Some(address), Some("m-8b".into()));
}

async fn undo(app: &App) {
    let v = app.store.decided(9).await.unwrap();
    assert_eq!(v.len(), 1, "{v:?}");
    let to = post(app, &format!("/jobs/ki/{}/zurueck", v[0].id), "").await;
    assert_eq!(to.location, "/jobs#entschieden");
}

const OTTO: &str = "<p>Malerei aus vierzig Jahren, von den ersten Blättern auf Packpapier bis zu den großen Tafeln, die in diesem Frühjahr zum ersten Mal zusammen gezeigt werden.</p><p>Die Schau füllt das ganze Untergeschoss im H1.</p>
    <p>Im H2 läuft die Sammlung weiter.</p><p>H1 und H2 haben montags zu.</p><p>Mehr zur Sammlung gibt es im H2.</p>";

#[tokio::test]
async fn a_house_is_found_with_the_line_that_names_it() {
    let reply = r#"{"quote":"Die Schau füllt das ganze Untergeschoss im H1.","reason":"Dort hängt sie.","houses":["H1"]}"#;
    let (address, _, asked) = model(reply).await;
    let app = houses::with_houses_and(OTTO, |c| with(c, address)).await;
    let otto = houses::id(&app, "Otto Weit").await;
    asked.lock().unwrap().clear();
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Rückfragen an die KI") && !jobs.contains("In beiden"));

    judge::next(&app).await.unwrap();
    judge::next(&app).await.unwrap();
    assert_eq!(asked.lock().unwrap().len(), 1);
    let at = |e: Option<happenings_store::EventRow>| e.unwrap().venue_id;
    assert_eq!(at(app.store.event(otto).await.unwrap()), "h1");
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("<strong>H1</strong>") && jobs.contains("ganze Untergeschoss"));

    // A person knows better.
    undo(&app).await;
    judge::next(&app).await.unwrap();
    assert_eq!(at(app.store.event(otto).await.unwrap()), "fluss");
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("In beiden") && !jobs.contains("Von der KI entschieden"));
    post(&app, &format!("/event/{otto}/haus"), "haus=h2&jobs=true").await;
    assert_eq!(at(app.store.event(otto).await.unwrap()), "h2");
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_house_without_proof_is_for_a_person() {
    let reply = r#"{"quote":"Zu sehen im H1.","reason":"Das weiß ich.","houses":["H1"]}"#;
    let (address, _, asked) = model(reply).await;
    let app = houses::with_houses_and(OTTO, |c| with(c, address)).await;
    asked.lock().unwrap().clear();
    judge::next(&app).await.unwrap();
    judge::next(&app).await.unwrap();
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(app.store.decided(9).await.unwrap().is_empty());
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("In beiden") && jobs.contains("Braucht dich</h2>"));
}

/// Another date of Otto Weit's page.
async fn date(app: &App, title: &str, url: Option<&str>) -> i64 {
    let c = app.store.channels().await.unwrap();
    let c = c.iter().find(|c| c.venue_id == "fluss").unwrap().id;
    let day = Utc::now() + Duration::days(20 + title.len() as i64);
    let mut e = EventCandidate::new(title, day);
    e.url = url.map(str::to_owned);
    app.store.observe(c, "fluss", &e).await.unwrap();
    let id = houses::id(app, title).await;
    app.store.looked_for_house(id).await.unwrap();
    id
}

#[tokio::test]
async fn a_title_and_the_same_page_say_the_house_without_a_model() {
    let app = houses::with_houses().await;
    let otto = houses::id(&app, "Otto Weit").await;
    let url = app.store.event(otto).await.unwrap().unwrap().url.unwrap();
    let list = app.store.channels().await.unwrap()[0].url.clone();
    let tour = date(&app, "Rundgang", Some(&url)).await;
    let named = date(&app, "H2 Sammlungsführung", None).await;
    let near = date(&app, "Zwei Stunden Zeichnen am Abend", Some(&list)).await;
    let listed = date(&app, "H1 Lange Nacht der offenen Türen", Some(&list)).await;
    let at = |id: i64| {
        let app = app.clone();
        async move { app.store.event(id).await.unwrap().unwrap().venue_id }
    };
    judge::next(&app).await.unwrap();
    assert_eq!((&*at(named).await, &*at(listed).await), ("h2", "h1"));
    assert_eq!(at(tour).await, "fluss", "nobody knows yet");

    // A person says it for one date.
    post(&app, &format!("/event/{otto}/haus"), "haus=h1&jobs=true").await;
    judge::next(&app).await.unwrap();
    assert_eq!(at(tour).await, "h1");
    assert_eq!(
        at(near).await,
        "fluss",
        "a programme is no page of an event"
    );
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("derselben Eventseite") && jobs.contains("nach fester Regel ohne KI"));

    // Taken back, it stays so, also when the source is read again.
    let v = app.store.verdict("house", tour, 0).await.unwrap().unwrap();
    post(&app, &format!("/jobs/ki/{}/zurueck", v.id), "").await;
    judge::next(&app).await.unwrap();
    let h1 = happenings_core::houses::Where::In("h1".into());
    app.store.put_in(tour, "fluss", &h1, false).await.unwrap();
    assert_eq!(at(tour).await, "fluss");
    post(&app, &format!("/event/{tour}/haus"), "haus=h2").await;
    assert_eq!(at(tour).await, "h2");
}

/// Somebody plays doom, and there are two of that name.
async fn nebula(app: &App) -> i64 {
    let event = concert(app, "Nebula", "1", None).await;
    read_page(app, event, "Doom Metal", "").await;
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    let artist = events.iter().find(|e| e.id == event).unwrap().artists[0].id;
    let entry = |mbid: &str, about: &str| Namesake {
        mbid: mbid.into(),
        name: "Nebula".into(),
        about: about.into(),
    };
    let all = [entry("a", "Rapper, Berlin"), entry("b", "Oslo, doom metal")];
    let open = Match {
        artist_id: artist,
        state: "open".into(),
        options: serde_json::to_string(&all).unwrap(),
        next_at: Utc::now() + Duration::days(120),
        changed_at: Utc::now(),
        ..Match::default()
    };
    app.store.save_match(&open).await.unwrap();
    artist
}

#[tokio::test]
async fn namesakes_are_told_apart_or_the_profile_stays_empty() {
    let sure = r#"{"here":"Doom Metal","there":"doom metal","reason":"Der Stil passt.","entry":2}"#;
    let (address, said, asked) = model(sure).await;
    let app = app(|c| with(c, address)).await;
    started(&app).await;
    let artist = nebula(&app).await;
    let page = format!("/kuenstler/{artist}");
    judge::next(&app).await.unwrap();
    assert!(asked.lock().unwrap()[0].contains("Rapper, Berlin"));
    let m = app.store.artist_match(artist).await.unwrap().unwrap();
    // The entry itself is fetched next.
    assert_eq!(
        (&*m.state, m.mbid.as_deref(), &*m.how),
        ("waiting", Some("b"), "model")
    );
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Oslo, doom metal") && jobs.contains("Der Stil passt."));

    undo(&app).await;
    judge::next(&app).await.unwrap();
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("2 mit diesem Namen"), "{jobs}");
    assert_eq!(asked.lock().unwrap().len(), 1);
    post(&app, &format!("{page}/wer"), "mbid=").await;
    assert!(app
        .store
        .verdict("artist", artist, 0)
        .await
        .unwrap()
        .is_none());

    // The same question again. What it copied is not there, so a person has to look.
    *said.lock().unwrap() = sure
        .replace("doom metal", "Oslo Doom Band")
        .replace(":2", ":1");
    nebula_again(&app, artist).await;
    judge::next(&app).await.unwrap();
    judge::next(&app).await.unwrap();
    assert_eq!(asked.lock().unwrap().len(), 2, "asked once");
    let m = app.store.artist_match(artist).await.unwrap().unwrap();
    assert_eq!((&*m.state, m.choices().len()), ("open", 1));
    let v = app.store.verdict("artist", artist, 0).await.unwrap();
    assert!(v.unwrap().quote.contains("Oslo Doom Band"), "kept");
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("ohne sicheren Beleg: Oslo, doom metal. Der Stil passt."));
    assert!(!jobs.contains("Kein Profil"));

    // With something new to go by it is asked again, and now it says that it is nobody.
    *said.lock().unwrap() = r#"{"here":"","there":"","reason":"Andere Stadt.","entry":0}"#.into();
    nebula_again(&app, artist).await;
    judge::next(&app).await.unwrap();
    let m = app.store.artist_match(artist).await.unwrap().unwrap();
    assert_eq!((&*m.state, &*m.how), ("none", "model"));
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Kein Profil") && jobs.contains("Andere Stadt."));
    assert!(!open(&app, &page).await.body.contains("Oslo, doom metal"));
}

async fn nebula_again(app: &App, artist: i64) {
    let mut m = app.store.artist_match(artist).await.unwrap().unwrap();
    m.state = "open".into();
    m.how = String::new();
    m.options = r#"[{"mbid":"b","name":"Nebula","about":"Oslo, doom metal"}]"#.into();
    m.changed_at = Utc::now();
    app.store.save_match(&m).await.unwrap();
}

#[tokio::test]
async fn pages_from_the_web_need_a_proof_too() {
    let (app, _) = profiles::web(profiles::BOTH, Arc::default()).await;
    let id = profiles::exhibition(&app, "Mettmann").await;
    crate::profile::next(&app).await.unwrap();
    // This model answers another question, so nothing useful comes of it, three times.
    for tries in 1..=3 {
        judge::next(&app).await.unwrap();
        let mut v = app.store.verdict("profile", id, 0).await.unwrap().unwrap();
        assert_eq!(v.tries, tries);
        if tries < 3 {
            assert_eq!(v.state, "waiting");
            v.next_at = Utc::now();
            app.store.save_verdict(&v).await.unwrap();
        }
    }
    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert_eq!((&*p.state, &*p.how, &*p.about), ("none", "model", ""));
    undo(&app).await;
    let page = open(&app, &format!("/kuenstler/{id}")).await.body;
    assert!(page.contains("Ist das Ina Quarz?"));
    assert!(open(&app, "/jobs").await.body.contains("Im Netz gefunden"));
}

#[tokio::test]
async fn a_link_is_only_a_proposal() {
    let reply = r#"{"reason":"Das ist der Kalender einer Stadt.","fits":"wrong"}"#;
    let (address, _, asked) = model(reply).await;
    let app = app(|c| with(c, address)).await;
    started(&app).await;
    let hall = happenings_store::Venue {
        id: "stadt".into(),
        name: "Stadt".into(),
        ..Default::default()
    };
    app.store.save_venue(&hall).await.unwrap();
    let c = app
        .store
        .add_channel("stadt", "http://127.0.0.1:9/", "web", 72);
    let c = c.await.unwrap();
    let doubt = happenings_store::RunResult::Doubtful("Hier stehen Events an 9 Orten.".into());
    app.store.finish_run(c, &doubt).await.unwrap();
    let before = open(&app, "/jobs").await.body;
    assert!(before.contains("Falscher Link") && !before.contains("Vorschlag der KI"));
    judge::next(&app).await.unwrap();
    judge::next(&app).await.unwrap();
    assert_eq!(asked.lock().unwrap().len(), 1);
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Vorschlag der KI: Falscher Link. Das ist der Kalender"));
    assert!(jobs.contains(r#"data-main name="art" value="weg""#));
    assert!(app.store.channel(c).await.unwrap().unwrap().doubt.is_some());
}

#[tokio::test]
async fn a_model_that_is_away_decides_nothing_and_only_curators_undo() {
    let app = app(|c| {
        with(c, "http://127.0.0.1:9/v1".into());
        c.admin_token = Some("geheim".into());
    })
    .await;
    let artist = nebula(&app).await;
    judge::next(&app).await.unwrap();
    assert!(app
        .store
        .verdict("artist", artist, 0)
        .await
        .unwrap()
        .is_none());
    let m = app.store.artist_match(artist).await.unwrap().unwrap();
    assert_eq!(m.state, "open");

    let v = Verdict {
        ..judge::blank("artist", artist, "m-8b")
    };
    app.store.save_verdict(&v).await.unwrap();
    let id = app.store.decided(1).await.unwrap()[0].id;
    let guest = app.store.create_profile("Gast", false).await.unwrap();
    let mut ben = Browser::new(&app);
    ben.open(&format!("/p/{}", guest.secret)).await;
    let r = ben.post(&format!("/jobs/ki/{id}/zurueck"), "").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(app.store.decided(1).await.unwrap().len(), 1);
}
