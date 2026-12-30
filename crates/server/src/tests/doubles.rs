//! The same event from two sources that call it by different names (issue 24).

use super::*;
use crate::doubles;
use happenings_core::EventCandidate;
use happenings_store::Role;

/// Says about every pair what `reply` says at that moment. Counts the questions.
async fn judge(reply: Arc<Mutex<String>>) -> (String, Arc<Mutex<usize>>) {
    let asked = Arc::new(Mutex::new(0));
    let count = asked.clone();
    let site = Router::new().route(
        "/v1/chat/completions",
        axum::routing::post(move |body: String| async move {
            assert!(body.contains("Kneipenquiz") && body.contains("entry-2"));
            *count.lock().unwrap() += 1;
            let content = reply.lock().unwrap().clone();
            axum::Json(serde_json::json!({"choices": [{"message": {"content": content}}]}))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address, asked)
}

/// A venue whose own page and a city calendar tell of the same quiz.
async fn quiz(app: &App) -> [i64; 2] {
    let hall = happenings_store::Venue {
        id: "halle".into(),
        name: "Halle".into(),
        ..Default::default()
    };
    app.store.save_venue(&hall).await.unwrap();
    let start = Utc::now() + Duration::days(3);
    for (source, title) in [("halle", "Kneipenquiz"), ("stadt", "Das große Raten")] {
        let url = format!("https://{source}.example/");
        let channel = app.store.add_channel("halle", &url, "web", 72);
        let mut c = EventCandidate::new(title, start);
        c.source_uid = Some("1".into());
        c.provenance.source = url.clone();
        let channel = channel.await.unwrap();
        app.store.observe(channel, "halle", &c).await.unwrap();
    }
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    [all[0].id, all[1].id]
}

#[tokio::test]
async fn the_model_makes_one_of_two() {
    let reply = r#"{"reason":"Beides ist das Quiz in der Halle.","same":"yes"}"#;
    let (model, asked) = judge(Arc::new(Mutex::new(reply.into()))).await;
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("m-8b".into()))).await;
    started(&app).await;
    let [a, b] = quiz(&app).await;
    doubles::next(&app).await.unwrap();
    doubles::next(&app).await.unwrap();
    assert_eq!(*asked.lock().unwrap(), 1);
    let left = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!((left.len(), left[0].id), (1, a));

    // Links and calendars that know the other number still work.
    let old = open(&app, &format!("/event/{b}")).await;
    assert_eq!(old.location, format!("/event/{a}"));
    let me = app.store.owner().await.unwrap().unwrap();
    let mut settings = me.settings.clone();
    settings.invite_to = "ich@kalender.example".into();
    app.store.save_settings(me.id, &settings).await.unwrap();
    let uid = invites::uid(b, me.id);
    assert!(
        invites::take_reply(&app, &uid, "ich@kalender.example", Answer::Yes)
            .await
            .unwrap()
    );
    assert_eq!(app.store.answers(me.id).await.unwrap()[&a], Answer::Yes);

    let page = open(&app, &format!("/event/{a}")).await.body;
    assert!(page.contains("Aus 2 Quellen") && page.contains("Abtrennen"));
    let log = open(&app, "/quellen").await.body;
    assert!(log.contains("m-8b: Beides ist das Quiz"), "{log}");

    // It was wrong after all.
    let source = app.store.observations(a).await.unwrap()[1].id;
    let split = post(
        &app,
        &format!("/event/{a}/trennen"),
        &format!("quelle={source}"),
    )
    .await;
    let new = split.location;
    assert_eq!(new, format!("/event/{b}"), "the old address is right again");
    assert!(open(&app, &new).await.body.contains("Das große Raten"));
    doubles::next(&app).await.unwrap();
    assert_eq!(app.store.upcoming(Utc::now()).await.unwrap().len(), 2);
    assert_eq!(*asked.lock().unwrap(), 1, "what a person said stands");
}

/// The way to take back the only decision on the page.
async fn undo(app: &App) -> Answered {
    let v = app.store.decided(9).await.unwrap();
    assert_eq!(v.len(), 1);
    let path = format!("/jobs/ki/{}/zurueck", v[0].id);
    assert!(open(app, "/jobs").await.body.contains(&path));
    post(app, &path, "").await
}

