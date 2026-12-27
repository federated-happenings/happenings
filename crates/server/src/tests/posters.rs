//! Our own posters, after the original or made up (ADR 0031).

use super::*;
use axum::response::IntoResponse;

/// A page with a poster on it, and a model that reads and sees. Counts how often it was shown
/// a picture. `limits`: it knows `max_tokens`.
pub(super) async fn gallery(seen: &'static str, limits: bool) -> (String, Arc<Mutex<usize>>) {
    let looked = Arc::new(Mutex::new(0));
    let count = looked.clone();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(600, 800)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    let site = Router::new()
        .route("/lotte", get(|| async {
            Html(r#"<h1>Lotte Fluss</h1><img src="/logo.png"><img src="/plakat.png"><p>Lotte Fluss singt leise Lieder über laute Städte, und danach ist noch lange nicht Schluss.</p>"#)
        }))
        .route("/plakat.png", get(move || async move { png }))
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |body: String| async move {
                let picture = body.contains("image_url");
                if body.contains("max_tokens") && !limits {
                    let error = "Unsupported parameter: max_tokens".into_response();
                    return (StatusCode::BAD_REQUEST, error);
                }
                *count.lock().unwrap() += usize::from(picture);
                let content = match picture {
                    true => seen,
                    false => r#"{"description":"Lotte Fluss singt leise Lieder über laute Städte","genres":[]}"#,
                };
                let answer = serde_json::json!({"choices": [{"message": {"content": content}}]});
                (StatusCode::OK, axum::Json(answer).into_response())
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address, looked)
}

pub(super) async fn lotte(address: &str) -> (App, i64) {
    let model = format!("{address}/v1");
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("m".into()))).await;
    started(&app).await;
    let hall = happenings_store::Venue {
        id: "halle".into(),
        name: "Halle".into(),
        paper: Some("#ff9fc6".into()),
        ink: Some("#7a0019".into()),
        ..Default::default()
    };
    app.store.save_venue(&hall).await.unwrap();
    let channel = app
        .store
        .add_channel("halle", "https://halle.example/", "web", 72)
        .await
        .unwrap();
    let event = happenings_core::EventCandidate {
        source_uid: Some("1".into()),
        url: Some(format!("{address}/lotte")),
        ..happenings_core::EventCandidate::new("Lotte Fluss", Utc::now() + Duration::days(3))
    };
    app.store.observe(channel, "halle", &event).await.unwrap();
    let id = app.store.upcoming(Utc::now()).await.unwrap()[0].id;
    (app, id)
}

#[tokio::test]
async fn a_poster_becomes_one_of_ours() {
    let (address, looked) = gallery(
        r##"{"poster":true,"paper":"#0f3d3e","ink":"#ffd6a5","accent":"#e4572e","face":"serif",
            "shapes":[{"form":"disc","x":-2,"y":3,"w":9,"h":9,"accent":true},{"form":"dots","x":6,"y":1,"w":5,"h":5}]}"##,
        true,
    )
    .await;
    let (app, id) = lotte(&address).await;
    let path = format!("/event/{id}");
    // Before anybody has looked it hangs in the venue's colours, with a motif of ours.
    let page = open(&app, &path).await.body;
    assert!(page.contains("--gp:#ff9fc6") && page.contains("hp-motif"));
    assert!(!page.contains("Vom Plakat"));

    research_all(&app).await;
    let page = open(&app, &path).await.body;
    assert!(page.contains("--gp:#0f3d3e;--gi:#ffd6a5"), "{page}");
    assert!(page.contains(r#"data-face="serif""#) && page.contains("Vom Plakat"));
    let event = app.store.event(id).await.unwrap().unwrap();
    let venue = app.store.venue("halle").await.unwrap().unwrap();
    let poster = crate::share::poster(&event, &venue, app.config.tz);
    assert_eq!((poster.motif.len(), &*poster.paper), (2, "#0f3d3e"));

    // Somebody wants another one, then none, then the first again.
    let dress = format!("{path}/aussehen");
    post(&app, &dress, "paper=%23000000&ink=%23000000&from=dice").await;
    let page = open(&app, &path).await.body;
    assert!(page.contains("--gp:#0f3d3e") && page.contains("hp-motif"));
    assert!(
        !page.contains("#e4572e"),
        "the shapes are others, the colours stay"
    );
    post(&app, &dress, "paper=%23123456&ink=%23ffffff&motif=-").await;
    let page = open(&app, &path).await.body;
    assert!(page.contains("--gp:#123456") && !page.contains("hp-motif"));
    post(&app, &dress, "paper=%23000000&ink=%23000000&from=reset").await;
    assert!(open(&app, &path).await.body.contains("--gp:#0f3d3e"));
    assert_eq!(*looked.lock().unwrap(), 1, "a poster is looked at once");
}

#[tokio::test]
async fn a_logo_is_no_poster_and_is_not_asked_about_again() {
    let (address, looked) = gallery(r#"{"poster":false}"#, false).await;
    let (app, id) = lotte(&address).await;
    research_all(&app).await;
    let found = app.store.research(id).await.unwrap().unwrap();
    assert_eq!((&*found.state, &*found.poster), ("done", "-"));
    assert!(app
        .store
        .due_research(Utc::now() + Duration::days(2))
        .await
        .unwrap()
        .is_empty());
    assert_eq!(*looked.lock().unwrap(), 1);
}

#[tokio::test]
async fn a_model_that_cannot_see_costs_nothing_but_the_poster() {
    let (address, _) = gallery("Ich kann keine Bilder sehen", true).await;
    let (app, id) = lotte(&address).await;
    research_all(&app).await;
    let found = app.store.research(id).await.unwrap().unwrap();
    assert_eq!((&*found.state, &*found.poster), ("done", ""));
    assert!(found.description.is_some());
    assert!(found.next_at > Utc::now() + Duration::days(6));
}
