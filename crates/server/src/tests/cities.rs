//! Other cities, for a holiday (issue 84).

use super::*;
use happenings_core::EventCandidate;

async fn at(app: &App, id: &str, city: &str, lat: f64) -> i64 {
    let venue = happenings_store::Venue {
        id: id.into(),
        name: id.into(),
        city: city.into(),
        lat: Some(lat),
        lon: Some(7.1),
        ..Default::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let url = format!("https://{id}.example");
    app.store.add_channel(id, &url, "web", 72).await.unwrap()
}

async fn play(app: &App, c: i64, venue: &str, title: &str, days: i64, who: &str) {
    let mut e = EventCandidate::new(title, Utc::now() + Duration::days(days));
    e.performers.push(who.into());
    app.store.observe(c, venue, &e).await.unwrap();
}

#[tokio::test]
async fn another_city_has_its_own_wall() {
    let map = Router::new().route(
        "/karte",
        get(|| async {
            axum::Json(serde_json::json!([{"lat": "52.5", "lon": "7.1", "name": ""}]))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/karte", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, map).await.unwrap() });
    let app = app(|c| c.geocoder_url = address).await;
    let me = started(&app).await;
    let mut p = app.store.owner().await.unwrap().unwrap();
    (p.settings.lat, p.settings.lon) = (Some(51.25), Some(7.1));
    app.store.save_settings(me, &p.settings).await.unwrap();

    let club = at(&app, "club", "Berlin", 52.51).await;
    let hof = at(&app, "hof", "Wuppertal", 51.25).await;
    play(&app, club, "club", "Kelleralarm", 3, "Ada").await;
    play(&app, club, "club", "Dachlicht", 20, "Bo").await;
    play(&app, hof, "hof", "Hofkonzert", 2, "Cleo").await;

    let follows = app.store.set_follow(me, "venue", "hof", true).await;
    follows.unwrap();
    let home = open(&app, "/").await.body;
    assert!(home.contains("Hofkonzert") && !home.contains("Ada"));
    assert!(open(&app, "/ort/club")
        .await
        .body
        .contains("Wand für Berlin"));
    let day = |n| (Utc::now() + Duration::days(n)).format("%Y-%m-%d");
    let form = format!("name=Berlin&from={}&until={}", day(1), day(8));
    assert!(post(&app, "/staedte", &form)
        .await
        .location
        .ends_with("#staedte"));

    let berlin = open(&app, "/?stadt=berlin").await.body;
    assert!(berlin.contains("<h1>Berlin</h1>") && berlin.contains("Ada"));
    assert!(
        !berlin.contains("Bo<") && !berlin.contains("Cleo"),
        "only that week"
    );
    assert!(
        berlin.contains("stadt=berlin&#38;ansicht=liste"),
        "filters stay there"
    );
    let list = open(&app, "/?stadt=berlin&ansicht=liste").await.body;
    assert!(
        list.contains("Ada") && open(&app, "/?stadt=berlin&ansicht=kalender").await.status == 200
    );
    assert!(!open(&app, "/ort/club")
        .await
        .body
        .contains("Wand für Berlin"));
    let home = open(&app, "/").await.body;
    assert!(home.contains(r#"href="/?stadt=berlin""#) && !home.contains("Lohnt die Reise"));
    assert_eq!(open(&app, "/?stadt=rom").await.location, "/");

    // Somebody they follow is worth the way, unless they come here too.
    let ada = app.store.artist_named("Ada").await.unwrap().to_string();
    app.store
        .set_follow(me, "artist", &ada, true)
        .await
        .unwrap();
    let home = open(&app, "/").await.body;
    assert!(home.contains("Lohnt die Reise") && home.contains("Du folgst Ada."));
    play(&app, hof, "hof", "Kelleralarm auf Tour", 9, "Ada").await;
    assert!(!open(&app, "/").await.body.contains("Lohnt die Reise"));

    post(&app, "/staedte/entfernen", "name=Berlin").await;
    assert!(app
        .store
        .owner()
        .await
        .unwrap()
        .unwrap()
        .settings
        .elsewhere
        .is_empty());
}

#[tokio::test]
async fn how_far_to_look_around() {
    let map = Router::new().route(
        "/karte",
        get(|| async {
            axum::Json(serde_json::json!([{"lat": "51.25", "lon": "7.1", "address":
                {"city": "Wuppertal", "state": "Nordrhein-Westfalen", "country": "Deutschland"}}]))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/karte", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, map).await.unwrap() });
    let app = app(|c| c.geocoder_url = address).await;
    let me = started(&app).await;
    for (id, city, lat, state) in [
        ("hof", "Wuppertal", 51.25, "Nordrhein-Westfalen"),
        ("ort", "Remscheid", 51.18, "Nordrhein-Westfalen"),
        ("gloria", "Köln", 50.94, "Nordrhein-Westfalen"),
        ("skaters", "Münster", 51.96, "Nordrhein-Westfalen"),
        ("club", "Berlin", 52.51, "Berlin"),
    ] {
        let c = at(&app, id, city, lat).await;
        let mut v = app.store.venue(id).await.unwrap().unwrap();
        (v.state, v.country) = (state.into(), "Deutschland".into());
        let w = happenings_store::Whereabouts {
            state: v.state,
            country: v.country,
            ..Default::default()
        };
        app.store.set_whereabouts(id, &w).await.unwrap();
        play(&app, c, id, "Abend", 3, &format!("Wer-{id}")).await;
    }
    follow_all(&app, me).await;
    let hangs = |body: &str| {
        let all = ["hof", "ort", "gloria", "skaters", "club"];
        let there = all.iter().filter(|i| body.contains(&format!("Wer-{i}")));
        there.count()
    };
    let home = open(&app, "/").await.body;
    assert_eq!(hangs(&home), 2, "the radius");
    assert!(home.contains("Westdeutschland") && home.contains("Europa"));
    for (area, heading, n) in [
        ("stadt", "Wuppertal", 1),
        ("region", "Region Wuppertal", 3),
        ("land", "Nordrhein-Westfalen", 4),
        ("staat", "Deutschland", 5),
    ] {
        let to = format!("gebiet={area}&zu=/?ansicht%3Dliste");
        assert_eq!(post(&app, "/gebiet", &to).await.location, "/?ansicht=liste");
        let wall = open(&app, "/?ansicht=liste").await.body;
        assert!(wall.contains(&format!("<h1>{heading}</h1>")), "{area}");
        assert_eq!(hangs(&wall), n, "{area}");
    }
    let list = open(&app, "/?ansicht=liste").await.body;
    assert!(
        list.contains("<strong>club</strong> Berlin</span>"),
        "says where"
    );
    // Only answers of the form lead somewhere, and only to the wall.
    let r = post(&app, "/gebiet", "gebiet=quatsch&zu=//boese.example").await;
    assert_eq!(r.location, "/");
    assert_eq!(hangs(&open(&app, "/").await.body), 2);
}

#[tokio::test]
async fn off_to_another_city() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let mut p = app.store.owner().await.unwrap().unwrap();
    (p.settings.lat, p.settings.lon) = (Some(51.25), Some(7.1));
    (p.settings.place, p.settings.city) = ("Wuppertal".into(), "Wuppertal".into());
    app.store.save_settings(me, &p.settings).await.unwrap();
    for (id, city, lat, who) in [
        ("hof", "Wuppertal", 51.25, "Cleo"),
        ("gloria", "Köln", 50.94, "Dora"),
        ("blau", "Köln-Ehrenfeld", 50.95, "Emil"),
        ("club", "Berlin", 52.51, "Ada"),
    ] {
        let c = at(&app, id, city, lat).await;
        play(&app, c, id, "Abend", 3, who).await;
        if id == "gloria" {
            play(&app, c, id, "Morgen", 4, "Finn").await;
        }
    }
    // Every city where something is on is one step away, a district is part of its city.
    let home = open(&app, "/").await.body;
    assert!(home.contains(r#"href="/?stadt=koeln"><b>Köln</b><span>3</span>"#));
    assert!(home.contains("stadt=berlin") && !home.contains("ehrenfeld"));
    assert!(!home.contains("Zurück nach") && !home.contains("Dora"));

    let cologne = open(&app, "/?stadt=koeln").await.body;
    assert!(cologne.contains("<h1>Köln</h1>") && cologne.contains("Dora"));
    assert!(cologne.contains("Emil") && !cologne.contains("Cleo"));
    assert!(cologne.contains(r#"href="/">Zurück nach Wuppertal"#));
    assert!(cologne.contains("Köln merken"));

    // Typed or kept: it is one of theirs now, and going there again changes nothing.
    let go = post(&app, "/staedte", "name=K%C3%B6ln&hin=1").await;
    assert_eq!(go.location, "/?stadt=koeln");
    post(&app, "/staedte", "name=K%C3%B6ln&radius_km=30").await;
    post(&app, "/staedte", "name=k%C3%B6ln&hin=1").await;
    let theirs = app.store.owner().await.unwrap().unwrap().settings.elsewhere;
    assert_eq!((theirs.len(), theirs[0].radius_km), (1, 30.0));
    let cologne = open(&app, "/?stadt=koeln").await.body;
    assert!(!cologne.contains("Köln merken") && cologne.contains("Zurück nach"));
    let go = post(&app, "/staedte", "name=Wuppertal&hin=1").await;
    assert_eq!(go.location, "/");
}