#[tokio::test]
async fn what_the_model_cannot_tell_stays_two_until_a_person_says_more() {
    let reply = r#"{"reason":"Es fehlt eine <b>Beschreibung</b>.","same":"unsure"}"#;
    let (model, asked) = judge(Arc::new(Mutex::new(reply.into()))).await;
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("m-8b".into()))).await;
    started(&app).await;
    let [a, b] = quiz(&app).await;
    for _ in 0..2 {
        doubles::next(&app).await.unwrap();
    }
    assert_eq!(*asked.lock().unwrap(), 1);
    let jobs = open(&app, "/jobs").await.body;
    assert!(!jobs.contains("Hängt das doppelt?") && !jobs.contains("<b>Beschreibung"));
    assert!(jobs.contains("Von der KI entschieden") && jobs.contains("Zwei Events"));
    assert!(
        jobs.contains("Es fehlt eine") && jobs.contains("m-8b"),
        "{jobs}"
    );

    // Now a person wants to say it, and the model leaves it to them.
    assert_eq!(undo(&app).await.location, "/jobs#entschieden");
    doubles::next(&app).await.unwrap();
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Hängt das doppelt?") && !jobs.contains("Von der KI"));
    let r = post(&app, "/doppelt", &format!("a={a}&b={b}&was=zwei&jobs=true")).await;
    assert_eq!(r.location, "/jobs#braucht");
    assert!(!open(&app, "/jobs")
        .await
        .body
        .contains("Hängt das doppelt?"));
    assert_eq!(app.store.upcoming(Utc::now()).await.unwrap().len(), 2);
    assert_eq!(*asked.lock().unwrap(), 1);
    // And on second thought, from the page of the event.
    let page = open(&app, &format!("/event/{b}")).await.body;
    assert!(page.contains("Ist dasselbe"));
    let r = post(&app, "/doppelt", &format!("a={b}&b={a}&was=eins")).await;
    assert_eq!(r.location, format!("/event/{a}#quelle"));
}

#[tokio::test]
async fn a_merger_by_the_model_is_undone_on_the_jobs() {
    let reply = r#"{"reason":"Beides ist das Quiz.","same":"yes"}"#;
    let (model, asked) = judge(Arc::new(Mutex::new(reply.into()))).await;
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("m-8b".into()))).await;
    started(&app).await;
    let ids = quiz(&app).await;
    doubles::next(&app).await.unwrap();
    assert_eq!(app.store.upcoming(Utc::now()).await.unwrap().len(), 1);
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Dasselbe Event") && jobs.contains("Beides ist das Quiz."));
    undo(&app).await;
    doubles::next(&app).await.unwrap();
    let left = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(left.iter().map(|e| e.id).collect::<Vec<_>>(), ids);
    assert_eq!(*asked.lock().unwrap(), 1);
}

#[tokio::test]
async fn a_model_that_talks_nonsense_or_is_away_merges_nothing() {
    let reply = Arc::new(Mutex::new("Ja, bestimmt!".to_owned()));
    let (model, _) = judge(reply).await;
    for (url, tries) in [(model, 1), ("http://127.0.0.1:9/v1".to_owned(), 0)] {
        let app = app(|c| (c.llm_url, c.llm_model) = (Some(url), Some("m-8b".into()))).await;
        started(&app).await;
        let [a, b] = quiz(&app).await;
        doubles::next(&app).await.unwrap();
        let p = app.store.pair(a, b).await.unwrap().unwrap();
        assert_eq!((&*p.state, p.tries), ("open", tries));
        assert!(p.next_at > Utc::now());
        assert_eq!(app.store.upcoming(Utc::now()).await.unwrap().len(), 2);
    }
}

#[tokio::test]
async fn without_a_model_people_decide_and_only_those_who_may() {
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let [a, b] = quiz(&app).await;
    doubles::next(&app).await.unwrap();
    assert_eq!(app.store.open_pairs().await.unwrap().len(), 1);
    let guest = app.store.create_profile("Gast", false).await.unwrap();
    assert!(guest.role < Role::Curator);
    let entered = open(&app, &format!("/p/{}", guest.secret)).await;
    let cookie = entered.cookie.split(';').next().unwrap().to_owned();
    for (path, form) in [
        ("/doppelt".to_owned(), format!("a={a}&b={b}&was=eins")),
        (format!("/event/{a}/trennen"), "quelle=1".to_owned()),
    ] {
        let r = Request::post(path)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie)
            .body(Body::from(form))
            .unwrap();
        assert_eq!(call(&app, r).await.status, StatusCode::FORBIDDEN);
    }
    let r = Request::get(format!("/event/{a}"))
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    let page = call(&app, r).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("Ist dasselbe"));
    assert_eq!(app.store.upcoming(Utc::now()).await.unwrap().len(), 2);
}
