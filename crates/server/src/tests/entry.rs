//! Events people enter themselves (issue 82).

use super::*;

/// A model that sees pictures and fills in forms. Keeps what it was asked.
async fn clerk(reply: serde_json::Value) -> (String, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let site = Router::new().route(
        "/v1/chat/completions",
        axum::routing::post(move |body: String| async move {
            let picture = body.contains("image_url");
            seen.lock().unwrap().push(body);
            let content = match picture {
                true => "SOMMERFEST\nHof 12, Sa 9.1., 15 Uhr".to_owned(),
                false => reply.to_string(),
            };
            axum::Json(serde_json::json!({"choices": [{"message": {"content": content}}]}))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address, asked)
}

fn in_days(n: i64) -> String {
    (Utc::now() + Duration::days(n))
        .format("%Y-%m-%d")
        .to_string()
}

#[tokio::test]
async fn a_private_event_is_seen_by_one_person_only() {
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let mut anna = Browser::new(&app);
    anna.post("/login", "token=geheim").await;
    anna.post("/start", "section=kalender").await;
    let made = app.store.create_profile("Ben", false).await.unwrap();
    let mut ben = Browser::new(&app);
    ben.open(&format!("/p/{}", made.secret)).await;
    ben.post("/start", "section=kalender").await;

    let form = format!(
        "wer=ich&dabei=1&title=Geburtstag+von+Mia&date={}&time=15:00&venue=Bei+Mia&address=Luisenstr.+3&city=Haan&artists=Onkel+Otto",
        in_days(5)
    );
    let to = ben.post("/neu", &form).await.location;
    let page = ben.open(&to).await.body;
    assert!(page.contains("Nur du siehst dieses Event") && page.contains("Luisenstr. 3"));
    assert!(page.contains("Mit Onkel Otto"), "a guest is no artist");
    for path in ["/?ansicht=kalender", "/dabei", "/suche?q=mia"] {
        assert!(
            ben.open(path).await.body.contains("Geburtstag von Mia"),
            "{path}"
        );
    }

    // The owner of the instance does not see it anywhere, nor its place.
    assert_eq!(anna.open(&to).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        anna.open(&format!("{to}/bild.png")).await.status,
        StatusCode::NOT_FOUND
    );
    let answer = anna.post(&format!("{to}/antwort"), "answer=yes").await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    for path in [
        "/",
        "/orte",
        "/suche?q=mia",
        "/jobs",
        "/neu",
        "/api/v1/events",
    ] {
        assert!(!anna.open(path).await.body.contains("Bei Mia"), "{path}");
        assert!(
            !anna.open(path).await.body.contains("Geburtstag von"),
            "{path}"
        );
    }
    assert!(app.store.upcoming(Utc::now()).await.unwrap().is_empty());
    assert!(app.store.venues().await.unwrap().is_empty());
    assert!(app.store.placeless(Utc::now()).await.unwrap().is_none());
    assert!(app
        .store
        .shared_events(Utc::now())
        .await
        .unwrap()
        .is_empty());

    // It can be changed, also to say less, and Ben's yes stays.
    let id: i64 = to.trim_start_matches("/event/").parse().unwrap();
    assert_eq!(
        anna.open(&format!("{to}/bearbeiten")).await.status,
        StatusCode::NOT_FOUND
    );
    let form = format!(
        "wer=ich&title=Mias+Fest&date={}&venue=Bei+Mia&address=Luisenstr.+3&city=Haan",
        in_days(6)
    );
    ben.post(&format!("{to}/bearbeiten"), &form).await;
    let e = app.store.event_for(id, made.id).await.unwrap().unwrap();
    assert_eq!(
        (&*e.title, e.all_day, e.description),
        ("Mias Fest", true, None)
    );
    assert_eq!(app.store.answers(made.id).await.unwrap().len(), 1);

    // Members do not speak for others here.
    let form = format!("wer=hier&title=Fest&date={}&venue=Hof", in_days(6));
    assert_eq!(ben.post("/neu", &form).await.status, StatusCode::FORBIDDEN);

    // It goes with its person.
    app.store.delete_profile(made.id).await.unwrap();
    assert!(app.store.event_for(id, made.id).await.unwrap().is_none());
}

#[tokio::test]
async fn an_event_for_all_meets_what_the_venue_says() {
    let app = app(|_| {}).await;
    started(&app).await;
    let day = in_days(8);
    let circle = format!("wer=hier&title=Hinterhof-Session&date={day}&time=20:00&venue=Hof+12");
    let to = post(&app, "/neu", &circle).await.location;
    assert!(open(&app, &to)
        .await
        .body
        .contains("Alle auf dieser Instanz"));
    assert!(app
        .store
        .shared_events(Utc::now())
        .await
        .unwrap()
        .is_empty());
    assert!(open(&app, "/orte").await.body.contains("Hof 12"));

    // Later the venue's own website has it, too: one event, and no secret any more.
    let own = app
        .store
        .add_channel("hof-12", "https://hof.example/", "web", 72)
        .await
        .unwrap();
    let id: i64 = to.trim_start_matches("/event/").parse().unwrap();
    let known = app.store.event(id).await.unwrap().unwrap();
    let said = happenings_core::EventCandidate::new("Hinterhof-Session", known.start_date);
    app.store.observe(own, "hof-12", &said).await.unwrap();
    let e = app.store.event(id).await.unwrap().unwrap();
    assert_eq!(e.visibility, "public");
    let shared = app.store.shared_events(Utc::now()).await.unwrap();
    assert_eq!(shared.len(), 1);
    assert_eq!(
        shared[0].candidate.visibility,
        happenings_core::Visibility::Public
    );
    let edit = open(&app, &format!("{to}/bearbeiten")).await;
    assert_eq!(edit.status, StatusCode::FORBIDDEN, "it is the venue's now");

    // What is wrong is said, and what was typed is kept.
    let slip = post(&app, "/neu", "wer=alle&title=Ohne+Tag&date=&venue=Hof+12").await;
    assert!(slip.body.contains("Wann ist es?") && slip.body.contains(r#"value="Ohne Tag""#));

    // An exhibition of which only the end is known.
    let form = format!(
        "wer=alle&title=Wasser&date=&until={}&venue=Museum&kind=ExhibitionEvent",
        in_days(40)
    );
    let to = post(&app, "/neu", &form).await.location;
    let id: i64 = to.trim_start_matches("/event/").parse().unwrap();
    assert!(app.store.event(id).await.unwrap().unwrap().is_run());
}

#[tokio::test]
async fn a_flyer_fills_the_form_and_is_gone() {
    let note = |title: &str| {
        serde_json::json!({"title": title, "start": format!("{}T15:00", in_days(9)), "end": "",
            "kind": "SocialEvent", "price": "frei", "description": "", "artists": [],
            "venue": "Hof 12", "address": "", "city": "Haan"})
    };
    let reply = serde_json::json!({"events": [note("Sommerfest"), note("Aufräumen")]});
    let (model, asked) = clerk(reply).await;
    let app = app(|c| {
        c.llm_url = Some(model);
        c.llm_model = Some("klein".into());
        c.llm_vision = Some("sehend".into());
    })
    .await;
    started(&app).await;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(40, 40)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let mut body = b"--x\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\nGehen wir hin?\r\n--x\r\nContent-Disposition: form-data; name=\"bild\"; filename=\"f.png\"\r\nContent-Type: image/png\r\n\r\n".to_vec();
    body.extend(png.into_inner());
    body.extend(b"\r\n--x--\r\n");
    let r = Request::post("/neu/lesen")
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x")
        .body(Body::from(body))
        .unwrap();
    let page = call(&app, r).await.body;
    assert!(
        page.contains("2 Events gefunden") && page.contains(r#"value="Aufräumen""#),
        "{page}"
    );
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2);
        assert!(asked[0].contains("sehend") && asked[0].contains("data:image/jpeg"));
        assert!(asked[1].contains("SOMMERFEST") && asked[1].contains("Gehen wir hin?"));
    }
    assert!(
        app.store.upcoming(Utc::now()).await.unwrap().is_empty(),
        "nothing without a yes"
    );

    // Only what is ticked is entered.
    let one =
        |title: &str, take: &str| format!("&title={title}{take}&date={}&venue=Hof+12", in_days(9));
    let form = format!(
        "model=klein&wer=hier{}{}",
        one("Sommerfest", "&take=1"),
        one("Putzen", "")
    );
    assert_eq!(
        post(&app, "/neu", &form).await.status,
        StatusCode::SEE_OTHER
    );
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(events.len(), 1);
    let seen = app.store.observations(events[0].id).await.unwrap();
    assert_eq!(
        (&*seen[0].extractor, seen[0].model.as_deref()),
        ("hand", Some("klein"))
    );
}
