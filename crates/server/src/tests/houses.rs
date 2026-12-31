//! One website, several houses (ADR 0038).

use super::*;
use crate::houses;
use happenings_store::{EventRow, Venue};

/// A museum with two houses. Its programme names them for two of four exhibitions.
async fn museum(otto: &str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let day = |n: i64| (Utc::now() + Duration::days(n)).format("%Y-%m-%d");
    let run = |title: &str, path: &str, place: &str| {
        format!(
            r#"{{"@type":"ExhibitionEvent","name":"{title}","url":"{address}/{path}","startDate":"{}","endDate":"{}","location":{{"@type":"Place","name":"{place}"}}}}"#,
            day(-9),
            day(60)
        )
    };
    let tour = |place: &str| {
        format!(
            r#"{{"@type":"Event","name":"Öffentliche Führung","startDate":"{}T15:00:00+01:00","location":{{"@type":"Place","name":"{place}"}}}}"#,
            day(5)
        )
    };
    let programme = format!(
        r#"<h1>Programm</h1><script type="application/ld+json">{{"@context":"https://schema.org","@graph":[{}]}}</script>"#,
        [
            run("Mira Lehn", "mira", "Museum am Fluss"),
            run("Alma Nil", "alma", "H2"),
            run("Sammlung", "sammlung", "H1 und H2"),
            run("Otto Weit", "otto", "Museum am Fluss"),
            tour("H1"),
            tour("H2"),
        ]
        .join(",")
    );
    let foot = "<footer><p>H1</p><p>H1</p><p>H1</p><p>H2</p></footer>";
    let page = move |title: &str, text: &str| {
        let html = format!("<nav>H1 H2</nav><h1>{title}</h1>{text}{foot}");
        get(move || async move { Html(html) })
    };
    let visit = "<h1>Besuch</h1><h2>H1</h2><p>Marktplatz 5<br>40213 Düsseldorf</p><h2>H2</h2><p>Uferstraße 1<br>40217 Düsseldorf</p>";
    let site = Router::new()
        .route(
            "/",
            get(|| async { Html("<title>Museum am Fluss</title><a href=/besuch>Besuch</a><a href=/programm>Programm</a>") }),
        )
        .route("/besuch", get(move || async move { Html(visit) }))
        .route("/programm", get(move || async move { Html(programme) }))
        .route("/mira", page("Mira Lehn", "<p>Bis März, H2</p>"))
        .route("/otto", page("Otto Weit", otto))
        .fallback(|| async { StatusCode::NOT_FOUND });
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    address
}

/// Title and place of all events, sorted.
async fn places(app: &App) -> Vec<(String, String)> {
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let mut out: Vec<_> = all.into_iter().map(|e| (e.title, e.venue_id)).collect();
    out.sort();
    out
}

fn at(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter()
        .map(|(t, v)| ((*t).into(), (*v).into()))
        .collect()
}

/// The museum, read, with its two houses. Its id is "fluss".
pub(super) async fn with_houses() -> App {
    with_houses_and("<p>Malerei</p>", |_| {}).await
}

/// The same, with this text on the page of Otto Weit.
pub(super) async fn with_houses_and(otto: &str, change: impl FnOnce(&mut Config)) -> App {
    let site = museum(otto).await;
    let app = app(change).await;
    started(&app).await;
    add(&app, &format!("url={site}/programm&name=Fluss")).await;
    assert!(places(&app).await.iter().all(|p| p.1 == "fluss"));
    let lines = "lines=H1,+Marktplatz+5,+D%C3%BCsseldorf%0AH2,+Uferstra%C3%9Fe+1,+D%C3%BCsseldorf";
    post(&app, "/ort/fluss/haeuser", lines).await;
    settled(&app).await;
    // The pages of those the programme says nothing about.
    while app.store.unhoused(Utc::now()).await.unwrap().is_some() {
        houses::next(&app).await.unwrap();
    }
    app
}

