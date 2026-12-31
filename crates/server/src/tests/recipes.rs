//! Pages with a recipe are read without a model (ADR 0040).

use super::*;
use crate::recipes;
use happenings_extract_recipe::Recipe;

type Shared = Arc<Mutex<String>>;

const GONE: &str = "gone";

/// A venue without feed and event data. Counts what the model is asked.
async fn hall(list: Shared) -> (String, Arc<Mutex<usize>>) {
    writing_hall(list, Arc::default()).await
}

/// Its model can write recipes, too: `drafts` are its answers, the last one again and again.
/// An empty one stands for a model that fails, `GONE` for one that is switched off.
async fn writing_hall(
    list: Shared,
    drafts: Arc<Mutex<Vec<String>>>,
) -> (String, Arc<Mutex<usize>>) {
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
            axum::routing::post(move |body: String| async move {
                *count.lock().unwrap() += 1;
                let mut content = told;
                if body.contains("CSS selectors") {
                    let mut drafts = drafts.lock().unwrap();
                    // An entry that is over is no example: nobody knows it.
                    assert!(body.contains("Kneipenquiz") && !body.contains("Vorbei"));
                    content = match drafts.len() {
                        1 => drafts[0].clone(),
                        _ => drafts.remove(0),
                    };
                }
                let content = Some(content).filter(|c| !c.is_empty());
                let answer = serde_json::json!({"choices": [{"message": {"content": content}}]});
                match content.as_deref() {
                    Some(GONE) => Err(StatusCode::NOT_FOUND),
                    _ => Ok(axum::Json(answer)),
                }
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

/// A venue the model reads, with its answers when it is asked for a recipe.
async fn read_by_model(
    list: &Shared,
    drafts: &[&str],
) -> (App, Arc<Mutex<usize>>, Arc<Mutex<Vec<String>>>) {
    let drafts = drafts.iter().map(|d| (*d).to_owned()).collect();
    let drafts: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(drafts));
    let (site, asked) = writing_hall(list.clone(), drafts.clone()).await;
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(format!("{site}/v1")), Some("m-8b".into()));
    })
    .await;
    started(&app).await;
    add(&app, &format!("url={site}/programm&name=Halle")).await;
    assert_eq!(events(&app).await.len(), 2);
    (app, asked, drafts)
}

async fn state(app: &App) -> String {
    let c = app.store.channels().await.unwrap().remove(0);
    let recipe = app.store.recipe(c.id).await.unwrap();
    recipe.map_or("none".into(), |r| r.state)
}

const GOOD: &str = r#"{"item":".gig","title":"h2","start":"p","url":"a@href"}"#;
/// Takes the link for the name.
const BAD: &str = r#"{"item":".gig","title":"a","start":"p"}"#;

#[tokio::test]
async fn a_model_makes_itself_superfluous_if_nothing_is_missing() {
    let list = Arc::new(Mutex::new(programme("gig")));
    let (mut app, asked, drafts) = read_by_model(&list, &[BAD, GOOD]).await;
    let before = events(&app).await;
    let questions = *asked.lock().unwrap();

    // The first answer is wrong, the second one finds what the model had found.
    recipes::next(&app, &mut 0).await.unwrap();
    assert_eq!(*asked.lock().unwrap(), questions + 2);
    assert_eq!(state(&app).await, "");
    let id = app.store.channels().await.unwrap()[0].id;
    let here = format!("/ort/halle/rezept/{id}");
    assert!(!open(&app, "/ort/halle").await.body.contains("Passt der"));
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains(&here) && jobs.contains("Ab jetzt ohne Sprachmodell"));
    assert!(jobs.contains("2 Events gefunden") && !jobs.contains("Braucht dich</h2>"));

    assert!(recipes::used(&app, id).await.unwrap().is_some());
    let questions = *asked.lock().unwrap();
    recipes::next(&app, &mut 0).await.unwrap();
    post(&app, "/ort/halle/lesen", "").await;
    settled(&app).await;
    let c = app.store.channels().await.unwrap().remove(0);
    assert_eq!(c.extractor.as_deref(), Some("recipe"));
    assert_eq!(*asked.lock().unwrap(), questions, "the model has a rest");
    assert_eq!(events(&app).await, before);

    // It counts before one that comes with the program.
    let ours = recipe(c.url.trim_end_matches("/programm"));
    Arc::get_mut(&mut app.0).unwrap().reader.recipes = vec![ours];
    assert_eq!(schedule::run(&app, &c).await.unwrap().unwrap().new, 0);
    Arc::get_mut(&mut app.0).unwrap().reader.recipes.clear();

    // The website is rebuilt: the model reads again and writes a new one.
    *list.lock().unwrap() = programme("termin");
    schedule::run(&app, &c).await.unwrap().unwrap();
    assert_eq!(events(&app).await, before);
    assert_eq!(state(&app).await, "again");
    *drafts.lock().unwrap() = vec![GOOD.replace("gig", "termin")];
    recipes::next(&app, &mut 0).await.unwrap();
    assert_eq!(state(&app).await, "");
    post(&app, "/ort/halle/lesen", "").await;
    settled(&app).await;
    let c = app.store.channels().await.unwrap().remove(0);
    assert_eq!(c.extractor.as_deref(), Some("recipe"));
    assert_eq!(events(&app).await, before);

    // Not wanted any more.
    post(&app, &here, "was=aus").await;
    settled(&app).await;
    let c = app.store.channels().await.unwrap().remove(0);
    assert_eq!(c.extractor.as_deref(), Some("llm"));
    assert_eq!(events(&app).await, before);
}

