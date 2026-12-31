//! Nothing is on, or we cannot read it (ADR 0073).

use super::*;
use axum::response::IntoResponse;
use happenings_store::{Channel, Role, RunResult};
use std::collections::HashMap;

type Shared<T> = Arc<Mutex<T>>;

struct Site {
    url: String,
    /// Path and page. The model answers what stands behind "ANSWER" in a page we never show it.
    pages: Shared<HashMap<&'static str, (String, String)>>,
    asked: Shared<usize>,
}

impl Site {
    fn put(&self, path: &'static str, page: &str, answer: serde_json::Value) {
        let page = format!("<title>{path}</title><p>Ein Haus für Kunst und Musik mitten in der Stadt, seit 1994 von vielen getragen.</p>{page}");
        let mut pages = self.pages.lock().unwrap();
        pages.insert(path, (page, answer.to_string()));
    }

    fn asked(&self) -> usize {
        *self.asked.lock().unwrap()
    }
}

async fn site() -> Site {
    let pages: Shared<HashMap<&'static str, (String, String)>> = Default::default();
    let asked: Shared<usize> = Default::default();
    let (show, tell, count) = (pages.clone(), pages.clone(), asked.clone());
    let router = Router::new()
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |body: String| async move {
                *count.lock().unwrap() += 1;
                let pages = tell.lock().unwrap();
                let of = |path: &str| body.contains(&format!("{path}\\n\\n<page>"));
                let answer = pages.iter().find(|(path, _)| of(path)).map(|p| &p.1 .1);
                let none = r#"{"events":[],"open":[],"quiet":null}"#.to_owned();
                let content = answer.unwrap_or(&none);
                axum::Json(serde_json::json!({"choices":[{"message":{"content":content}}]}))
            }),
        )
        .fallback(get(move |uri: axum::http::Uri| async move {
            let pages = show.lock().unwrap();
            match pages.get(uri.path()) {
                Some((page, _)) => Html(page.clone()).into_response(),
                None => StatusCode::NOT_FOUND.into_response(),
            }
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });
    Site { url, pages, asked }
}

async fn house(site: &Site) -> App {
    let model = format!("{}/v1", site.url);
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(model), Some("test-8b".into()))).await;
    started(&app).await;
    app
}

async fn channel(app: &App) -> Channel {
    app.store.channels().await.unwrap().remove(0)
}

async fn again(app: &App) {
    let _ = schedule::run(app, &channel(app).await).await.unwrap();
}

fn day(ahead: i64) -> chrono::NaiveDate {
    (Utc::now() + Duration::days(ahead)).date_naive()
}

fn evening(title: &str, ahead: i64) -> serde_json::Value {
    serde_json::json!({"title": title, "start": format!("{}T20:00", day(ahead))})
}

#[tokio::test]
async fn a_break_is_no_error_until_it_is_over() {
    let site = site().await;
    let back = day(40);
    site.put(
        "/",
        "<a href=/aktuell>Diese Woche</a>",
        serde_json::json!({"events": [], "open": [0], "quiet": null}),
    );
    let text = format!(
        "<p>Danke! Wir sind jetzt im Winterschlaf,</p><p>am {} geht es wieder los.</p>",
        back.format("%d.%m.%Y")
    );
    let quiet =
        serde_json::json!({"quote": "Wir sind jetzt im Winterschlaf", "date": back.to_string()});
    let answer = serde_json::json!({"events": [], "open": [], "quiet": quiet});
    site.put("/aktuell", &text, answer);
    let app = house(&site).await;
    add(&app, &format!("url={}/&name=Heide", site.url)).await;

    let c = channel(&app).await;
    assert_eq!((c.last_error.clone(), site.asked()), (None, 2));
    let silence = c.silence().unwrap();
    assert_eq!(silence.date, Some(back));
    let page = open(&app, "/ort/heide").await.body;
    assert!(page.contains("Pause bis ") && page.contains("„Wir sind jetzt im Winterschlaf“"));
    assert!(!page.contains("Oft hilft"), "{page}");
    let links = open(&app, "/links").await.body;
    assert!(links.contains("Pause bis ") && !links.contains("Klemmt"));
    assert!(!open(&app, "/").await.body.contains("nicht lesen"));

    // The same words: nobody is asked, and it stays known.
    again(&app).await;
    assert_eq!(site.asked(), 2);
    assert!(channel(&app).await.silence().is_some());

    // The day has come, says what we kept. The page still sleeps, so the model is asked.
    let over = happenings_core::quiet::Quiet {
        date: Some(day(0)),
        ..silence
    };
    app.store.fell_quiet(c.id, &over).await.unwrap();
    again(&app).await;
    assert!(site.asked() > 2);

    // It says nothing any more: now it is for a person or an agent.
    let none = serde_json::json!({"events": [], "open": [], "quiet": null});
    site.put("/aktuell", "<p>Bald mehr.</p>", none);
    again(&app).await;
    let c = channel(&app).await;
    assert!(c.last_error.is_some() && c.quiet.is_none() && c.pages.is_none());
}

