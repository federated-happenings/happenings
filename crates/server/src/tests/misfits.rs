//! Links that are not what somebody took them for (ADR 0063).

use super::*;

const LOOK: &str = "Es ist noch nichts angelegt";

fn day(n: i64) -> String {
    (Utc::now() + Duration::days(n))
        .format("%Y-%m-%d")
        .to_string()
}

/// A calendar with an event at each of `n` places.
fn city(n: i64) -> String {
    let event = |i: i64| {
        let at = (Utc::now() + Duration::days(i + 1)).format("%Y%m%dT190000Z");
        format!("BEGIN:VEVENT\r\nUID:{i}\r\nSUMMARY:Abend {i}\r\nDTSTART:{at}\r\nLOCATION:Haus {i}\\, Weg {i}\r\nEND:VEVENT\r\n")
    };
    let all: String = (1..=n).map(event).collect();
    format!("BEGIN:VCALENDAR\r\n{all}END:VCALENDAR\r\n")
}

async fn web() -> String {
    let page = |html: String| get(move || async move { Html(html) });
    let ld = |json: String, html: &str| {
        format!(r#"<script type="application/ld+json">{json}</script>{html}"#)
    };
    let gig = |name: &str, place: &str, n: i64| {
        format!(
            r#"{{"@type":"MusicEvent","name":"{name}","startDate":"{}T20:00:00+01:00","location":{{"@type":"Place","name":"{place}"}}}}"#,
            day(n)
        )
    };
    let all: Vec<_> = (1..=9)
        .map(|n| gig(&format!("Abend {n}"), &format!("Haus {n}"), n))
        .collect();
    let site = Router::new()
        .route(
            "/stadt",
            page(ld(format!("[{}]", all.join(",")), "<h1>Was geht</h1>")),
        )
        .route(
            "/event/moire",
            page(ld(gig("Moiré", "Hof 12", 9), "<h1>Moiré live</h1>")),
        )
        // A programme may have a single event, too.
        .route(
            "/programm",
            page(ld(gig("Moiré", "Hof 12", 9), "<h1>Programm</h1>")),
        )
        .route(
            "/artikel",
            page(ld(
                r#"{"@type":"NewsArticle"}"#.into(),
                "<h1>Neuer Club</h1>",
            )),
        )
        // Most venues declare nothing.
        .route(
            "/programm/moire-meets-probe",
            page("<title>Moiré meets Probe | Hof 12</title><h2>Moiré meets Probe</h2><p>Sa 9.1., 20 Uhr".into()),
        )
        // The website stands first, and the heading is about something else.
        .route(
            "/programm/new-years-eve-feat-moire-11976",
            page("<title>Hof 12 | New Year's Eve 2026 feat. Moiré</title><h2>Late Night</h2>".into()),
        )
        // Only the event says its name.
        .route(
            "/schedule/2026-12-31-new-year-s-eve",
            page(ld(
                gig("New Year's Eve", "Hof 12", 9),
                "<title>Clubnight 31.12.26 – Hof 12</title>",
            )),
        )
        .route("/event.php", page("<h1>Suche</h1><h2>Silvester</h2>".into()))
        // The programme of a house whose only event has the house in its name.
        .route(
            "/kalender",
            page(ld(
                gig("Hof 12 Sommerfest", "Hof 12", 9),
                "<title>Hof 12 | Kalender</title>",
            )),
        )
        // Its card is about the page, the place is only named.
        .route(
            "/veranstaltungen/nuesse",
            page(ld(
                r#"{"@graph":[{"@type":"Event"},{"@type":"EventVenue","name":"Hof 12"}]}"#.into(),
                r#"<meta property="og:type" content="event"><h1>Drei Haselnüsse</h1>"#,
            )),
        )
        .route(
            "/programm/konzerte",
            page("<h1>Konzerte</h1><p>9.1. Moiré, 10.1. Probe".into()),
        )
        .route("/still", page("<h1>Hallo</h1>".into()))
        .route("/flyer.pdf", get(|| async { "%PDF-1.7 x" }))
        .route("/stadt.ics", get(|| async { city(9) }))
        .fallback(|| async { StatusCode::NOT_FOUND });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    address
}

#[tokio::test]
async fn a_look_says_what_does_not_fit() {
    let site = web().await;
    let app = app(|_| {}).await;
    started(&app).await;
    let look = |link: String| {
        let app = app.clone();
        async move { open(&app, &format!("/orte/neu?url={link}")).await.body }
    };
    for (link, says) in [
        (format!("{site}/stadt"), "Events vieler Orte"),
        (
            "https://www.eventim.de/city/haan".into(),
            "Events vieler Orte",
        ),
        (format!("{site}/event/moire"), "eines einzelnen Events"),
        (
            format!("{site}/programm/moire-meets-probe"),
            "eines einzelnen Events",
        ),
        (
            format!("{site}/veranstaltungen/nuesse"),
            "eines einzelnen Events",
        ),
        (
            format!("{site}/programm/new-years-eve-feat-moire-11976"),
            "eines einzelnen Events",
        ),
        (
            format!("{site}/schedule/2026-12-31-new-year-s-eve"),
            "eines einzelnen Events",
        ),
        (
            format!("{site}/event.php?id=055dc6"),
            "eines einzelnen Events",
        ),
        (format!("{site}/artikel"), "nach einem Artikel"),
        (
            "https://de.wikipedia.org/wiki/Haan".into(),
            "über einen Ort",
        ),
    ] {
        let page = look(link.clone()).await;
        assert!(page.contains(says) && page.contains(LOOK), "{link}: {page}");
        assert!(page.contains("Trotzdem hinzufügen"));
        assert!(page.contains(r#"name="trotzdem""#));
    }
    let event = look(format!("{site}/event/moire")).await;
    assert!(event.contains(r#"href="/neu?url="#) && event.contains("Startseite ansehen"));

    let fine = look(format!("{site}/programm")).await;
    assert!(!fine.contains(LOOK) && !fine.contains("keine Termine"));
    let house = look(format!("{site}/kalender")).await;
    assert!(!house.contains(LOOK));
    let concerts = look(format!("{site}/programm/konzerte")).await;
    assert!(!concerts.contains(LOOK));
    // No dates is a hint, no obstacle.
    let still = look(format!("{site}/still")).await;
    assert!(still.contains("Wir sehen hier keine Termine") && !still.contains(LOOK));
    let file = look(format!("{site}/flyer.pdf")).await;
    assert!(file.contains("eine Datei") && !file.contains("Hinzufügen und folgen"));
    // A profile belongs to somebody. It is never a venue.
    let profile = look("https://www.instagram.com/hof12".into()).await;
    assert!(profile.contains("Ein Profil") && !profile.contains(r#"value="ort""#));
    assert!(app.store.venues().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_model_knows_misfits_too() {
    let site = web().await;
    let model = Router::new().route(
        "/v1/chat/completions",
        axum::routing::post(|| async {
            let content = r#"{"kind":"other","name":""}"#;
            axum::Json(serde_json::json!({"choices": [{"message": {"content": content}}]}))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, model).await.unwrap() });
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(address), Some("test-8b".into()));
    })
    .await;
    started(&app).await;
    let page = open(&app, &format!("/orte/neu?url={site}/still")).await;
    assert!(page.body.contains("nach einem Artikel") && page.body.contains(LOOK));
}

#[tokio::test]
async fn forms_that_skip_the_look_end_there() {
    let app = app(|_| {}).await;
    started(&app).await;
    for link in [
        "https://www.eventim.de/x",
        "https://www.instagram.com/hof12",
    ] {
        let to = add(&app, &format!("url={link}&name=Hof+12&vorschlag=7")).await;
        assert!(to.location.starts_with("/orte/neu?url="), "{}", to.location);
        assert!(to.location.ends_with("vorschlag=7"));
    }
    assert!(app.store.channels().await.unwrap().is_empty());
}

/// Adds the calendar of a city as if it were a venue. Returns its channel.
async fn held(app: &App, site: &str) -> i64 {
    let to = add(app, &format!("url={site}/stadt.ics&art=ort&name=Stadt")).await;
    assert_eq!(to.location, "/ort/stadt");
    let all = app.store.channels().await.unwrap();
    all.iter().find(|c| c.venue_id == "stadt").unwrap().id
}

async fn count(app: &App) -> usize {
    app.store.upcoming(Utc::now()).await.unwrap().len()
}

#[tokio::test]
async fn nothing_is_kept_until_somebody_says_what_it_is() {
    let site = web().await;
    let app = app(|_| {}).await;
    started(&app).await;
    let c = held(&app, &site).await;
    assert_eq!(count(&app).await, 0);
    let page = open(&app, "/ort/stadt").await.body;
    assert!(page.contains("Events an 9 Orten, zum Beispiel Haus 1, Haus 2 und Haus 3."));
    assert!(!page.contains("9 Events gelesen"));
    let venue = app.store.venue("stadt").await.unwrap().unwrap();
    assert_eq!(venue.address, "", "not the address of the first of them");
    assert!(open(&app, "/")
        .await
        .body
        .contains("wartet auf deine Antwort"));
    assert!(open(&app, "/links")
        .await
        .body
        .contains("Wartet auf deine Antwort"));
    // It is not read again and again meanwhile.
    let later = Utc::now() + Duration::days(9);
    assert!(schedule::due(&app, later).await.unwrap().is_empty());

    let answer = format!("/ort/stadt/quelle/{c}/antwort");
    post(&app, &answer, "art=ort").await;
    settled(&app).await;
    assert_eq!(count(&app).await, 9);
    let page = open(&app, "/ort/stadt").await.body;
    assert!(!page.contains("Eingetragen ist davon noch nichts"));
    // An old page in another window takes nothing away.
    post(&app, &answer, "art=weg").await;
    assert_eq!(count(&app).await, 9);
    // Asked once, not every time.
    let channel = app.store.channel(c).await.unwrap().unwrap();
    schedule::run(&app, &channel).await.unwrap().unwrap();
    assert_eq!(app.store.channel(c).await.unwrap().unwrap().doubt, None);
}

#[tokio::test]
async fn the_other_two_answers() {
    let site = web().await;
    let app = app(|_| {}).await;
    started(&app).await;
    let c = held(&app, &site).await;
    let answer = |c: i64| format!("/ort/stadt/quelle/{c}/antwort");
    let to = post(&app, &answer(c), "art=weg").await.location;
    assert_eq!(to, "/orte/neu");
    assert!(app.store.venue("stadt").await.unwrap().is_none());

    let c = held(&app, &site).await;
    post(&app, &answer(c), "art=unterwegs").await;
    settled(&app).await;
    let channel = app.store.channel(c).await.unwrap().unwrap();
    assert!(channel.rules.roams && channel.doubt.is_none());
    assert!(channel.last_success.is_some());
}

#[tokio::test]
async fn curators_need_no_admin_and_members_hear_it_at_once() {
    let site = web().await;
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let mut anna = Browser::new(&app);
    anna.post("/login", "token=geheim").await;
    let made = app.store.create_profile("Ben", false).await.unwrap();
    let mut ben = Browser::new(&app);
    ben.open(&format!("/p/{}", made.secret)).await;
    ben.post("/start", "section=kalender").await;

    let said = ben
        .post("/orte/vorschlagen", "url=instagram.com/hof12")
        .await;
    assert!(said.body.contains("Das ist ein Profil"));
    assert!(app.store.suggestions(None).await.unwrap().is_empty());

    let role = happenings_store::Role::Curator;
    app.store.set_role(made.id, role).await.unwrap();
    let form = format!("url={site}/programm&art=ort&name=Hof+12");
    assert_eq!(ben.post("/orte/neu", &form).await.location, "/ort/hof-12");
    settled(&app).await;
    assert_eq!(count(&app).await, 1);
    assert!(app.store.suggestions(None).await.unwrap().is_empty());
}
