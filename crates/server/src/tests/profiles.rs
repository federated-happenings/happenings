//! Who artists are, as the web says (ADR 0034).

use super::*;
use axum::extract::RawQuery;
use axum::response::IntoResponse;
use happenings_core::{EventCandidate, SchemaType};
use happenings_store::Venue;

/// A search engine, a Wikipedia, some pages and a model. The model says `reply` to everything.
pub(super) async fn web(reply: &'static str, asked: Arc<Mutex<Vec<String>>>) -> (App, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let (hits, wiki, questions) = (at.clone(), at.clone(), asked.clone());
    let busy = Arc::new(Mutex::new(false));
    let pad = "Ein ganz normaler Satz über Kunst, damit hier etwas steht.";
    let site = Router::new()
        .route(
            "/search",
            get(move |RawQuery(q): RawQuery| async move {
                asked.lock().unwrap().push(format!("search {}", q.unwrap_or_default()));
                axum::Json(serde_json::json!({"results": [
                    {"title": "Ina Quarz", "url": format!("{hits}/tax"), "content": ""},
                    {"title": "Insta", "url": "https://www.instagram.com/inaquarz/"},
                    {"title": "Ina Quarz im Kunsthaus", "url": format!("{hits}/magazin")}
                ]}))
            }),
        )
        .route(
            "/w/api.php",
            get(move || async move {
                if !std::mem::replace(&mut *busy.lock().unwrap(), true) {
                    return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "0")], "later").into_response();
                }
                axum::Json(serde_json::json!({"query": {"pages": [
                    {"title": "Ina Quarz (Begriffsklärung)", "index": 1, "fullurl": format!("{wiki}/list"), "pageprops": {"disambiguation": ""}},
                ]}})).into_response()
            }),
        )
        .route("/list", get(|| async { panic!("a list of namesakes is nobody") }))
        .route("/tax", get(move || async move { Html(format!("<p>Ina Quarz ist Steuerberaterin in Kiel. {pad}</p>")) }))
        .route("/magazin", get(move || async move { Html(format!(
            "<p>Ina Quarz ist Bildhauerin und arbeitet mit Glas.</p><p>Zuletzt im Kunsthaus, Haan. {pad}</p>
             <a href='https://inaquarz.example/werke'>Website</a><a href='https://www.instagram.com/inaquarz/'>Instagram</a>"
        )) }))
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |axum::Json(q): axum::Json<serde_json::Value>| async move {
                questions.lock().unwrap().push(q["messages"][1]["content"].as_str().unwrap().into());
                axum::Json(serde_json::json!({"choices": [{"message": {"content": reply}}]}))
            }),
        );
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(format!("{at}/v1")), Some("m-8b".into()));
        (c.search_url, c.wikipedia_url) = (Some(at.clone()), Some(at.clone()));
    })
    .await;
    started(&app).await;
    (app, at)
}

/// An exhibition at a house in this city. Returns the artist.
pub(super) async fn exhibition(app: &App, city: &str) -> i64 {
    let house = Venue {
        id: "haus".into(),
        name: "Kunsthaus".into(),
        city: city.into(),
        ..Default::default()
    };
    app.store.save_venue(&house).await.unwrap();
    let channel = app
        .store
        .add_channel("haus", "https://haus.example/", "web", 72);
    let show = EventCandidate {
        schema_type: SchemaType::ExhibitionEvent,
        performers: vec!["Ina Quarz".into()],
        ..EventCandidate::new("Klares Glas", Utc::now() + Duration::days(3))
    };
    let channel = channel.await.unwrap();
    app.store.observe(channel, "haus", &show).await.unwrap();
    app.store.artist_named("Ina Quarz").await.unwrap()
}

pub(super) const BOTH: &str = r#"{"same":[1,2],"what":"Bildhauerin","fields":["Glas","Bronze"],"about":[
    {"page":1,"text":"Ina Quarz ist Bildhauerin und arbeitet mit Glas."},
    {"page":2,"text":"Ina Quarz ist Steuerberaterin in Kiel."},
    {"page":1,"text":"Sie ist weltberühmt und unglaublich teuer."}]}"#;

