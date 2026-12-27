//! Exhibitions by house (issue 81).

use super::*;
use happenings_core::{EventCandidate, SchemaType};

fn run(title: &str, from: i64, until: i64) -> EventCandidate {
    let now = Utc::now();
    EventCandidate {
        schema_type: SchemaType::ExhibitionEvent,
        end_date: Some(now + Duration::days(until)),
        all_day: true,
        ..EventCandidate::new(title, now + Duration::days(from))
    }
}

#[tokio::test]
async fn cards_say_what_is_new_and_remember_what_was_good() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let haus = happenings_store::Venue {
        id: "haus".into(),
        name: "Kunsthaus".into(),
        ..Default::default()
    };
    app.store.save_venue(&haus).await.unwrap();
    let url = "https://haus.example";
    let c = app.store.add_channel("haus", url, "web", 72).await.unwrap();
    let shows = [
        run("Licht am Fluss", -5, 90),
        run("Alte Karten", -100, 9),
        run("Sammlung", -300, 300),
        run("Glas", 20, 80),
    ];
    for s in &shows {
        app.store.observe(c, "haus", s).await.unwrap();
    }
    // Read again a week later, the page names no first day. Nothing moves or doubles.
    for mut s in shows.clone() {
        s.start_date = s.start_date.max(Utc::now());
        app.store.observe(c, "haus", &s).await.unwrap();
    }
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(all.len(), 4);
    let id = |t: &str| all.iter().find(|e| e.title == t).unwrap().id;
    let sammlung = app.store.event(id("Sammlung")).await.unwrap().unwrap();
    assert!(sammlung.start_date < Utc::now() - Duration::days(299));
    assert!(sammlung.previous_start.is_none());

    let page = open(&app, "/museen").await.body;
    assert_eq!(
        page.matches("class=\"museum\"").count(),
        1,
        "one house, one card"
    );
    assert!(page.contains("<i>Neu</i>") && page.contains("<i>Noch 9 Tage</i>"));
    let new = open(&app, "/museen?zeig=neu").await.body;
    assert!(new.contains("Licht am Fluss") && !new.contains("Sammlung"));
    let ends = open(&app, "/museen?zeig=endet").await.body;
    assert!(ends.contains("Alte Karten") && !ends.contains("Licht am Fluss"));

    let licht = id("Licht am Fluss");
    post(
        &app,
        &format!("/event/{}/antwort", id("Glas")),
        "answer=yes",
    )
    .await;
    let want = open(&app, "/museen?zeig=will").await.body;
    assert!(want.contains("Glas") && !want.contains("Sammlung"));
    post(&app, &format!("/event/{licht}/gesehen"), "value=ja").await;
    assert!(open(&app, "/museen")
        .await
        .body
        .contains("Hat mir gefallen"));
    post(&app, &format!("/event/{licht}/gesehen"), "value=gefallen").await;
    assert_eq!(app.store.seen(me).await.unwrap()[&licht], Some(true));
    assert!(
        !open(&app, "/").await.body.contains("Licht am Fluss"),
        "off the wall"
    );
    let other = open(&app, &format!("/event/{}", id("Sammlung"))).await.body;
    assert!(other.contains("Bei Kunsthaus hat dir schon eine Ausstellung gefallen."));

    // The archive outlives the exhibition.
    app.store
        .tidy(Utc::now() + Duration::days(900))
        .await
        .unwrap();
    let seen = open(&app, "/museen?zeig=gesehen").await.body;
    assert!(seen.contains("Licht am Fluss") && !seen.contains("Sammlung"));
    post(&app, &format!("/event/{licht}/gesehen"), "value=weg").await;
    assert!(app.store.seen(me).await.unwrap().is_empty());
}