#[tokio::test]
async fn old_dates_count_only_without_a_hidden_programme() {
    let site = site().await;
    let old = day(-80);
    let line = format!("Rundgang am {}", old.format("%d.%m.%Y"));
    let answer = serde_json::json!({"events": [], "open": [],
        "quiet": {"quote": line, "date": old.to_string()}});
    site.put("/", &format!("<p>{line}</p>"), answer.clone());
    let app = house(&site).await;
    add(&app, &format!("url={}/&name=Kunstverein", site.url)).await;
    assert_eq!(channel(&app).await.last_error, None);
    let page = open(&app, "/ort/kunstverein").await.body;
    assert!(page.contains("Gerade nichts angekündigt, zuletzt am "));

    // There is a programme, and we see nothing on it.
    site.put(
        "/",
        &format!("<p>{line}</p><a href=/spielplan>Spielplan</a>"),
        answer,
    );
    again(&app).await;
    let c = channel(&app).await;
    assert!(c.last_error.is_some() && c.quiet.is_none(), "{c:?}");
}

#[tokio::test]
async fn a_programme_does_not_vanish_without_a_word() {
    let site = site().await;
    let date = |ahead| day(ahead).format("%d.%m.%Y").to_string();
    let lines = format!(
        "<p>{} 20 Uhr Lotte Fluss</p><p>{} 20 Uhr Tiefdruck</p>",
        date(9),
        date(12)
    );
    let events = [evening("Lotte Fluss", 9), evening("Tiefdruck", 12)];
    site.put(
        "/",
        &lines,
        serde_json::json!({"events": events, "open": []}),
    );
    let app = house(&site).await;
    add(&app, &format!("url={}/&name=Keller", site.url)).await;
    assert_eq!(app.store.upcoming(Utc::now()).await.unwrap().len(), 2);

    let none = serde_json::json!({"events": [], "open": [], "quiet": null});
    site.put("/", "<p>Neue Website!</p>", none);
    again(&app).await;
    let c = channel(&app).await;
    assert!(c
        .last_error
        .as_deref()
        .unwrap()
        .contains("vorher waren es 2 kommende"));
    // What we know stays, and we do not hurry.
    assert_eq!(app.store.upcoming(Utc::now()).await.unwrap().len(), 2);
    let due = app.store.due_channels(Utc::now() + Duration::hours(7));
    assert!(due.await.unwrap().is_empty());
    again(&app).await;
    assert_eq!(channel(&app).await.gone, 2, "still nothing there");

    // A reason is enough.
    let quiet = serde_json::json!({"quote": "Umbau bis zum Sommer", "date": null});
    let answer = serde_json::json!({"events": [], "open": [], "quiet": quiet});
    site.put("/", "<p>Umbau bis zum Sommer</p>", answer);
    again(&app).await;
    let c = channel(&app).await;
    assert_eq!((c.last_error.clone(), c.gone), (None, 0));
    assert!(c.quiet.is_some());
}

#[tokio::test]
async fn only_admins_see_it_on_the_wall_and_in_one_line() {
    let app = app(|c| c.admin_token = Some("richtig".into())).await;
    let mut admin = Browser::new(&app);
    admin.post("/login", "token=richtig").await;
    admin.post("/start", "section=kalender").await;
    let made = app.store.create_profile("Kim", false).await.unwrap();
    app.store.set_role(made.id, Role::Curator).await.unwrap();
    let mut kim = Browser::new(&app);
    kim.open(&format!("/p/{}", made.secret)).await;
    kim.post("/start", "section=kalender").await;
    let mut ids = Vec::new();
    for name in ["Eins", "Zwei", "Drei"] {
        let venue = happenings_store::Venue {
            id: name.to_lowercase(),
            name: name.into(),
            ..Default::default()
        };
        app.store.save_venue(&venue).await.unwrap();
        let url = format!("https://{name}.example/");
        let id = app.store.add_channel(&venue.id, &url, "web", 72).await;
        ids.push(id.unwrap());
    }
    let fail = |id: i64, why: &'static str| {
        let app = app.clone();
        async move {
            let failed = RunResult::Failed(why.into());
            app.store.finish_run(id, &failed).await.unwrap();
        }
    };
    fail(ids[0], "Die Seite antwortet nicht (Status 404)").await;
    fail(ids[1], "Das Sprachmodell hilft gerade nicht (weg)").await;
    let wall = admin.open("/").await.body;
    assert!(wall.contains("Eins lässt sich gerade nicht lesen") && !wall.contains("Zwei lässt"));
    fail(ids[2], "Die Seite antwortet nicht (Status 404)").await;
    let wall = admin.open("/").await.body;
    assert!(
        wall.contains("2 Orte lassen sich gerade nicht lesen"),
        "{wall}"
    );
    assert!(!wall.contains("Eins lässt"));
    let theirs = kim.open("/").await.body;
    assert!(theirs.contains("</main>") && !theirs.contains("gerade nicht lesen"));
    assert!(kim.open("/links").await.body.contains("Klemmt"));
}
