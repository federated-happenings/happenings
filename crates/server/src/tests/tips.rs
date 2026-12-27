//! Venues somebody could like (ADR 0033).

use super::*;
use crate::scout;

/// An instance with these sample venues, read and in the index if there is one.
async fn sample(venues: &[&str], index: Option<&str>, map: Option<&str>) -> App {
    let app = app(|c| {
        c.demo = true;
        c.demo_venues = venues.iter().map(|v| v.to_string()).collect();
        c.places_url = map.map(str::to_owned);
    })
    .await;
    crate::demo::seed(&app).await.unwrap();
    for c in app.store.channels().await.unwrap() {
        schedule::run(&app, &c).await.unwrap().unwrap();
    }
    started(&app).await;
    let mut me = app.store.owner().await.unwrap().unwrap();
    (me.settings.lat, me.settings.lon) = (Some(51.256), Some(7.15));
    app.store.save_settings(me.id, &me.settings).await.unwrap();
    if let Some(index) = index {
        let form = format!("share=1&name=Tal&index={index}");
        post(&app, "/netzwerk/teilen", &form).await;
    }
    app
}

/// What stands under "Könnte dir gefallen".
async fn suggested(app: &App) -> String {
    let page = open(app, "/orte").await.body;
    let Some((_, tips)) = page.split_once(r#"id="vorschlaege""#) else {
        return String::new();
    };
    let end = tips.find("<h2").unwrap_or(tips.len());
    tips[..end].to_owned()
}

#[tokio::test]
async fn venues_already_here_are_compared_by_what_is_on() {
    let app = sample(&["kellerclub", "hof-12", "buchladen-oelberg"], None, None).await;
    assert_eq!(suggested(&app).await, "", "nobody follows anything yet");
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    let mut artists = events.iter().flat_map(|e| &e.artists);
    let lotte = artists.find(|a| a.name == "Lotte Fluss").unwrap().id;
    post(&app, &format!("/kuenstler/{lotte}/folgen"), "on=1").await;
    let tips = suggested(&app).await;
    assert!(
        tips.contains("Hof 12") && tips.contains("Du folgst Lotte Fluss."),
        "{tips}"
    );
    assert!(!tips.contains("Kellerclub") && tips.contains("/ort/hof-12/folgen"));

    // Sent away, and back again.
    post(&app, "/orte/nicht-fuer-mich", "name=Hof+12").await;
    let tips = suggested(&app).await;
    assert!(!tips.contains("Du folgst Lotte") && tips.contains("1 ausgeblendet"));
    post(&app, "/orte/nicht-fuer-mich", "").await;
    assert!(suggested(&app).await.contains("Hof 12"));
    post(&app, "/ort/hof-12/folgen", "on=1").await;
    assert!(!suggested(&app).await.contains("Du folgst Lotte"));
}

#[tokio::test]
async fn the_index_knows_venues_nobody_here_has_added() {
    let index = open_index().await;
    let tal = sample(&["kellerclub", "buchladen-oelberg"], Some(&index), None).await;
    crate::publish::publish(&tal).await.unwrap();
    // Without an address there would be nothing to add.
    for id in ["kellerclub", "buchladen-oelberg"] {
        let mut v = tal.store.venue(id).await.unwrap().unwrap();
        v.url = Some(format!("https://{id}.example/"));
        tal.store.save_venue(&v).await.unwrap();
    }
    crate::publish::publish(&tal).await.unwrap();

    let berg = sample(&["werkstatt-arrenberg", "hof-12"], Some(&index), None).await;
    let rasterfeld = berg.store.upcoming(Utc::now()).await.unwrap();
    assert!(!rasterfeld.iter().any(|e| e.venue_id == "kellerclub"));
    post(&berg, "/kuenstler/neu", "name=Rasterfeld").await;
    post(&berg, "/ort/hof-12/folgen", "on=1").await;
    scout::round(&berg).await.unwrap();
    let tips = suggested(&berg).await;
    assert!(
        tips.contains("Kellerclub") && tips.contains("Du folgst Rasterfeld."),
        "{tips}"
    );
    assert!(tips.contains("https://kellerclub.example/") && tips.contains("gelesen von Tal"));
    assert!(tips.contains("--gp:#0c0c0c"), "in its colours");
    assert!(!tips.contains("OpenStreetMap"));
    // Looking is not adding.
    assert!(berg.store.venue("kellerclub").await.unwrap().is_none());

    // Another index knows nothing about it.
    post(&berg, "/netzwerk/teilen", "name=Berg&index=").await;
    assert!(!suggested(&berg).await.contains("Kellerclub"));
}

#[tokio::test]
async fn the_map_helps_without_a_network() {
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = asked.clone();
    let answer = serde_json::json!({"elements": [
        {"type": "node", "lat": 51.26, "lon": 7.14, "tags":
            {"amenity": "nightclub", "name": "Dachboden", "website": "https://dachboden.example/", "addr:city": "Wuppertal"}},
        {"type": "way", "center": {"lat": 51.263, "lon": 7.15}, "tags":
            {"amenity": "nightclub", "name": "Keller-Club", "website": "https://keller.example/"}},
        {"type": "node", "lat": 51.26, "lon": 7.14, "tags":
            {"tourism": "museum", "name": "Museum der Knöpfe", "website": "https://knoepfe.example/"}},
        {"type": "node", "lat": 51.26, "lon": 7.14, "tags":
            {"amenity": "nightclub", "name": "Böse", "website": "javascript:alert(1)"}},
        {"type": "node", "lat": 51.26, "lon": 7.14, "tags": {"amenity": "nightclub", "name": "Ohne Website"}}
    ]});
    let map = Router::new().route(
        "/karte",
        get(move |q: axum::extract::RawQuery| async move {
            seen.lock().unwrap().push(q.0.unwrap_or_default());
            axum::Json(answer)
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/karte", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, map).await.unwrap() });

    let app = sample(&["kellerclub", "buchladen-oelberg"], None, Some(&address)).await;
    post(&app, "/ort/kellerclub/folgen", "on=1").await;
    scout::round(&app).await.unwrap();
    scout::round(&app).await.unwrap();
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 1, "once a month");
        assert!(!asked[0].contains("51.256"), "only a rough area: {asked:?}");
    }
    let tips = suggested(&app).await;
    assert!(
        tips.contains("Dachboden") && tips.contains("Club, passt zu Kellerclub."),
        "{tips}"
    );
    assert!(tips.contains("openstreetmap.org/copyright"));
    for no in ["Keller-Club", "Knöpfe", "Böse", "Ohne Website"] {
        assert!(!tips.contains(no), "{no}: {tips}");
    }
}
