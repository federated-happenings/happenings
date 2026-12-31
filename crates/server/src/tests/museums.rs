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
    post(&app, "/quellen/bilder", "on=0").await;
    assert!(!open(&app, "/museen").await.body.contains("show-pic"));
    assert_eq!(open(&app, &picture).await.status, StatusCode::NOT_FOUND);
    crate::preview::next(&app).await.unwrap();
    assert_eq!(open(&app, &picture).await.status, StatusCode::NOT_FOUND);
    post(&app, "/quellen/bilder", "on=1").await;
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

/// The programme of a museum as it declares it. `hour` is when its tour with tickets begins.
fn programme(hour: Arc<Mutex<u32>>) -> Router {
    Router::new().route(
        "/programm",
        get(move || async move {
            let day = |n: i64| (Utc::now() + Duration::days(n)).format("%Y-%m-%d").to_string();
            let hour = *hour.lock().unwrap();
            let entry = |kind: &str, title: &str, path: &str, from: String, until: Option<String>| {
                let until = until.map_or(String::new(), |u| format!(r#","endDate":"{u}""#));
                format!(r#"{{"@type":"{kind}","name":"{title}","url":"/{path}","startDate":"{from}"{until}}}"#)
            };
            let all = [
                entry("ExhibitionEvent", "Licht am Fluss", "licht", day(5), Some(day(90))),
                entry("Event", "Film als Form", "form", day(6), Some(day(80))),
                entry("Event", "Führung durch die Ausstellung", "fuehrung", format!("{}T{hour}:00:00Z", day(7)), None),
                entry("MusicEvent", "Konzert im Park", "konzert", format!("{}T18:00:00Z", day(8)), None),
            ];
            Html(format!(
                r#"<meta property="og:site_name" content="Museum am Fluss"><title>Programm</title><script type="application/ld+json">[{}]</script>"#,
                all.join(",")
            ))
        }),
    )
}

async fn titles(app: &App) -> Vec<String> {
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let mut all: Vec<_> = all.into_iter().map(|e| e.title).collect();
    all.sort();
    all
}

async fn serve(site: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    format!("http://{address}/programm")
}

const SHOWS: [&str; 2] = ["Film als Form", "Licht am Fluss"];

#[tokio::test]
async fn a_new_museum_is_read_for_its_exhibitions() {
    let url = serve(programme(Arc::new(Mutex::new(14)))).await;
    let app = app(|_| {}).await;
    started(&app).await;
    let form = open(&app, &format!("/orte/neu?url={url}")).await.body;
    assert!(form.contains(r#"name="exhibitions" value="1" checked"#));
    // One tap on a suggestion has no such form.
    add(&app, &format!("url={url}&name=Museum+am+Fluss")).await;
    assert_eq!(titles(&app).await, SHOWS);
    let page = open(&app, "/museen").await.body;
    assert!(
        SHOWS.iter().all(|t| page.contains(t)),
        "both are exhibitions"
    );
    assert!(!page.contains("Nur Ausstellungen lesen?"), "nothing to ask");

    // Off, and everything comes.
    let c = app.store.channels().await.unwrap()[0].clone();
    let to = format!("/ort/{}/quelle/{}", c.venue_id, c.id);
    post(&app, &to, "").await;
    settled(&app).await;
    assert_eq!(titles(&app).await.len(), 4);
    post(&app, &to, "exhibitions=1").await;
    settled(&app).await;
    assert_eq!(titles(&app).await, SHOWS);
}

#[tokio::test]
async fn whoever_adds_a_museum_can_say_no() {
    let url = serve(programme(Arc::new(Mutex::new(14)))).await;
    let app = app(|_| {}).await;
    started(&app).await;
    add(&app, &format!("url={url}&name=Museum+am+Fluss&gewaehlt=1")).await;
    assert_eq!(titles(&app).await.len(), 4);
}

#[tokio::test]
async fn museums_from_before_are_asked_about_once_and_keep_what_was_answered() {
    let hour = Arc::new(Mutex::new(14));
    let url = serve(programme(hour.clone())).await;
    let app = app(|_| {}).await;
    let me = started(&app).await;
    for name in ["Museum am Fluss", "Park"] {
        add(&app, &format!("url={url}&name={name}&gewaehlt=1")).await;
    }
    let park = app.store.channels().await.unwrap();
    let park = park.iter().find(|c| c.venue_id == "park").unwrap().id;
    app.store.ask_again().await.unwrap();
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let tour = all
        .iter()
        .find(|e| e.title.starts_with("Führung") && e.venue_id != "park")
        .unwrap();
    app.store
        .answer(me, tour.id, happenings_core::Answer::Yes, "web")
        .await
        .unwrap();

    let page = open(&app, "/museen").await.body;
    assert!(page.contains("1 Veranstaltung geht, 1 bleibt"), "{page}");
    assert!(page.contains("2 Veranstaltungen gehen"));
    assert_eq!(page.matches(r#"name="quelle""#).count(), 2);
    assert!(
        page.contains(&format!(r#"name="quelle" value="{park}"><"#)),
        "not ticked"
    );

    let own = app.store.channels().await.unwrap();
    let own = own.iter().find(|c| c.id != park).unwrap().id;
    post(&app, "/museen/ausstellungen", &format!("quelle={own}")).await;
    let left = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(left.iter().filter(|e| e.venue_id == "park").count(), 4);
    assert_eq!(left.iter().filter(|e| e.venue_id != "park").count(), 3);
    let page = open(&app, "/museen").await.body;
    assert!(!page.contains("Nur Ausstellungen lesen?"), "asked once");

    // The tour they go to moves. They hear of it, and the concert stays away.
    *hour.lock().unwrap() = 16;
    let c = app.store.channel(own).await.unwrap().unwrap();
    schedule::run(&app, &c).await.unwrap().unwrap();
    let moved = app.store.event(tour.id).await.unwrap().unwrap();
    assert_eq!(moved.start_date - tour.start_date, Duration::hours(2));
    let left = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(left.iter().filter(|e| e.venue_id != "park").count(), 3);
}
