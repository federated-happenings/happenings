//! Where venues are: imprint, map, and what people entered (issue 88).

use super::*;
use axum::extract::RawQuery;
use happenings_store::Venue;
use std::collections::HashMap;

/// A site whose address stands in its imprint only, and a map.
async fn hall() -> String {
    let map = |RawQuery(q): RawQuery| async move {
        let q = q.unwrap_or_default();
        let known = q.contains("Hauptstr") || q.contains("lat=");
        axum::Json(match known {
            true if q.contains("lat=") => serde_json::json!({
                "lat": "51.3", "lon": "7.0", "name": "Mettmann",
                "address": {"town": "Mettmann", "county": "Kreis Mettmann",
                    "state": "Nordrhein-Westfalen", "country": "Deutschland"}}),
            true => serde_json::json!([{
                "lat": "51.31", "lon": "6.94", "name": "",
                "address": {"house_number": "7", "road": "Hauptstraße", "town": "Haan",
                    "county": "Kreis Mettmann", "state": "Nordrhein-Westfalen",
                    "country": "Deutschland"}}]),
            false => serde_json::json!([]),
        })
    };
    let site = Router::new()
        .route(
            "/programm",
            get(|| async { Html(r#"<p>Bald mehr</p><a href="/en/legal">Legal</a>"#) }),
        )
        .route(
            "/en/legal",
            get(|| async { Html("<h1>Impressum</h1><p>Die Halle e. V.<br>Hauptstr. 7<br>42781 Haan<br>Tel. 02129</p>") }),
        )
        .route("/search", get(map))
        .route("/reverse", get(map));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    address
}

#[tokio::test]
async fn the_imprint_says_where_a_venue_is() {
    let site = hall().await;
    let app = app(|c| c.geocoder_url = format!("{site}/search")).await;
    started(&app).await;
    let form = open(&app, "/orte/neu").await.body;
    assert!(!form.contains(r#"value="Wuppertal""#), "not where I live");

    add(&app, &format!("url={site}/programm&name=Halle")).await;
    let v = app.store.venue("halle").await.unwrap().unwrap();
    assert_eq!((&*v.address, &*v.city), ("Hauptstr. 7", "Haan"));
    assert_eq!(v.lat, Some(51.31));
    let page = open(&app, "/ort/halle").await.body;
    assert!(page.contains("Kreis Mettmann, Nordrhein-Westfalen, Deutschland"));
    assert!(page.contains("Adresse gefunden: Impressum"));

    // A correction counts, and what the map said about the old address is gone.
    let edit = "name=Halle&address=Nebenweg+1&city=Haan";
    post(&app, "/ort/halle/angaben", edit).await;
    let v = app.store.venue("halle").await.unwrap().unwrap();
    assert_eq!((&*v.address, v.address_source), ("Nebenweg 1", None));
    assert_eq!((v.lat, &*v.country), (None, ""));
}

#[tokio::test]
async fn venues_nobody_reads_are_looked_up_too() {
    let site = hall().await;
    let app = app(|c| c.geocoder_url = format!("{site}/search")).await;
    let venue = |id: &str, city: &str, url: Option<String>| Venue {
        id: id.into(),
        name: id.into(),
        city: city.into(),
        url,
        ..Venue::default()
    };
    // Known by its position only, as from a tour.
    let tour = Venue {
        lat: Some(51.3),
        lon: Some(7.0),
        ..venue("a", "", None)
    };
    app.store.save_venue(&tour).await.unwrap();
    // The office of this one is in another city than the hall.
    let office = venue("b", "Köln", Some(format!("{site}/programm")));
    app.store.save_venue(&office).await.unwrap();
    for _ in 0..3 {
        crate::whereabouts::next(&app).await.unwrap();
    }
    let a = app.store.venue("a").await.unwrap().unwrap();
    assert_eq!((&*a.city, &*a.region), ("Mettmann", "Kreis Mettmann"));
    assert_eq!(a.lat, Some(51.3), "what we knew stays");
    let b = app.store.venue("b").await.unwrap().unwrap();
    assert_eq!((&*b.address, &*b.city), ("", "Köln"));
    // Not asked again the same month.
    assert!(app.store.placeless(Utc::now()).await.unwrap().is_none());
}

#[tokio::test]
async fn the_office_of_a_festival_is_not_where_it_is() {
    let site = hall().await;
    let app = app(|c| c.geocoder_url = format!("{site}/search")).await;
    let v = Venue {
        id: "fest".into(),
        name: "Fest".into(),
        url: Some(format!("{site}/programm")),
        ..Venue::default()
    };
    app.store.save_venue(&v).await.unwrap();
    let c = app.store.add_channel("fest", &site, "web", 72);
    let mut said = happenings_core::EventCandidate::new("Fest", Utc::now() + Duration::days(9));
    said.schema_type = happenings_core::SchemaType::Festival;
    app.store
        .observe(c.await.unwrap(), "fest", &said)
        .await
        .unwrap();
    crate::whereabouts::find(&app, "fest").await.unwrap();
    assert_eq!(app.store.venue("fest").await.unwrap().unwrap().address, "");
}

/// A map that knows one house, the stop in front of it, and a pub of that name elsewhere.
async fn map() -> String {
    let find = |axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>| async move {
        let hit = |name: &str, lat: &str, kind: &str, id: u64, category: &str| {
            serde_json::json!({
                "lat": lat, "lon": "7.15", "name": name, "osm_type": kind, "osm_id": id,
                "category": category, "extratags": {"wikidata": format!("Q{id}"), "opening_hours": "24/7"},
                "address": {"house_number": "1", "road": "Plateniusstraße", "city": "Wuppertal",
                    "state": "Nordrhein-Westfalen", "country": "Deutschland"}})
        };
        let q = q.get("q").cloned().unwrap_or_default();
        let hits = match q.split(',').next().unwrap_or_default() {
            "Plateniusstr. 1" => vec![hit("", "51.2501", "way", 6, "building")],
            "Loch" => vec![
                hit("Loch", "51.2501", "node", 7, "highway"),
                hit("Loch", "51.29", "node", 8, "amenity"),
                hit("Loch", "51.2502", "way", 9, "amenity"),
            ],
            "Loch im Ölberg" => vec![hit("Loch", "51.2502", "way", 9, "amenity")],
            _ => Vec::new(),
        };
        axum::Json(hits)
    };
    let site = Router::new().route("/search", get(find));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/search", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    address
}

#[tokio::test]
async fn the_map_knows_a_house_under_any_name() {
    let map = map().await;
    let app = app(|c| c.geocoder_url = map).await;
    started(&app).await;
    let venue = |id: &str, name: &str, address: &str| Venue {
        id: id.into(),
        name: name.into(),
        address: address.into(),
        city: "Wuppertal".into(),
        ..Venue::default()
    };
    let loch = venue("loch", "Loch", "Plateniusstr. 1");
    app.store.save_venue(&loch).await.unwrap();
    crate::whereabouts::find(&app, "loch").await.unwrap();
    let known = app.store.venue("loch").await.unwrap().unwrap();
    let ids = (known.osm_id.as_deref(), known.wikidata_id.as_deref());
    assert_eq!(ids, (Some("way/9"), Some("Q9")));
    assert_eq!(known.lat, Some(51.2501), "the address says where it is");

    // A tour calls it something else.
    let around = known.point().unwrap();
    let id = crate::tour::venue(&app, "Loch im Ölberg", "Wuppertal", around);
    assert_eq!(id.await.unwrap(), "loch");
    let other = crate::tour::venue(&app, "Börse", "Wuppertal", around);
    assert_eq!(other.await.unwrap(), "boerse");

    // Somebody has added it twice.
    let page = open(&app, "/ort/loch").await.body;
    assert!(page.contains("https://www.openstreetmap.org/way/9"));
    assert!(!page.contains("steht noch einmal hier"));
    let twin = Venue {
        osm_id: known.osm_id,
        ..venue("verein", "Kulturverein", "")
    };
    app.store.save_venue(&twin).await.unwrap();
    let page = open(&app, "/ort/loch").await.body;
    assert!(page.contains("steht noch einmal hier, als Kulturverein"));

    // It was another house after all.
    let edit = "name=Etwas+anderes&address=Plateniusstr.+1&city=Wuppertal";
    post(&app, "/ort/loch/angaben", edit).await;
    let v = app.store.venue("loch").await.unwrap().unwrap();
    assert_eq!((v.osm_id, v.wikidata_id), (None, None));
}

#[tokio::test]
async fn a_museum_says_whether_it_is_open() {
    let lookup = |axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>| async move {
        // One of them was drawn anew.
        let known = q["osm_ids"] == "W9";
        let hits = known.then(|| {
            serde_json::json!({"lat": "51.25", "lon": "7.15", "osm_type": "way", "osm_id": 9,
                "extratags": {"opening_hours": "00:00-24:00"}})
        });
        axum::Json(hits.into_iter().collect::<Vec<_>>())
    };
    let site = Router::new()
        .route("/lookup", get(lookup))
        .route("/search", get(|| async { "[]" }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let map = format!("http://{}/search", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let app = app(|c| c.geocoder_url = map).await;
    started(&app).await;
    let house = |id: &str, osm: &str| Venue {
        id: id.into(),
        name: id.into(),
        address: "Turmhof 8".into(),
        city: "Wuppertal".into(),
        osm_id: Some(osm.into()),
        ..Venue::default()
    };
    for (id, osm) in [("haus", "way/9"), ("alt", "node/1")] {
        app.store.save_venue(&house(id, osm)).await.unwrap();
        crate::whereabouts::find(&app, id).await.unwrap();
    }
    let alt = app.store.venue("alt").await.unwrap().unwrap();
    assert_eq!((alt.osm_id, alt.opening_hours), (None, None));
    let hours = app
        .store
        .venue("haus")
        .await
        .unwrap()
        .unwrap()
        .opening_hours;
    assert_eq!(hours.as_deref(), Some("00:00-24:00"));

    let url = "https://haus.example";
    let c = app.store.add_channel("haus", url, "web", 72).await.unwrap();
    let show = happenings_core::EventCandidate {
        schema_type: happenings_core::SchemaType::ExhibitionEvent,
        end_date: Some(Utc::now() + Duration::days(60)),
        all_day: true,
        ..happenings_core::EventCandidate::new("Glas", Utc::now() - Duration::days(5))
    };
    app.store.observe(c, "haus", &show).await.unwrap();
    let id = app.store.upcoming(Utc::now()).await.unwrap()[0].id;
    for page in ["/museen", "/ort/haus", &format!("/event/{id}")] {
        let body = open(&app, page).await.body;
        // On holidays it says less.
        let known = ["Jetzt offen bis 24 Uhr", "Heute vielleicht andere"];
        assert!(known.iter().any(|w| body.contains(w)), "{page}");
        assert_eq!(body.contains("openstreetmap.org/way/9"), page != "/museen");
    }
}
