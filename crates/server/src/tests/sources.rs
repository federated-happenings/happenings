//! What people tell us about a source (issue 85).

use super::*;
use axum::http::header;
use axum::response::IntoResponse;

/// As the last thing asked: the model is switched off.
const AWAY: &str = "away";

/// An organiser on the road, a venue that draws its programme, a map and a model that sees.
async fn town() -> (String, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let day = Utc::now() + Duration::days(9);
    let (printed, iso) = (day.format("%d.%m.%Y"), day.format("%Y-%m-%d"));
    let tickets = format!(
        "<h1>Fakten live, alle Termine der Tour und wo es Karten gibt</h1>
         <p>{printed} FAKTEN LIVE Köln, Gloria</p><p>{printed} FAKTEN LIVE Berlin, Tempodrom</p>
         <p>{printed} FAKTEN LIVE Hamburg, Ort folgt <a href=\"/karten/hamburg\">Karten</a></p>"
    );
    let tour = format!(
        r#"{{"events":[
            {{"title":"FAKTEN LIVE","start":"{iso}T20:00","venue":"Gloria","city":"Köln"}},
            {{"title":"FAKTEN LIVE","start":"{iso}T20:00","venue":"Tempodrom","city":"Berlin"}},
            {{"title":"FAKTEN LIVE Hamburg","start":"{iso}T20:00","venue":null,"city":"Hamburg","link":0}}
        ],"open":[]}}"#
    );
    let drawn =
        format!(r#"{{"events":[{{"title":"Kakaozeremonie","start":"{iso}T19:00"}}],"open":[]}}"#);
    let words = format!("{printed} 19 Uhr Kakaozeremonie");
    let mut jpeg = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(400, 500)
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    let jpeg = jpeg.into_inner();
    let shop = format!(
        r#"<h1>FAKTEN LIVE Hamburg</h1><p>Alle Karten für den Abend mit den Fakten, es gibt noch welche an der Kasse und hier.</p>
        <script type="application/ld+json">{{"@context":"https://schema.org","@type":"Event","name":"FAKTEN LIVE Hamburg","startDate":"{iso}T20:00:00+01:00",
        "location":{{"@type":"Place","name":"Centralkomitee","address":{{"@type":"PostalAddress","addressLocality":"Hamburg"}}}}}}</script>"#
    );
    let site = Router::new()
        .route("/tickets", get(move || async move { Html(tickets) }))
        .route("/karten/hamburg", get(move || async move { Html(shop) }))
        .route(
            "/kalender",
            get(|| async { Html(r#"<h1>Unser Kalender</h1><img src=/logo.jpg><img src=/programm.jpg alt="">"#) }),
        )
        .route(
            "/programm.jpg",
            get(move || async move { ([(header::CONTENT_TYPE, "image/jpeg")], jpeg) }),
        )
        .route(
            "/karte",
            get(|q: axum::extract::RawQuery| async move {
                let q = q.0.unwrap_or_default();
                let (lat, city) = match q {
                    q if q.contains("Berlin") => ("52.5", "Berlin"),
                    q if q.contains("Hamburg") => ("53.5", "Hamburg"),
                    _ => ("50.9", "Köln"),
                };
                axum::Json(serde_json::json!([{"lat": lat, "lon": "7.0", "name": "", "address": {"city": city}}]))
            }),
        )
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |body: String| async move {
                let content = if body.contains("image_url") {
                    words
                } else if body.contains("FAKTEN") {
                    tour
                } else if body.contains("Kakaozeremonie") {
                    drawn
                } else {
                    r#"{"events":[],"open":[]}"#.to_owned()
                };
                let mut seen = seen.lock().unwrap();
                if seen.last().is_some_and(|b| b == AWAY) {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
                seen.push(body);
                axum::Json(serde_json::json!({"choices": [{"message": {"content": content}}]}))
                    .into_response()
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address, asked)
}

async fn reads(site: &str) -> App {
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(format!("{site}/v1")), Some("test-8b".into()));
        c.geocoder_url = format!("{site}/karte");
    })
    .await;
    started(&app).await;
    app
}

#[tokio::test]
async fn an_organiser_brings_events_to_their_places() {
    let (site, asked) = town().await;
    let app = reads(&site).await;
    let form = format!("url={site}/tickets&name=Fakten&roams=1&cities=K%C3%B6ln&hint=Nur+die+Tour");
    add(&app, &form).await;
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(events.len(), 1, "only Köln");
    assert_eq!(events[0].venue_id, "gloria");
    assert_eq!(events[0].organisers[0].1, "Fakten");
    assert!(asked.lock().unwrap()[0].contains("About this page: Nur die Tour"));

    let page = open(&app, &format!("/event/{}", events[0].id)).await.body;
    assert!(page.contains("Veranstaltet es hier") && page.contains("/ort/fakten"));
    let page = open(&app, "/ort/fakten").await.body;
    assert!(page.contains("FAKTEN LIVE") && page.contains("kein fester Ort"));
    let gloria = open(&app, &format!("/ort/{}", events[0].venue_id))
        .await
        .body;
    assert!(gloria.contains("Fakten"));

    // Another city: what is no longer wanted goes, and the page is read again.
    let c = app.store.channels().await.unwrap();
    let own = c.iter().find(|c| c.venue_id == "fakten").unwrap();
    let to = format!("/ort/fakten/quelle/{}", own.id);
    post(&app, &to, "roams=1&cities=Berlin,+Hamburg").await;
    settled(&app).await;
    let mut at: Vec<String> = app
        .store
        .upcoming(Utc::now())
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.venue_id)
        .collect();
    at.sort();
    assert_eq!(
        at,
        ["fakten", "tempodrom"],
        "without a hall it stays with the organiser"
    );

    // But everybody can see in which city it is.
    let find = |all: Vec<happenings_store::EventRow>| {
        all.into_iter()
            .find(|e| e.title.contains("Hamburg"))
            .unwrap()
    };
    let hamburg = find(app.store.upcoming(Utc::now()).await.unwrap());
    assert_eq!(hamburg.spot().unwrap().city, "Hamburg");
    assert_eq!(hamburg.spot().unwrap().at.lat, 53.5);
    let page = open(&app, &format!("/event/{}", hamburg.id)).await.body;
    assert!(page.contains("<small>Hamburg</small>") && !page.contains("Route"));

    // The page with the tickets knows the hall.
    let url = hamburg.url.clone().unwrap();
    let shop = app.reader.read(&url).await.unwrap().candidates;
    crate::tour::move_in(&app, &hamburg, shop).await.unwrap();
    let there = find(app.store.upcoming(Utc::now()).await.unwrap());
    assert_eq!(
        (there.id, there.venue_id.as_str()),
        (hamburg.id, "centralkomitee")
    );
    assert_eq!(there.organisers[0].1, "Fakten");
    let own = app.store.channel(own.id).await.unwrap().unwrap();
    app.store.set_rules(own.id, &own.rules).await.unwrap();
    let own = app.store.channel(own.id).await.unwrap().unwrap();
    schedule::run(&app, &own).await.unwrap().unwrap();
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(all.len(), 2, "read again, it is the same event");
    assert_eq!(find(all).venue_id, "centralkomitee");
}

