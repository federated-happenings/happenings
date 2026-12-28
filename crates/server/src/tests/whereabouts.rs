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
async fn a_shorter_name_needs_something_that_agrees() {
    let find = |axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>| async move {
        let hit = |name: &str, lat: &str, id: u64, tag: (&str, &str), site: &str| {
            serde_json::json!({
                "lat": lat, "lon": "6.77", "name": name, "osm_type": "way", "osm_id": id,
                "category": tag.0, "type": tag.1, "extratags": {"website": site},
                "address": {"city": "Düsseldorf", "country": "Deutschland"}})
        };
        let museum = ("tourism", "museum");
        let site = "https://www.sammlung.example/besuch";
        let k20 = hit("K20 - Kunstsammlung NRW", "51.2279", 20, museum, site);
        let k21 = hit("K21 - Kunstsammlung NRW", "51.2170", 21, museum, site);
        let hits = match q["q"].as_str() {
            "Grabbeplatz 5, Düsseldorf" => vec![hit("", "51.2280", 1, ("building", "yes"), "")],
            // The office is in one of the houses.
            "Grabbeplatz 7, Düsseldorf" => vec![k20],
            "Johannisberg 40, Düsseldorf" => vec![
                hit("", "51.2280", 5, ("building", "yes"), ""),
                hit(
                    "Stadthalle",
                    "51.2280",
                    6,
                    ("amenity", "arts_centre"),
                    "https://www.halle.example/",
                ),
                hit(
                    "Bistro",
                    "51.2280",
                    7,
                    ("amenity", "restaurant"),
                    "https://www.halle.example/",
                ),
            ],
            "K20, Düsseldorf" => vec![k20],
            "K21, Düsseldorf" => vec![k21],
            "Kunstsammlung, Düsseldorf" => vec![
                hit("Kunstsammlung", "51.2280", 2, ("amenity", "parking"), ""),
                k20,
                k21,
            ],
            "Halle, Düsseldorf" => vec![
                hit("Halle am Platz", "51.2280", 3, ("amenity", "cafe"), ""),
                hit(
                    "Halle für Kunst",
                    "51.2281",
                    4,
                    ("amenity", "arts_centre"),
                    "",
                ),
            ],
            _ => Vec::new(),
        };
        axum::Json(hits)
    };
    let site = Router::new().route("/search", get(find));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let map = format!("http://{}/search", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let app = app(|c| c.geocoder_url = map).await;
    let there = "Grabbeplatz 5";
    let web = "https://sammlung.example/";
    let look = |id: &'static str, name: &'static str, address: &'static str, url: &'static str| {
        let app = &app;
        async move {
            let v = Venue {
                id: id.into(),
                name: name.into(),
                address: address.into(),
                city: "Düsseldorf".into(),
                url: Some(url.to_owned()).filter(|u| !u.is_empty()),
                ..Venue::default()
            };
            app.store.save_venue(&v).await.unwrap();
            crate::whereabouts::find(app, id).await.unwrap();
            app.store.venue(id).await.unwrap().unwrap().osm_id
        }
    };
    let k20 = look("k20", "K20", there, "").await;
    assert_eq!(k20.as_deref(), Some("way/20"));
    let hall = look("halle", "Halle Düsseldorf", there, "").await;
    assert_eq!(hall.as_deref(), Some("way/4"), "not the café");
    let k21 = look("k21", "K21", "", web).await;
    assert_eq!(k21.as_deref(), Some("way/21"), "the website says so");
    assert_eq!(look("far", "K21", there, "").await, None);
    assert_eq!(look("bare", "K20", "", "").await, None);
    // Two museums share the website, and the car park has the very name.
    assert_eq!(look("either", "Kunstsammlung", "", web).await, None);

    // The name is not on the map, but the address and the website are.
    let (at, site) = ("Johannisberg 40", "https://halle.example/programm");
    let hall = look("saal", "Großer Saal", at, site).await;
    assert_eq!(hall.as_deref(), Some("way/6"));
    assert_eq!(look("other", "Großer Saal", at, web).await, None);
    assert_eq!(look("mute", "Großer Saal", at, "").await, None);

    // One of two houses is at the address of the museum, and nobody has named the houses yet.
    let name = "Kunstsammlung Nordrhein-Westfalen";
    assert_eq!(look("museum", name, "Grabbeplatz 7", web).await, None);
    assert_eq!(look("short", "Kunstsammlung", there, web).await, None);

    // Once a venue has houses, they have the entry and it has none.
    let whole = look("whole", "K20", there, web).await;
    assert_eq!(whole.as_deref(), Some("way/20"));
    app.store.add_house("whole", "k20").await.unwrap();
    // Not only when its turn comes, which may take a month.
    let whole = app.store.venue("whole").await.unwrap().unwrap();
    assert_eq!((whole.osm_id, whole.opening_hours), (None, None));
    for id in ["whole", "k20"] {
        crate::whereabouts::find(&app, id).await.unwrap();
    }
    let whole = app.store.venue("whole").await.unwrap().unwrap();
    assert_eq!(whole.osm_id, None);
    let k20 = app.store.venue("k20").await.unwrap().unwrap();
    assert_eq!(k20.osm_id.as_deref(), Some("way/20"));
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