pub(super) async fn id(app: &App, title: &str) -> i64 {
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    all.iter().find(|e| e.title == title).unwrap().id
}

#[tokio::test]
async fn events_go_to_the_house_that_is_printed() {
    let app = with_houses().await;
    assert_eq!(
        places(&app).await,
        at(&[
            ("Alma Nil", "h2"),
            ("Mira Lehn", "h2"),
            ("Otto Weit", "fluss"),
            ("Sammlung", "fluss"),
            ("Öffentliche Führung", "h1"),
            ("Öffentliche Führung", "h2"),
        ])
    );
    // Reading again changes nothing, and tells no calendar about it.
    let before = app.store.upcoming(Utc::now()).await.unwrap();
    post(&app, "/ort/fluss/lesen", "").await;
    settled(&app).await;
    let after = app.store.upcoming(Utc::now()).await.unwrap();
    let state = |all: &[EventRow]| -> Vec<_> {
        all.iter()
            .map(|e| (e.id, e.venue_id.clone(), e.sequence))
            .collect()
    };
    assert_eq!(state(&before), state(&after));

    let page = open(&app, "/ort/fluss").await.body;
    assert!(page.contains("/ort/h1") && page.contains("Mira Lehn"));
    assert!(page.contains("Bei einem Event fehlt das Haus"), "{page}");
    assert!(page.contains("Fluss, H1 und H2"));
    let page = open(&app, "/ort/h2").await.body;
    assert!(page.contains("Gehört zu <a href=\"/ort/fluss\">Fluss</a>"));
    assert!(page.contains("Mira Lehn") && !page.contains("Otto Weit"));
    let page = open(&app, "/orte").await.body;
    assert!(page.contains("2 Häuser, eine Website"));
    let page = open(&app, &format!("/event/{}", id(&app, "Sammlung").await))
        .await
        .body;
    assert!(page.contains("Fluss, H1 und H2"));
}

#[tokio::test]
async fn a_person_says_what_the_website_does_not() {
    let app = with_houses().await;
    let otto = format!("/event/{}", id(&app, "Otto Weit").await);
    assert!(open(&app, &otto).await.body.contains("In welchem Haus?"));
    assert!(open(&app, "/ort/fluss/haeuser")
        .await
        .body
        .contains("Otto Weit"));
    post(&app, &format!("{otto}/haus"), "haus=h1").await;
    let page = open(&app, &otto).await.body;
    assert!(page.contains("Falsches Haus?") && page.contains("Dazu gehört das Haus"));

    // What the website says does not change it back.
    let alma = format!("/event/{}/haus", id(&app, "Alma Nil").await);
    post(&app, &alma, "haus=h1").await;
    post(&app, "/ort/fluss/lesen", "").await;
    settled(&app).await;
    let all = places(&app).await;
    assert!(all.contains(&("Alma Nil".into(), "h1".into())), "{all:?}");
    assert!(all.contains(&("Otto Weit".into(), "h1".into())));
    assert_eq!(all.len(), 6);
}

#[tokio::test]
async fn the_jobs_ask_for_the_house_and_say_so_in_the_settings() {
    let app = with_houses().await;
    let otto = id(&app, "Otto Weit").await;
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Otto Weit") && jobs.contains("In beiden"));
    assert!(jobs.contains("Diese Instanz"));
    assert_eq!(jobs.matches("In welchem Haus?").count(), 1);
    assert!(open(&app, "/einstellungen")
        .await
        .body
        .contains("1 Frage an dich"));
    let r = post(&app, &format!("/event/{otto}/haus"), "haus=h1&jobs=true").await;
    assert_eq!(r.location, "/jobs#braucht");
    assert!(!open(&app, "/jobs").await.body.contains("Braucht dich</h2>"));

    let _at_work = app.bench.begin(
        crate::progress::Kind::Artist,
        "Lotte Fluss",
        "/kuenstler/1".into(),
    );
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Lotte Fluss") && jobs.contains("seit 0 Sek."));
}

