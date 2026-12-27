//! Pages with a recipe are read without a model (ADR 0040).

use super::*;
use happenings_extract_recipe::Recipe;

type Shared = Arc<Mutex<String>>;

/// A venue without feed and event data. Counts what the model is asked.
async fn hall(list: Shared) -> (String, Arc<Mutex<usize>>) {
    let asked = Arc::new(Mutex::new(0));
    let count = asked.clone();
    let day = (Utc::now() + Duration::days(9)).format("%Y-%m-%d");
    let told = format!(
        r#"{{"events":[{{"title":"Lotte Fluss & Band","start":"{day}T20:00"}},
            {{"title":"Kneipenquiz","start":"{day}T19:00"}}],"open":[]}}"#
    );
    let site = Router::new()
        .route("/", get(|| async { Html("Willkommen! ".repeat(500_000)) }))
        .route(
            "/programm",
            get(move || {
                let page = list.lock().unwrap().clone();
                async move { Html(page) }
            }),
        )
        .route(
            "/v1/chat/completions",
            axum::routing::post(move || async move {
                *count.lock().unwrap() += 1;
                axum::Json(serde_json::json!({"choices": [{"message": {"content": told}}]}))
            }),
        )
        .fallback(|| async { StatusCode::NOT_FOUND });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address, asked)
}

fn programme(class: &str) -> String {
    let day = (Utc::now() + Duration::days(9)).format("%d.%m.%Y");
    let over = (Utc::now() - Duration::days(30)).format("%d.%m.%Y");
    let entry = |day: String, hour: u32, title: &str, link: &str| {
        format!(
            r#"<div class="{class}"><h2>{title}</h2><p>{day}, {hour} Uhr</p><a href="/{link}">Mehr</a></div>"#
        )
    };
    format!(
        "<h1>Unser Programm mit allem, was in den nächsten Wochen in der Halle los ist</h1>{}{}{}",
        entry(over.to_string(), 20, "Vorbei", "1"),
        entry(day.to_string(), 20, "Lotte Fluss &amp; Band", "2"),
        entry(day.to_string(), 19, "Kneipenquiz", "3"),
    )
}

fn recipe(site: &str) -> Recipe {
    let text = format!(
        r#"
        [recipe]
        id = "halle"
        version = "1.0.0"
        source_url = "{site}/programm"
        strategy = "css"
        saved = "2026-12-27"
        instead_of = ["{site}"]
        [css]
        item = ".gig"
        title = "h2"
        start = "p"
        url = "a@href"
        "#
    );
    Recipe::parse(&text).unwrap()
}

async fn events(app: &App) -> Vec<(i64, String)> {
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    all.into_iter().map(|e| (e.id, e.title)).collect()
}

#[tokio::test]
async fn a_recipe_needs_no_model_and_leads_to_the_programme() {
    // The start page is too large to be read.
    let (site, _) = hall(Arc::new(Mutex::new(programme("gig")))).await;
    let mut app = app(|_| {}).await;
    Arc::get_mut(&mut app.0).unwrap().reader.recipes = vec![recipe(&site)];
    started(&app).await;
    add(&app, &format!("url={site}/&name=Halle")).await;
    let titles: Vec<String> = events(&app).await.into_iter().map(|e| e.1).collect();
    assert_eq!(titles, ["Kneipenquiz", "Lotte Fluss & Band"]);
    let page = open(&app, "/ort/halle").await.body;
    assert!(page.contains("Rezept für diese Website"), "{page}");
}

#[tokio::test]
async fn changing_between_model_and_recipe_doubles_nothing() {
    let list = Arc::new(Mutex::new(programme("gig")));
    let (site, asked) = hall(list.clone()).await;
    let mut app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(format!("{site}/v1")), Some("m-8b".into()));
    })
    .await;
    started(&app).await;
    add(&app, &format!("url={site}/programm&name=Halle")).await;
    let before = events(&app).await;
    assert_eq!(before.len(), 2);
    let by_model = *asked.lock().unwrap();
    assert!(by_model > 0);
    let read = |app: &App| {
        let app = app.clone();
        async move {
            let c = app.store.channels().await.unwrap().remove(0);
            schedule::run(&app, &c).await.unwrap().unwrap()
        }
    };

    // The next version of the program knows this page. The model gave no links, the recipe does.
    Arc::get_mut(&mut app.0).unwrap().reader.recipes = vec![recipe(&site)];
    let tally = read(&app).await;
    assert_eq!((tally.found, tally.new), (2, 0));
    assert_eq!(events(&app).await, before);
    assert_eq!(*asked.lock().unwrap(), by_model, "the model has a rest");
    let seen = app.store.observations(before[0].0).await.unwrap();
    assert_eq!((seen.len(), seen[0].extractor.as_str()), (1, "recipe"));

    // The website is rebuilt: the recipe finds nothing, so the model has to help again.
    *list.lock().unwrap() = programme("termin");
    let tally = read(&app).await;
    assert_eq!((tally.found, tally.new), (2, 0));
    assert!(*asked.lock().unwrap() > by_model);
    assert_eq!(events(&app).await, before);
}