#[tokio::test]
async fn events_stay_until_they_have_a_new_place() {
    let (site, asked) = town().await;
    let app = reads(&site).await;
    add(&app, &format!("url={site}/tickets&name=Fakten")).await;
    let events = || async {
        let all = app.store.upcoming(Utc::now()).await.unwrap();
        let mut all: Vec<_> = all.into_iter().map(|e| (e.id, e.venue_id)).collect();
        all.sort();
        all
    };
    let before = events().await;
    assert_eq!(before.len(), 2);
    assert!(before.iter().all(|e| e.1 == "fakten"));
    let id = app.store.channels().await.unwrap()[0].id;
    let own = || async { app.store.channel(id).await.unwrap().unwrap() };

    asked.lock().unwrap().push(AWAY.into());
    let to = format!("/ort/fakten/quelle/{id}");
    let roams = "roams=1&cities=K%C3%B6ln,+Hamburg";
    post(&app, &to, roams).await;
    settled(&app).await;
    assert_eq!(events().await, before, "nobody could read the page");
    assert!(own().await.unsorted && own().await.last_error.is_some());
    let page = open(&app, "/ort/fakten").await.body;
    assert!(page.contains("bis die Seite neu gelesen ist"));
    // Whoever changes their mind has lost nothing either.
    post(&app, &to, "").await;
    settled(&app).await;
    assert!(!own().await.unsorted);
    post(&app, &to, roams).await;
    settled(&app).await;
    assert_eq!(events().await, before);

    asked.lock().unwrap().pop();
    schedule::run(&app, &own().await).await.unwrap().unwrap();
    let after = events().await;
    assert_eq!(after.len(), 2, "{after:?}");
    assert!(after.iter().any(|e| e.1 == "gloria"));
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let hamburg = all.iter().find(|e| e.title.contains("Hamburg")).unwrap();
    assert!(before.contains(&(hamburg.id, "fakten".into())), "the same");
    assert_eq!(hamburg.spot().unwrap().city, "Hamburg");
    assert!(!own().await.unsorted);
    schedule::run(&app, &own().await).await.unwrap().unwrap();
    assert_eq!(events().await, after);
}