#[tokio::test]
async fn whoever_follows_the_museum_follows_its_houses() {
    let app = with_houses().await;
    let reasons = |page: String| page.matches("Du folgst").count();
    let mira = format!("/event/{}", id(&app, "Mira Lehn").await);
    // Whoever adds a venue follows it.
    post(&app, "/ort/fluss/folgen", "on=0").await;
    let none = reasons(open(&app, &mira).await.body);
    post(&app, "/ort/fluss/folgen", "on=1").await;
    let whole = reasons(open(&app, &mira).await.body);
    assert!(whole > none);
    // Both together are not two reasons.
    post(&app, "/ort/h2/folgen", "on=1").await;
    let page = open(&app, &mira).await.body;
    assert!(page.contains("Du folgst H2") && !page.contains("Du folgst Fluss"));
}

#[tokio::test]
async fn houses_go_and_their_events_stay() {
    let app = with_houses().await;
    post(&app, "/ort/h2/haus-entfernen", "").await;
    assert!(app.store.venue("h2").await.unwrap().is_none());
    let all = places(&app).await;
    assert_eq!(all.len(), 6);
    assert!(all.contains(&("Alma Nil".into(), "fluss".into())));
    // With the website all goes that only the website told.
    post(&app, "/ort/fluss/entfernen", "").await;
    assert!(places(&app).await.is_empty());
    assert!(app.store.venue("h1").await.unwrap().is_none());
}

#[tokio::test]
async fn a_house_with_its_own_website_stays_when_it_leaves() {
    let app = with_houses().await;
    let site = museum("<p>Malerei</p>").await;
    add(&app, &format!("url={site}/programm&name=Garten")).await;
    app.store.add_house("fluss", "garten").await.unwrap();
    let n = places(&app).await.len();
    post(&app, "/ort/garten/haus-entfernen", "").await;
    let garden = app.store.venue("garten").await.unwrap().unwrap();
    assert!(garden.part_of.is_none());
    assert_eq!(places(&app).await.len(), n);
    // A house has no houses.
    app.store.add_house("h1", "garten").await.unwrap();
    let garden = app.store.venue("garten").await.unwrap().unwrap();
    assert!(garden.part_of.is_none());
}

#[tokio::test]
async fn the_website_offers_its_houses() {
    let site = museum("<p>Malerei</p>").await;
    let app = app(|_| {}).await;
    started(&app).await;
    add(&app, &format!("url={site}/programm&name=Fluss")).await;
    let page = open(&app, "/ort/fluss/haeuser?suchen=1").await.body;
    assert!(page.contains("H1, Marktplatz 5, Düsseldorf"), "{page}");
    assert!(page.contains("H2, Uferstraße 1, Düsseldorf"));
}

/// A form with one picture.
async fn send(app: &App, to: &str, picture: &[u8]) -> Answered {
    let mut body =
        b"--x\r\nContent-Disposition: form-data; name=\"bild\"; filename=\"l\"\r\n\r\n".to_vec();
    body.extend(picture);
    body.extend(b"\r\n--x--\r\n");
    let r = Request::post(to)
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x")
        .body(Body::from(body))
        .unwrap();
    call(app, r).await
}

