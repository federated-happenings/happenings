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
