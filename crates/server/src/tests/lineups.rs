//! Who plays, as the event's own page says (ADR 0070).

use super::*;
use happenings_core::{EventCandidate, SchemaType};

/// A club whose programme names no artists, and a model that reads the page of the night.
async fn club(names: Arc<Mutex<Vec<&'static str>>>) -> (App, String, Arc<Mutex<u32>>) {
    let asked = Arc::new(Mutex::new(0));
    let count = asked.clone();
    let site = Router::new()
        .route("/nacht", get(|| async {
            Html("<h1>Kellernacht</h1><p>Kellernacht auf zwei Floors.</p><h2>Keller</h2><p>Ada Umspann, Trafo Süd</p><h2>Dach</h2><p>Kabelbrand, DJ Nordbahn und viele, viele andere</p>")
        }))
        .route(
            "/v1/chat/completions",
            axum::routing::post(move || async move {
                *count.lock().unwrap() += 1;
                let names = names.lock().unwrap().clone();
                if names.is_empty() {
                    return Err(StatusCode::BAD_GATEWAY);
                }
                let content = serde_json::json!({"description": null, "genres": ["Floors"], "artists": names, "sales": []});
                Ok(axum::Json(serde_json::json!({"choices": [{"message": {"content": content.to_string()}}]})))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(format!("{at}/v1")), Some("test-8b".into()));
    })
    .await;
    started(&app).await;
    let v = happenings_store::Venue {
        id: "keller".into(),
        name: "Keller".into(),
        ..Default::default()
    };
    app.store.save_venue(&v).await.unwrap();
    let c = app.store.add_channel("keller", &at, "web", 72).await;
    let night = EventCandidate {
        schema_type: SchemaType::MusicEvent,
        performers: vec!["Trafo Süd & Band".into()],
        url: Some(format!("{at}/nacht")),
        ..EventCandidate::new("Kellernacht", Utc::now() + Duration::days(3))
    };
    app.store
        .observe(c.unwrap(), "keller", &night)
        .await
        .unwrap();
    (app, at, asked)
}

async fn playing(app: &App) -> Vec<String> {
    let e = app.store.event(1).await.unwrap().unwrap();
    e.artists.into_iter().map(|a| a.name).collect()
}

#[tokio::test]
async fn a_club_night_gets_its_names_and_can_be_read_again() {
    let names = Arc::new(Mutex::new(vec!["Ada Umspann", "Trafo Süd", "Madonna"]));
    let (app, _, asked) = club(names.clone()).await;
    let page = open(&app, "/event/1").await.body;
    assert!(page.contains("noch nicht gelesen") && page.contains("Wird gelesen"));

    crate::research::next(&app).await.unwrap();
    // Nobody who is not printed there, and nobody twice.
    assert_eq!(playing(&app).await, ["Trafo Süd & Band", "Ada Umspann"]);
    let page = open(&app, "/event/1").await.body;
    assert!(page.contains("Eventseite, Sprachmodell (test-8b), 2 Namen"));
    assert!(page.contains("gelesen gerade eben") && page.contains("Neu lesen"));
    assert!(page.contains(r#"/nacht" target="_blank" rel="noopener"#));

    // The page is the same, but somebody asked. What is known stays if it goes wrong.
    names.lock().unwrap().clear();
    let to = post(&app, "/event/1/lesen", "").await.location;
    assert_eq!(to, "/event/1#quelle");
    assert!(open(&app, "/event/1").await.body.contains("Wird gelesen"));
    crate::research::next(&app).await.unwrap();
    assert!(*asked.lock().unwrap() > 1);
    let r = app.store.research(1).await.unwrap().unwrap();
    assert!(r.state == "done" && !r.note.is_empty() && r.genres == "Floors");

    names.lock().unwrap().extend(["Kabelbrand", "Ada Umspann"]);
    post(&app, "/event/1/lesen", "").await;
    crate::research::next(&app).await.unwrap();
    let all = playing(&app).await;
    assert_eq!(all, ["Trafo Süd & Band", "Ada Umspann", "Kabelbrand"]);
    let r = app.store.research(1).await.unwrap().unwrap();
    assert!(!r.again && r.note.is_empty());
}

#[tokio::test]
async fn an_outage_does_not_forget_who_asked() {
    let names = Arc::new(Mutex::new(vec!["Ada Umspann"]));
    let (app, ..) = club(names.clone()).await;
    crate::research::next(&app).await.unwrap();
    names.lock().unwrap().clear();
    // The second failure in a row is the model's, not the event's.
    for _ in 0..2 {
        post(&app, "/event/1/lesen", "").await;
        crate::research::next(&app).await.unwrap();
    }
    let r = app.store.research(1).await.unwrap().unwrap();
    assert!(r.again && r.state == "done" && r.next_at > Utc::now());
}
