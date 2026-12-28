//! Plugins that have the language model asked (ADR 0047).

use super::*;
use crate::plugins::{ask_next, round};
use happenings_core::EventCandidate;
use serde_json::{json, Value};

const MODEL: &str = "[model]\nquestion='Welche Ziele hat dieses Event?'\n\
                     answer='{\"type\":\"object\"}'\n";

/// Asks until the input has an answer in it, then says its note.
fn curious() -> Vec<u8> {
    let number = |s: &[u8]| i64::from_le_bytes(s.try_into().unwrap());
    let (word, a, b) = (
        number(b"\"answer\""),
        number(b"{\"ask\":t"),
        number(b"rue}    "),
    );
    let run = format!(
        "(local $i i32)
         (block $no (loop $on
           (br_if $no (i32.ge_u (local.get $i) (local.get 1)))
           (if (i64.eq (i64.load (i32.add (local.get 0) (local.get $i))) (i64.const {word}))
             (then (return NOTE)))
           (local.set $i (i32.add (local.get $i) (i32.const 1)))
           (br $on)))
         (i64.store (i32.const 1024) (i64.const {a}))
         (i64.store (i32.const 1032) (i64.const {b}))
         (i64.const {})",
        (1024u64 << 32) | 16
    );
    a_plugin_with("ziele", "1.0.0", &run, &MODEL.replace('"', "\\22"))
}

/// A model that says what is in the box, and writes down what it was asked.
async fn model(says: Arc<Mutex<&'static str>>) -> (String, Arc<Mutex<Vec<Value>>>) {
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = asked.clone();
    let answer = move |axum::Json(q): axum::Json<Value>| async move {
        log.lock().unwrap().push(q);
        let content = *says.lock().unwrap();
        axum::Json(json!({"choices": [{"message": {"content": content}}]}))
    };
    let site = Router::new().route("/v1/chat/completions", axum::routing::post(answer));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address, asked)
}

async fn two_events(app: &App) {
    started(app).await;
    let venue = happenings_store::Venue {
        id: "hof".into(),
        name: "Geheimer Hof".into(),
        ..Default::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let url = "https://hof.example";
    let c = app.store.add_channel("hof", url, "web", 72).await.unwrap();
    for (i, title) in ["Reparaturcafe", "Lesekreis"].iter().enumerate() {
        let e = EventCandidate::new(*title, Utc::now() + Duration::days(i as i64 + 1));
        app.store.observe(c, "hof", &e).await.unwrap();
    }
    let module = curious();
    let saved = app.store.save_plugin("ziele", "1.0.0", &module, "d", false);
    saved.await.unwrap();
    round(app).await.unwrap();
}

async fn notes(app: &App) -> usize {
    app.store.all_notes(Utc::now()).await.unwrap().len()
}

#[tokio::test]
async fn the_app_asks_for_the_plugin_and_only_once() {
    let says = Arc::new(Mutex::new("{\"ziele\":[12]}"));
    let (url, asked) = model(says).await;
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(url), Some("test".into()))).await;
    two_events(&app).await;
    let page = open(&app, "/plugins").await.body;
    assert!(page.contains("2 Fragen warten") && page.contains("Welche Ziele hat dieses Event?"));
    assert_eq!((notes(&app).await, asked.lock().unwrap().len()), (0, 0));

    ask_next(&app).await.unwrap();
    // A round in between forgets nothing and doubles nothing.
    round(&app).await.unwrap();
    for _ in 0..3 {
        ask_next(&app).await.unwrap();
    }
    round(&app).await.unwrap();
    ask_next(&app).await.unwrap();
    assert_eq!(notes(&app).await, 2);
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    let text = |i: usize, m: usize| asked[i]["messages"][m]["content"].as_str().unwrap();
    // The soonest first, and nothing but what the plugin may read.
    assert!(text(0, 0).starts_with("Welche Ziele hat dieses Event?"));
    assert_eq!(text(0, 1), r#"{"title":"Reparaturcafe"}"#);
    assert_eq!(text(1, 1), r#"{"title":"Lesekreis"}"#);

    let page = open(&app, "/event/1").await.body;
    assert!(page.contains("Test ziele"));
    let usage = open(&app, "/agenten").await.body;
    assert!(usage.contains("<b>Test ziele</b>") && usage.contains("Fragen zu Events 2"));
}

#[tokio::test]
async fn nonsense_is_asked_again_a_few_times_and_then_left_alone() {
    let says = Arc::new(Mutex::new("Weiß nicht"));
    let (url, asked) = model(says).await;
    let app = app(|c| (c.llm_url, c.llm_model) = (Some(url), Some("test".into()))).await;
    two_events(&app).await;
    for _ in 0..10 {
        ask_next(&app).await.unwrap();
        round(&app).await.unwrap();
    }
    assert_eq!((notes(&app).await, asked.lock().unwrap().len()), (0, 6));
    let p = app.store.plugins().await.unwrap().remove(0);
    assert!(p.enabled && p.last_error.unwrap().contains("Sprachmodell"));
}

#[tokio::test]
async fn without_a_model_nothing_is_asked_until_there_is_one() {
    let bare = app(|_| {}).await;
    two_events(&bare).await;
    ask_next(&bare).await.unwrap();
    assert_eq!(notes(&bare).await, 0);
    let page = open(&bare, "/plugins").await.body;
    assert!(page.contains("keins eingetragen") && !page.contains("warten"));

    let (url, _) = model(Arc::new(Mutex::new("{}"))).await;
    post(
        &bare,
        "/agenten/modell",
        &format!("url={url}&name=test&limit=2&week="),
    )
    .await;
    round(&bare).await.unwrap();
    for _ in 0..4 {
        ask_next(&bare).await.unwrap();
    }
    // Plugins get half of the questions.
    assert_eq!(notes(&bare).await, 1);
}
