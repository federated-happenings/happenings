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

pub(super) const BOTH: &str = r#"{"pages":[{"page":1,"here":"","there":"","verdict":"same"},{"page":2,"here":"","there":"","verdict":"same"}],"what":"Bildhauerin","fields":["Glas","Bronze"],"about":[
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
    assert!(seen[2].contains("Klares Glas\nExhibitionEvent\nKunsthaus, Haan"));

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

/// A club night with a DJ hardly anybody has heard of. Whatever is searched for finds a tax
/// office and a profile at SoundCloud, unless `blocked`.
async fn club(
    reply: &'static str,
    blocked: Arc<Mutex<bool>>,
) -> (App, i64, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let (searches, questions, base) = (asked.clone(), asked.clone(), at.clone());
    let site = Router::new()
        .route(
            "/search",
            get(move |axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                searches.lock().unwrap().push(format!("search {}", q["q"]));
                axum::Json(match *blocked.lock().unwrap() {
                    true => serde_json::json!({"results": [], "unresponsive_engines": [["duckduckgo", "CAPTCHA"]]}),
                    false => serde_json::json!({"results": [
                        {"title": "Steuerbüro", "url": format!("{base}/tax")},
                        {"title": "RA", "url": "https://ra.co/dj/vexo"},
                        {"title": "VEXO, Nachtstück", "url": "https://m.soundcloud.com/vexo/nachtstueck"},
                    ]}),
                })
            }),
        )
        .route(
            "/oembed",
            get(|axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                assert_eq!(q["url"], "https://soundcloud.com/vexo");
                axum::Json(serde_json::json!({"title": "VEXO", "description": "DJ & Producer.\nResident at Nachtwerk Collective.\nhttps://vexo.example/"}))
            }),
        )
        .route("/tax", get(|| async { Html("<p>Steuern in Kiel</p>") }))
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
        (c.search_url, c.soundcloud_url) = (Some(at.clone()), Some(format!("{at}/oembed")));
    })
    .await;
    started(&app).await;
    let hall = Venue {
        id: "keller".into(),
        name: "Keller".into(),
        city: "Haan".into(),
        ..Default::default()
    };
    app.store.save_venue(&hall).await.unwrap();
    let channel = app
        .store
        .add_channel("keller", "https://keller.example/", "web", 72);
    let night = EventCandidate {
        schema_type: SchemaType::MusicEvent,
        performers: vec!["VEXO".into(), "Ole Beispiel".into()],
        description: Some("Eine Nacht mit dem Nachtwerk Collective".into()),
        ..EventCandidate::new("Lange Nacht", Utc::now() + Duration::days(1))
    };
    app.store
        .observe(channel.await.unwrap(), "keller", &night)
        .await
        .unwrap();
    let id = app.store.artist_named("VEXO").await.unwrap();
    post(&app, &format!("/kuenstler/{id}/recherche"), "").await;
    (app, id, asked)
}

const PROVEN: &str = r#"{"pages":[{"page":1,"here":"Nachtwerk Collective","there":"Resident at Nachtwerk Collective","verdict":"same"}],
    "what":"DJ & Producer","about":[],"fields":[]}"#;

#[tokio::test]
async fn a_profile_with_two_lines_is_enough_if_it_fits() {
    let (app, id, asked) = club(PROVEN, Arc::default()).await;
    crate::profile::next(&app).await.unwrap();
    let seen = asked.lock().unwrap().clone();
    assert_eq!(
        seen[..3],
        [
            "search \"VEXO\" Musik Haan",
            "search \"VEXO\" soundcloud",
            "search \"VEXO\" \"Ole Beispiel\""
        ]
    );
    let question = seen.last().unwrap();
    assert!(
        question.contains("With Ole Beispiel") && question.contains("https://soundcloud.com/vexo")
    );
    assert!(!question.contains("ra.co"), "we do not read there");
    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert_eq!(
        (&*p.state, &*p.how, &*p.what),
        ("done", "model", "DJ & Producer")
    );
    assert_eq!(p.links, "https://soundcloud.com/vexo");
    assert_eq!(p.url.as_deref(), Some("https://vexo.example/"));
    // It says why, and one press takes it back.
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Resident at Nachtwerk Collective"));
    let v = app.store.verdict("profile", id, 0).await.unwrap().unwrap();
    assert!(crate::judge::undo(&app, v.id).await.unwrap());
    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert_eq!(p.state, "open");
}

#[tokio::test]
async fn a_name_alone_is_no_proof() {
    const NAME: &str = r#"{"pages":[{"page":1,"here":"VEXO","there":"VEXO","verdict":"same"}],"what":"DJ","about":[],"fields":[]}"#;
    let (app, id, _) = club(NAME, Arc::default()).await;
    crate::profile::next(&app).await.unwrap();
    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert_eq!((&*p.state, &*p.how), ("open", ""));
    const UNCLEAR: &str = r#"{"pages":[{"page":1,"here":"","there":"","verdict":"unclear"}],"what":null,"about":[],"fields":[]}"#;
    let (app, id, _) = club(UNCLEAR, Arc::default()).await;
    crate::profile::next(&app).await.unwrap();
    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert_eq!((&*p.state, &*p.note), ("none", ""), "looked for, not found");
}

#[tokio::test]
async fn a_blocked_search_says_nothing_about_anybody() {
    let blocked = Arc::new(Mutex::new(true));
    let (app, id, asked) = club(PROVEN, blocked.clone()).await;
    crate::profile::next(&app).await.unwrap();
    assert_eq!(
        asked.lock().unwrap().len(),
        2,
        "the name, and somebody everybody knows"
    );
    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert!(p.state == "none" && p.note.contains("sperren uns"));
    assert!(p.next_at < Utc::now() + Duration::hours(1));
    // Meanwhile nobody is searched for, and nobody goes empty.
    crate::profile::next(&app).await.unwrap();
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert!(matches!(
        crate::search::web(&app, "x").await,
        Err(crate::search::SearchError::Blocked)
    ));

    *blocked.lock().unwrap() = false;
    app.store.set_instance("search_rest", "").await.unwrap();
    post(&app, &format!("/kuenstler/{id}/recherche"), "").await;
    crate::profile::next(&app).await.unwrap();
    let p = app.store.artist_profile(id).await.unwrap().unwrap();
    assert_eq!(p.state, "done");
}
