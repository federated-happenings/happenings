//! Where venues are: imprint, map, and what people entered (issue 88).

use super::*;
use axum::extract::RawQuery;
use happenings_store::Venue;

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