#[tokio::test]
async fn a_useless_or_refused_recipe_is_not_proposed_again() {
    let list = Arc::new(Mutex::new(programme("gig")));
    let (app, asked, drafts) = read_by_model(&list, &[BAD]).await;
    let questions = *asked.lock().unwrap();
    recipes::next(&app, &mut 0).await.unwrap();
    assert_eq!(state(&app).await, "failed");
    recipes::next(&app, &mut 0).await.unwrap();
    assert_eq!(*asked.lock().unwrap(), questions + 2);
    let id = app.store.channels().await.unwrap()[0].id;
    let here = format!("/ort/halle/rezept/{id}");
    assert!(open(&app, &here).await.body.contains("keinen Vorschlag"));
    assert!(!open(&app, "/jobs").await.body.contains(&here));
    // Nothing to agree to.
    assert_eq!(
        post(&app, &here, "was=ja").await.status,
        StatusCode::NOT_FOUND
    );

    // Somebody wants another try, and then says no.
    *drafts.lock().unwrap() = vec![GOOD.into()];
    post(&app, &here, "was=neu").await;
    recipes::next(&app, &mut 0).await.unwrap();
    assert_eq!(state(&app).await, "");
    let done = app.store.decided(9).await.unwrap();
    post(&app, &format!("/jobs/ki/{}/zurueck", done[0].id), "").await;
    recipes::next(&app, &mut 0).await.unwrap();
    assert_eq!(state(&app).await, "refused");
    assert_eq!(*asked.lock().unwrap(), questions + 3);
    assert!(recipes::used(&app, id).await.unwrap().is_none());
    assert_eq!(
        open(&app, "/ort/anderswo/rezept/1").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_model_that_does_not_help_does_not_spoil_a_page() {
    let list = Arc::new(Mutex::new(programme("gig")));
    let (app, asked, drafts) = read_by_model(&list, &[""]).await;
    let (questions, mut away) = (*asked.lock().unwrap(), 0);
    let first = recipes::next(&app, &mut away).await.unwrap();
    let second = recipes::next(&app, &mut away).await.unwrap();
    assert_eq!((second, away), (first * 2, 2));
    assert_eq!(state(&app).await, "none");
    assert_eq!(*asked.lock().unwrap(), questions + 2);
    // Switched off: the same.
    *drafts.lock().unwrap() = vec![GONE.into()];
    recipes::next(&app, &mut away).await.unwrap();
    assert_eq!((state(&app).await.as_str(), away), ("none", 3));
    *drafts.lock().unwrap() = vec![GOOD.into()];
    recipes::next(&app, &mut away).await.unwrap();
    assert_eq!((state(&app).await.as_str(), away), ("", 0));
}

#[tokio::test]
async fn a_recipe_that_misses_something_is_left_to_people() {
    let list = Arc::new(Mutex::new(programme("gig")));
    let (app, asked, _) = read_by_model(&list, &[BAD]).await;
    let id = app.store.channels().await.unwrap()[0].id;
    let row = happenings_store::ChannelRecipe {
        channel_id: id,
        proposal: Some("[recipe]".into()),
        state: "open".into(),
        events: "[]".into(),
        missing: r#"["Kneipenquiz, Fr 8.1."]"#.into(),
        model: "m-8b".into(),
        ..Default::default()
    };
    app.store.save_recipe(&row).await.unwrap();
    let questions = *asked.lock().unwrap();
    recipes::next(&app, &mut 0).await.unwrap();
    assert_eq!(*asked.lock().unwrap(), questions, "it was asked before");
    assert_eq!(state(&app).await, "open");
    assert!(recipes::used(&app, id).await.unwrap().is_none());
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Weiter mit Sprachmodell") && jobs.contains("Kneipenquiz, Fr 8.1."));
    assert!(!jobs.contains("Ohne Sprachmodell lesen?"));

    let done = app.store.decided(9).await.unwrap();
    post(&app, &format!("/jobs/ki/{}/zurueck", done[0].id), "").await;
    recipes::next(&app, &mut 0).await.unwrap();
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("Ohne Sprachmodell lesen?"));
    let page = open(&app, &format!("/ort/halle/rezept/{id}")).await.body;
    assert!(page.contains("Fehlt oder") && page.contains("Übernehmen"));
}

#[tokio::test]
async fn a_programme_on_two_pages_is_read_as_one() {
    let second = Arc::new(Mutex::new(None::<String>));
    let (one, two) = (programme("gig"), second.clone());
    let site = Router::new()
        .route("/programm", get(|| async { Html(one) }))
        .route(
            "/kantine",
            get(|| async move {
                two.lock()
                    .unwrap()
                    .clone()
                    .map(Html)
                    .ok_or(StatusCode::BAD_GATEWAY)
            }),
        )
        .fallback(|| async { StatusCode::NOT_FOUND });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let mut app = app(|_| {}).await;
    let text = format!(
        r#"
        [recipe]
        id = "halle"
        version = "1.0.0"
        source_url = "{at}/programm"
        strategy = "css"
        saved = "2026-12-31"
        more_pages = ["{at}/kantine"]
        [css]
        item = ".gig"
        title = "h2"
        start = "p"
        url = "a@href"
        "#
    );
    let recipe = Recipe::parse(&text).unwrap();
    Arc::get_mut(&mut app.0).unwrap().reader.recipes = vec![recipe];
    // The second page fails: the first counts all the same.
    let first = app.reader.read(&format!("{at}/programm")).await.unwrap();
    assert_eq!(first.candidates.len(), 2);
    started(&app).await;
    add(&app, &format!("url={at}/programm&name=Halle")).await;
    assert_eq!(events(&app).await.len(), 2);

    // Known from another reading, that had only the day.
    let day = (Utc::now() + Duration::days(9)).date_naive();
    let known = happenings_core::EventCandidate {
        all_day: true,
        url: Some(format!("{at}/k/7")),
        ..happenings_core::EventCandidate::new(
            "Moiré",
            day.and_time(chrono::NaiveTime::MIN).and_utc() - Duration::hours(1),
        )
    };
    let channel = app.store.channels().await.unwrap().remove(0);
    app.store
        .observe(channel.id, "halle", &known)
        .await
        .unwrap();
    let day = day.format("%d.%m.%Y");
    *second.lock().unwrap() = Some(format!(
        r#"<div class="gig"><h2>MOIRÉ</h2><p>{day}, 20 Uhr</p><a href="/k/7">x</a></div>
           <div class="gig"><h2>Ada Umspann</h2><p>{day}, 21 Uhr</p><a href="/k/8">x</a></div>"#
    ));
    post(&app, "/ort/halle/lesen", "").await;
    settled(&app).await;
    let titles: Vec<String> = events(&app).await.into_iter().map(|e| e.1).collect();
    assert_eq!(titles.len(), 4, "{titles:?}");
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let moire = all.iter().find(|e| e.url == known.url).unwrap();
    assert!(!moire.all_day && moire.previous_start.is_none());
}