#[tokio::test]
async fn only_what_the_lines_ask_for() {
    let (site, _) = town().await;
    let app = reads(&site).await;
    add(
        &app,
        &format!("url={site}/tickets&name=Halle&only_with=Gysi%0AHamburg"),
    )
    .await;
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "FAKTEN LIVE Hamburg");
    let c = app.store.channels().await.unwrap().remove(0);
    post(
        &app,
        &format!("/ort/halle/quelle/{}", c.id),
        "only_with=Gysi",
    )
    .await;
    assert!(app.store.upcoming(Utc::now()).await.unwrap().is_empty());
    let page = open(&app, "/ort/halle").await.body;
    assert!(page.contains("Gysi</textarea>"));
    // Nobody changes the source of another place.
    let r = post(&app, &format!("/ort/anders/quelle/{}", c.id), "cities=Bonn").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_programme_in_pictures_is_read() {
    let (site, asked) = town().await;
    let app = reads(&site).await;
    add(&app, &format!("url={site}/kalender&name=Ursprung")).await;
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(events.len(), 1, "{:?}", app.store.channels().await.unwrap());
    assert_eq!(events[0].title, "Kakaozeremonie");
    let n = asked.lock().unwrap().len();
    let looked = asked
        .lock()
        .unwrap()
        .iter()
        .filter(|b| b.contains("image_url"))
        .count();
    assert_eq!(looked, 1, "not the logo");
    let c = app.store.channels().await.unwrap().remove(0);
    schedule::run(&app, &c).await.unwrap().unwrap();
    assert_eq!(
        asked.lock().unwrap().len(),
        n,
        "the same picture is not looked at twice"
    );
}

#[tokio::test]
async fn without_a_home_people_are_told_and_later_it_is_found() {
    let (site, _) = town().await;
    let app = reads(&site).await;
    // The map did not answer when somebody typed where they live.
    let mut me = app.store.owner().await.unwrap().unwrap();
    me.settings.place = "Köln".into();
    (me.settings.lat, me.settings.lon) = (None, None);
    app.store.save_settings(me.id, &me.settings).await.unwrap();
    add(&app, &format!("url={site}/tickets&name=Fakten&roams=1")).await;
    let near = |all: Vec<happenings_store::EventRow>| {
        all.iter().filter(|e| e.venue_id == "gloria").count()
    };
    assert_eq!(near(app.store.upcoming(Utc::now()).await.unwrap()), 0);
    assert!(open(&app, "/ort/fakten")
        .await
        .body
        .contains("Events fehlen"));
    assert!(open(&app, "/")
        .await
        .body
        .contains("steht nicht auf der Karte"));

    crate::whereabouts::homes(&app).await.unwrap();
    assert!(!open(&app, "/")
        .await
        .body
        .contains("steht nicht auf der Karte"));
    assert!(!open(&app, "/ort/fakten")
        .await
        .body
        .contains("Events fehlen"));
    assert!(
        crate::schedule::due(&app, Utc::now())
            .await
            .unwrap()
            .is_empty(),
        "not at once"
    );
    let later = crate::schedule::due(&app, Utc::now() + Duration::hours(2)).await;
    let own = later.unwrap().remove(0);
    assert_eq!(own.venue_id, "fakten");
    crate::schedule::run(&app, &own).await.unwrap().unwrap();
    assert_eq!(near(app.store.upcoming(Utc::now()).await.unwrap()), 1);
}
