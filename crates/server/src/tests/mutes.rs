//! Hiding what comes again and again (issue 83).

use super::*;
use happenings_core::EventCandidate;

/// A museum that offers face painting all the time.
async fn museum(app: &App) -> i64 {
    let me = started(app).await;
    let venue = happenings_store::Venue {
        id: "museum".into(),
        name: "Museum".into(),
        ..Default::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let c = app
        .store
        .add_channel("museum", "https://museum.example", "web", 72)
        .await
        .unwrap();
    let titles = [
        "Kinderschminken mit Lena",
        "Kinderschminken im Foyer",
        "Sonntag: Kinderschminken",
        "Konzert im Foyer",
    ];
    for (i, title) in titles.iter().enumerate() {
        let start = Utc::now() + Duration::days(i as i64 + 1);
        let e = EventCandidate::new(*title, start);
        app.store.observe(c, "museum", &e).await.unwrap();
    }
    me
}

async fn id_of(app: &App, title: &str) -> i64 {
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    all.iter().find(|e| e.title.contains(title)).unwrap().id
}

#[tokio::test]
async fn one_button_hides_the_whole_series() {
    let app = app(|_| {}).await;
    let me = museum(&app).await;
    follow_all(&app, me).await;
    let lena = id_of(&app, "Lena").await;
    let to = post(&app, &format!("/event/{lena}/ausblenden"), "").await;
    assert_eq!(to.location, format!("/event/{lena}#ausgeblendet"));
    let page = open(&app, &format!("/event/{lena}")).await.body;
    assert!(page.contains("<b>Kinderschminken</b>") && page.contains("Nur bei"));
    for path in ["/", "/?ansicht=liste", "/?ansicht=kalender", "/entdecken"] {
        let page = open(&app, path).await.body;
        assert!(!page.contains("Kinderschminken"), "{path}");
        assert!(page.contains("Konzert im Foyer"), "{path}");
    }
    // Whoever looks for it finds it, and a yes counts more.
    assert!(open(&app, "/suche?q=lena").await.body.contains("mit Lena"));
    post(&app, &format!("/event/{lena}/antwort"), "answer=yes").await;
    assert!(open(&app, "/?ansicht=kalender")
        .await
        .body
        .contains("mit Lena"));

    let m = app.store.mutes(me).await.unwrap().remove(0);
    let everywhere = format!("/ausblenden/{}", m.id);
    post(&app, &everywhere, "to=ueberall").await;
    assert_eq!(app.store.mutes(me).await.unwrap()[0].venue_id, None);
    let page = open(&app, "/einstellungen/wand").await.body;
    assert!(page.contains("Überall, 3 Events ausgeblendet"));
    post(&app, &everywhere, "to=weg").await;
    assert!(app.store.mutes(me).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_venue_shows_what_it_repeats() {
    let app = app(|_| {}).await;
    let me = museum(&app).await;
    let page = open(&app, "/ort/museum").await.body;
    assert!(page.contains("Kommt immer wieder") && page.contains(r#"value="Kinderschminken""#));
    assert!(!page.contains(r#"value="Foyer""#), "only twice");
    post(&app, "/ausblenden", "venue=museum&words=Kinderschminken").await;
    post(&app, "/ausblenden", "venue=museum&words=kinderschminken").await;
    assert_eq!(app.store.mutes(me).await.unwrap().len(), 1);
    let page = open(&app, "/ort/museum").await.body;
    assert!(page.contains("Wieder zeigen") && page.contains("Kinderschminken mit Lena"));
    // Too short, or somewhere that is not there.
    let short = post(&app, "/ausblenden", "words=+-+a").await;
    assert_eq!(short.status, StatusCode::UNPROCESSABLE_ENTITY);
    let nowhere = post(&app, "/ausblenden", "venue=mond&words=Krater").await;
    assert_eq!(nowhere.status, StatusCode::NOT_FOUND);
}