#[tokio::test]
async fn a_house_prints_its_name_the_logo_of_its_museum_or_its_own() {
    const RING: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><circle cx="100" cy="50" r="30" fill="none" stroke="#c00" stroke-width="12"/></svg>"##;
    const BAR: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><path d="M10 20h180v20h-80v40h-20v-40h-80z"/></svg>"##;
    let app = app(|_| {}).await;
    started(&app).await;
    let whole = Venue {
        id: "fluss".into(),
        name: "Museum am Fluss".into(),
        city: "Düsseldorf".into(),
        ..Venue::default()
    };
    app.store.save_venue(&whole).await.unwrap();
    assert_eq!(send(&app, "/ort/fluss/logo", RING).await.status, 303);
    for name in ["H1", "H2"] {
        houses::add(&app, &whole, name, "Marktplatz 5", "")
            .await
            .unwrap();
    }
    let venue = |id: &'static str| {
        let app = app.clone();
        async move { app.store.venue(id).await.unwrap().unwrap() }
    };
    let logo = venue("fluss").await.mark.unwrap();

    // Each has its own name, large.
    let (one, two) = (venue("h1").await.mark.unwrap(), venue("h2").await.mark);
    assert!(Some(&one) != two.as_ref() && one != logo);
    assert_eq!(app.store.marks("fluss").await.unwrap().len(), 1);
    let page = open(&app, "/ort/h1").await.body;
    for hash in [&one, &logo] {
        assert!(page.contains(&format!(r#"name="mark" value="{hash}""#)));
    }
    assert!(open(&app, &format!("/ort/h1/zeichen.png?v={logo}"))
        .await
        .body
        .contains("PNG"));

    let twice = r#"<span class="hp-mark" role="img" aria-label="Logo""#;
    assert!(!page.contains(twice), "the name stands there anyway");

    // The museum's logo instead.
    let look =
        |mark: &str, face: &str| format!("paper=%23ffffff&ink=%23000000&face={face}&mark={mark}");
    post(&app, "/ort/h1/aussehen", &look(&logo, "narrow")).await;
    assert_eq!(venue("h1").await.mark.as_ref(), Some(&logo));
    assert!(open(&app, "/ort/h1").await.body.contains(twice));
    // Another name does not take it away, and reading a website neither.
    post(&app, "/ort/h1/angaben", "name=Haus+1&address=&city=").await;
    app.store.keep_marks("h1", &[]).await.unwrap();
    assert_eq!(venue("h1").await.mark.as_ref(), Some(&logo));
    let marks = app.store.marks("h1").await.unwrap();
    assert!(marks.len() == 2 && marks[0].0 != one, "drawn anew");

    // Printed, the name follows the typeface.
    post(&app, "/ort/h1/aussehen", &look(&marks[0].0, "serif")).await;
    let serif = venue("h1").await.mark.unwrap();
    assert!(serif != marks[0].0 && serif != logo);

    // A picture of its own, only one at a time.
    assert_eq!(send(&app, "/ort/h1/logo", BAR).await.status, 303);
    let own = venue("h1").await.mark.unwrap();
    assert!(own != serif && own != logo);
    send(&app, "/ort/h1/logo", RING).await;
    assert_eq!(venue("h1").await.mark.as_ref(), Some(&logo), "same picture");
    let marks = app.store.marks("h1").await.unwrap();
    assert_eq!(marks.len(), 2, "same picture, offered once");
    assert!(marks.iter().all(|m| m.0 != own));

    // What is no logo changes nothing.
    let no = send(&app, "/ort/h1/logo", b"no picture").await;
    assert!(no.status != 303 && no.body.contains("Daraus wird kein Logo"));
    assert_eq!(venue("h1").await.mark.as_ref(), Some(&logo));

    // Whoever wants plain words keeps them, also after a restart.
    post(&app, "/ort/h1/aussehen", &look("", "serif")).await;
    assert_eq!(houses::letter_all(&app).await.unwrap(), 0);
    assert!(venue("h1").await.mark.is_none());
}

#[tokio::test]
async fn houses_from_before_get_their_name() {
    let app = app(|_| {}).await;
    for id in ["fluss", "h1"] {
        let v = Venue {
            id: id.into(),
            name: id.to_uppercase(),
            ..Venue::default()
        };
        app.store.save_venue(&v).await.unwrap();
    }
    app.store.add_house("fluss", "h1").await.unwrap();
    assert_eq!(houses::letter_all(&app).await.unwrap(), 0);
    let mark = |id: &'static str| {
        let app = app.clone();
        async move { app.store.venue(id).await.unwrap().unwrap().mark }
    };
    assert!(mark("h1").await.is_some() && mark("fluss").await.is_none());
}