/// A house with pages for its exhibitions, as museums make them.
async fn house() -> String {
    let page = |title: &'static str, head: &'static str| {
        get(move || async move {
            Html(format!(
                r#"<head>{head}</head><h1>{title}</h1><p>Willi Baumeister und Franz Krause arbeiteten für eine Lackfabrik und machten aus ihren Proben Bilder.</p>"#
            ))
        })
    };
    let mut webp = std::io::Cursor::new(Vec::new());
    let green = image::RgbImage::from_pixel(1600, 1200, image::Rgb([10, 90, 60]));
    image::DynamicImage::ImageRgb8(green)
        .write_to(&mut webp, image::ImageFormat::WebP)
        .unwrap();
    let picture = webp.into_inner();
    let site = Router::new()
        .route("/farbe", page("Farbe", r#"<meta property="og:description" content="Willi Baumeister und Franz Krause arbeiteten für eine Lackfabrik"><meta property="og:image" content="/farbe.webp">"#))
        .route("/lack", page("Lack", r#"<meta property="og:description" content="Unser Haus liegt im Grünen und hat ein Café mit Terrasse"><meta property="og:image" content="/haus.webp">"#))
        .route("/leim", page("Leim", r#"<meta property="og:description" content="Unser Haus liegt im Grünen und hat ein Café mit Terrasse"><meta property="og:image" content="/haus.webp">"#))
        .route("/lehn", get(|| async {
            let long = "Mira Lehn baut aus Beton und Öl Maschinen, die atmen und tropfen. ".repeat(4);
            Html(format!(r#"<head><meta name="description" content="Hier finden Sie unsere aktuellen Ausstellungen im Haus"><meta property="og:image" content=""></head><h1>Mira Lehn</h1><p>Bis Mai</p><img src="/lehn.webp"><p>{long}</p>"#))
        }))
        .route("/{file}", get(move || async move { picture }))
        .route("/v1/chat/completions", axum::routing::post(|| async {
            let content = r#"{"description":null,"genres":[],"sales":[],"artists":["Willi Baumeister","Franz Krause","Pablo Picasso"]}"#;
            axum::Json(serde_json::json!({"choices": [{"message": {"content": content}}]}))
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    format!("http://{address}")
}

#[tokio::test]
async fn exhibitions_bring_a_picture_and_words_without_a_model() {
    let site = house().await;
    let app = app(|_| {}).await;
    started(&app).await;
    let haus = happenings_store::Venue {
        id: "haus".into(),
        name: "Kunsthaus".into(),
        ..Default::default()
    };
    app.store.save_venue(&haus).await.unwrap();
    let c = app
        .store
        .add_channel("haus", &site, "web", 72)
        .await
        .unwrap();
    for (title, path) in [
        ("Farbe", "farbe"),
        ("Lack", "lack"),
        ("Leim", "leim"),
        ("Mira Lehn", "lehn"),
    ] {
        let e = EventCandidate {
            url: Some(format!("{site}/{path}")),
            performers: vec!["Franz Krause".into()],
            ..run(title, -5, 90)
        };
        app.store.observe(c, "haus", &e).await.unwrap();
    }
    while app.store.due_preview(Utc::now()).await.unwrap().is_some() {
        crate::preview::next(&app).await.unwrap();
    }
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let id = |t: &str| all.iter().find(|e| e.title == t).unwrap().id;
    let farbe = id("Farbe");

    let page = open(&app, "/museen").await.body;
    assert_eq!(page.matches("show-pic").count(), 2, "the house is no work");
    // Nothing offered for links: what stands below the title.
    assert!(page.contains("Maschinen, die atmen") && !page.contains("Hier finden Sie"));
    assert!(!page.contains("Café mit Terrasse"));
    // The sheet is dyed after its picture. JPEG may change a shade.
    let dyed = page.split("--gp:#").nth(1).unwrap();
    assert!(dyed.contains("--gi:#ffffff"), "white on dark green");
    assert_eq!(page.matches("--gp:#").count(), 2);
    assert!(page.contains("machten aus ihren Proben Bilder"));
    let event = open(&app, &format!("/event/{farbe}")).await.body;
    assert!(event.contains("<h2>Künstler*innen</h2>") && !event.contains("Wer spielt"));
    assert!(
        event.contains(">127.0.0.1</a></figcaption>") && event.contains(&format!("{site}/farbe"))
    );
    let picture = format!("/event/{farbe}/vorschau.jpg");
    let r = Request::get(&picture).body(Body::empty()).unwrap();
    let r = pages::router(app.clone()).oneshot(r).await.unwrap();
    let jpeg = axum::body::to_bytes(r.into_body(), usize::MAX).await;
    let small = image::load_from_memory(&jpeg.unwrap()).unwrap();
    assert_eq!((small.width(), small.height()), (1000, 750));

    // Whoever runs the instance can do without. Then nothing of them stays.
    post(&app, "/betreiben/bilder", "on=0").await;
    assert!(!open(&app, "/museen").await.body.contains("show-pic"));
    assert_eq!(open(&app, &picture).await.status, StatusCode::NOT_FOUND);
    crate::preview::next(&app).await.unwrap();
    assert_eq!(open(&app, &picture).await.status, StatusCode::NOT_FOUND);
    post(&app, "/betreiben/bilder", "on=1").await;
    while app.store.due_preview(Utc::now()).await.unwrap().is_some() {
        crate::preview::next(&app).await.unwrap();
    }
    assert_eq!(open(&app, &picture).await.status, StatusCode::OK);
}

#[tokio::test]
async fn not_for_me_can_be_taken_back_in_the_same_place() {
    let app = app(|_| {}).await;
    started(&app).await;
    let haus = happenings_store::Venue {
        id: "haus".into(),
        name: "Kunsthaus".into(),
        ..Default::default()
    };
    app.store.save_venue(&haus).await.unwrap();
    let url = "https://haus.example";
    let c = app.store.add_channel("haus", url, "web", 72).await.unwrap();
    for title in ["Glas", "Karten"] {
        let show = run(title, -5, 90);
        app.store.observe(c, "haus", &show).await.unwrap();
    }
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let glas = all.iter().find(|e| e.title == "Glas").unwrap().id;
    let say = |answer: &'static str, from: &'static str| {
        let r = Request::post(format!("/event/{glas}/antwort"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::REFERER, format!("http://localhost{from}"))
            .body(Body::from(format!("answer={answer}")))
            .unwrap();
        call(&app, r)
    };
    let back = say("no", "/museen?zeig=neu&weg=99").await.location;
    assert_eq!(back, format!("/museen?zeig=neu&weg={glas}#a-{glas}"));
    let page = open(&app, back.split('#').next().unwrap()).await.body;
    assert!(page.contains("Doch zeigen: Glas") && page.contains("Karten"));
    assert!(!open(&app, "/museen").await.body.contains("Glas"));
    let refused = open(&app, "/museen?zeig=nichts").await.body;
    assert!(refused.contains("Doch zeigen: Glas") && !refused.contains("Karten"));
    let back = say("open", "/museen?weg=1").await.location;
    assert_eq!(back, format!("/museen#a-{glas}"));
    let page = open(&app, "/museen").await.body;
    assert!(page.contains("Nichts für mich: Glas") && !page.contains("Doch zeigen"));
}

#[tokio::test]
async fn whose_work_it_shows_is_found_out_later() {
    let site = house().await;
    let model = format!("{site}/v1");
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("m".into()))).await;
    started(&app).await;
    let haus = happenings_store::Venue {
        id: "haus".into(),
        name: "Kunsthaus".into(),
        ..Default::default()
    };
    app.store.save_venue(&haus).await.unwrap();
    let c = app
        .store
        .add_channel("haus", &site, "web", 72)
        .await
        .unwrap();
    let e = EventCandidate {
        url: Some(format!("{site}/farbe")),
        ..run("Farbe", -5, 90)
    };
    app.store.observe(c, "haus", &e).await.unwrap();
    crate::research::next(&app).await.unwrap();
    let id = app.store.upcoming(Utc::now()).await.unwrap()[0].id;
    let names = || async {
        let e = app.store.event(id).await.unwrap().unwrap();
        let mut names: Vec<_> = e.artists.into_iter().map(|a| a.name).collect();
        names.sort();
        names
    };
    assert_eq!(names().await, ["Franz Krause", "Willi Baumeister"]);
    let page = open(&app, &format!("/event/{id}")).await.body;
    assert!(page.contains("/kuenstler/"));

    // Pages read by older versions are read once more, see migration 0025.
    let later = Utc::now() + Duration::days(1);
    assert!(app.store.due_research(later).await.unwrap().is_empty());
    let mut old = app.store.research(id).await.unwrap().unwrap();
    (old.raw_hash, old.next_at) = (String::new(), Utc::now());
    app.store.save_research(&old).await.unwrap();
    assert_eq!(app.store.due_research(later).await.unwrap(), [id]);
    crate::research::next(&app).await.unwrap();
    assert!(app.store.due_research(later).await.unwrap().is_empty());
}