#[tokio::test]
async fn a_page_that_names_the_venue_needs_no_person() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (app, at) = web(BOTH, asked.clone()).await;
    let id = exhibition(&app, "Haan").await;
    crate::profile::next(&app).await.unwrap();
    crate::profile::next(&app).await.unwrap();
    let seen = asked.lock().unwrap().clone();
    assert_eq!(seen.len(), 3, "two searches, one question: {seen:?}");
    assert!(seen[2].contains("ExhibitionEvent: Klares Glas, Kunsthaus Haan"));

    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert_eq!((&*p.state, &*p.how), ("done", "venue"));
    // The model fell for the namesake, too. Her page proves nothing, so she stays out.
    assert_eq!(p.about, "Ina Quarz ist Bildhauerin und arbeitet mit Glas.");
    assert_eq!(p.sources, format!("{at}/magazin"));
    let page = open(&app, &format!("/kuenstler/{id}")).await.body;
    assert!(page.contains("Bildhauerin: Glas") && !page.contains("Bronze"));
    assert!(page.contains("https://inaquarz.example/") && page.contains(">Instagram<"));
    assert!(!page.contains("Steuer") && !page.contains("weltberühmt"));

    // Wrong after all: text and website go, and the page is not used again.
    post(&app, &format!("/kuenstler/{id}/profil"), "value=nein").await;
    assert!(app.store.artist(id).await.unwrap().unwrap().url.is_none());
    crate::profile::next(&app).await.unwrap();
    assert_eq!(asked.lock().unwrap().len(), 3, "a person has the last word");
    post(&app, &format!("/kuenstler/{id}/recherche"), "").await;
    crate::profile::next(&app).await.unwrap();
    let last = asked.lock().unwrap().last().unwrap().clone();
    assert!(last.contains("/tax") && !last.contains("/magazin"));
}

#[tokio::test]
async fn without_proof_the_model_looks_again_or_a_person_says_it() {
    let (app, _) = web(BOTH, Arc::default()).await;
    let id = exhibition(&app, "Mettmann").await;
    crate::profile::next(&app).await.unwrap();
    let path = format!("/kuenstler/{id}");
    let page = open(&app, &path).await.body;
    assert!(page.contains("Ist das Ina Quarz?") && page.contains("Ja, das passt"));
    assert!(app.store.artist(id).await.unwrap().unwrap().url.is_none());
    // The model has a second look (judge.rs), but nobody has to wait for it.
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Welche Künstler*in ist das?") && !jobs.contains("Braucht dich</h2>"));

    post(&app, &format!("{path}/profil"), "value=ja").await;
    let page = open(&app, &path).await.body;
    assert!(page.contains("Von Hand bestätigt") && !page.contains("Ist das Ina"));
    let url = app.store.artist(id).await.unwrap().unwrap().url;
    assert_eq!(url.as_deref(), Some("https://inaquarz.example/"));
    // Searching again keeps what a person has confirmed.
    post(&app, &format!("{path}/recherche"), "").await;
    crate::profile::next(&app).await.unwrap();
    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert_eq!((&*p.state, p.asked), ("done", false));
}

#[tokio::test]
async fn searching_waits_for_a_model_and_an_engine_can_be_chosen() {
    let app = app(|_| {}).await;
    started(&app).await;
    let id = exhibition(&app, "Haan").await;
    let path = format!("/kuenstler/{id}");
    assert!(open(&app, &path).await.body.contains("Im Netz suchen"));
    post(&app, &format!("{path}/recherche"), "").await;
    crate::profile::next(&app).await.unwrap();
    let page = open(&app, &path).await.body;
    assert!(page.contains("Wartet auf ein Sprachmodell"));

    let wrong = post(&app, "/agenten/suche", "kind=searxng&url=searxng").await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    let wrong = post(&app, "/agenten/suche", "kind=brave&key=").await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    let form = "kind=searxng&url=http://127.0.0.1:9/search";
    let next = post(&app, "/agenten/suche", form).await.location;
    let page = open(&app, next.split('#').next().unwrap()).await.body;
    assert!(page.contains("antwortet nicht") && page.contains(r#"value="http://127.0.0.1:9""#));
    post(&app, "/agenten/suche", "kind=brave&key=geheim").await;
    let page = open(&app, "/agenten").await.body;
    assert!(page.contains("über Brave") && !page.contains("geheim"));
    post(&app, "/agenten/suche", "kind=").await;
    assert!(!crate::search::ready(&app).await);
}
