//! Whom people listen to (issues 28 and 29), with a small ListenBrainz and Last.fm on this machine.

use super::*;
use crate::listens;
use axum::extract::{Path, Query};
use axum::routing::get;
use happenings_core::EventCandidate;
use std::collections::HashMap;

const ADA: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";

/// Knows "lena" by the year, "neu" only over all time, and "leer" not yet.
async fn small_listenbrainz() -> String {
    let answer = |Path(name): Path<String>, Query(q): Query<HashMap<String, String>>| async move {
        let year = q["range"] == "year";
        let top = serde_json::json!({"payload": {"artists": [
            {"artist_name": "Ada Umspann", "artist_mbid": ADA, "listen_count": 90},
            {"artist_name": "Rasterfeld", "artist_mbid": null, "listen_count": 20},
        ]}});
        match (name.as_str(), year) {
            ("lena", true) | ("neu", false) => (StatusCode::OK, top.to_string()),
            ("neu", true) | ("leer", _) => (StatusCode::NO_CONTENT, String::new()),
            ("kaputt", _) => (StatusCode::BAD_GATEWAY, String::new()),
            _ => (StatusCode::NOT_FOUND, r#"{"code":404}"#.into()),
        }
    };
    let router = axum::Router::new().route("/1/stats/user/{name}/artists", get(answer));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    address
}

async fn club(app: &App) -> i64 {
    let me = started(app).await;
    let venue = happenings_store::Venue {
        id: "club".into(),
        name: "Club".into(),
        ..Default::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let url = "https://club.example";
    let c = app.store.add_channel("club", url, "web", 72).await.unwrap();
    for (i, name) in ["ADA UMSPANN", "Rasterfeld", "Lotte Fluss"]
        .iter()
        .enumerate()
    {
        let start = Utc::now() + Duration::days(i as i64 + 1);
        let mut e = EventCandidate::new(format!("Nacht {i}"), start);
        e.performers = vec![name.to_string()];
        app.store.observe(c, "club", &e).await.unwrap();
    }
    me
}

async fn connect(app: &App, account: &str) -> String {
    connect_to(app, "listenbrainz", account).await
}

async fn connect_to(app: &App, service: &str, account: &str) -> String {
    let form = format!("service={service}&account={account}");
    post(app, "/einstellungen/geschmack/hoeren", &form).await;
    open(app, "/einstellungen/geschmack").await.body
}

#[tokio::test]
async fn whom_somebody_hears_hangs_higher() {
    let api = small_listenbrainz().await;
    let app = app(|c| c.listenbrainz_url = Some(api)).await;
    let me = club(&app).await;
    let page = connect(&app, "+lena+").await;
    assert!(page.contains("Ada Umspann, Rasterfeld") && page.contains(r#"value="lena""#));
    assert!(open(&app, "/event/1")
        .await
        .body
        .contains("Du hörst viel ADA UMSPANN."));
    assert!(open(&app, "/event/2")
        .await
        .body
        .contains("Du hörst viel Rasterfeld."));
    assert!(!open(&app, "/event/3")
        .await
        .body
        .contains("Du hörst viel Lotte Fluss."));

    // Our Ada turns out to be somebody else of the same name.
    let ada = app.store.event(1).await.unwrap().unwrap().artists[0].id;
    let somebody = |mbid: &str| happenings_store::Match {
        artist_id: ada,
        state: "done".into(),
        mbid: Some(mbid.into()),
        ..Default::default()
    };
    app.store.save_match(&somebody(OTHER)).await.unwrap();
    assert!(!open(&app, "/event/1")
        .await
        .body
        .contains("Du hörst viel ADA UMSPANN."));
    app.store.save_match(&somebody(ADA)).await.unwrap();
    assert!(open(&app, "/event/1")
        .await
        .body
        .contains("Du hörst viel ADA UMSPANN."));
    // A heart says it already, and louder.
    let follow = app
        .store
        .set_follow(me, "artist", &ada.to_string(), true)
        .await;
    follow.unwrap();
    assert!(!open(&app, "/event/1")
        .await
        .body
        .contains("Du hörst viel ADA UMSPANN."));

    let page = connect(&app, "").await;
    assert!(page.contains("Verbinden") && !page.contains("Rasterfeld"));
    assert!(!open(&app, "/event/2")
        .await
        .body
        .contains("Du hörst viel Rasterfeld."));
}

#[tokio::test]
async fn it_says_what_went_wrong_and_keeps_what_it_knew() {
    let api = small_listenbrainz().await;
    let app = app(|c| c.listenbrainz_url = Some(api)).await;
    let me = club(&app).await;
    assert!(connect(&app, "wer")
        .await
        .contains("„wer“ kennt ListenBrainz nicht."));
    assert!(connect(&app, "leer")
        .await
        .contains("noch keine Auswertung"));
    assert!(connect(&app, "..%2F..%2Flena")
        .await
        .contains("kennt ListenBrainz nicht."));
    assert!(connect(&app, "neu").await.contains("Rasterfeld"));

    let now = Utc::now();
    assert!(app.store.due_taste_sources(now).await.unwrap().is_empty());
    let week = now + Duration::days(8);
    assert_eq!(app.store.due_taste_sources(week).await.unwrap().len(), 1);
    let source = app
        .store
        .taste_source(me, listens::Service::ListenBrainz.id())
        .await;
    let source = source.unwrap().unwrap();
    let failed = app.store.save_taste(&source, Err("weg"), week).await;
    failed.unwrap();
    assert_eq!(app.store.heard(me).await.unwrap().len(), 2);
    assert!(connect(&app, "kaputt")
        .await
        .contains("antwortet gerade nicht"));
}

/// Wants a key and knows "lena".
async fn small_last_fm() -> String {
    let answer = |Query(q): Query<HashMap<String, String>>| async move {
        assert_eq!(q["method"], "user.gettopartists");
        let error = |n: i64| serde_json::json!({"error": n, "message": "x"});
        let (status, body) = match (q["api_key"].as_str(), q["user"].as_str()) {
            ("abc123", "lena") => {
                let top = serde_json::json!({"topartists": {
                    "artist": [{"name": "Lotte Fluss", "mbid": "", "playcount": "7"}],
                    "@attr": {"user": "Lena"}}});
                (StatusCode::OK, top)
            }
            ("abc123", _) => (StatusCode::NOT_FOUND, error(6)),
            _ => (StatusCode::FORBIDDEN, error(10)),
        };
        (status, body.to_string())
    };
    let router = axum::Router::new().route("/2.0/", get(answer));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/2.0/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    address
}

#[tokio::test]
async fn last_fm_needs_a_key_and_adds_to_the_other() {
    let (brainz, fm) = (small_listenbrainz().await, small_last_fm().await);
    let app = app(|c| (c.listenbrainz_url, c.lastfm_url) = (Some(brainz), Some(fm))).await;
    club(&app).await;
    let page = connect(&app, "lena").await;
    assert!(!page.contains("Dein Name bei Last.fm"), "nobody has a key");

    post(&app, "/betreiben/lastfm", "key=falsch").await;
    let page = connect_to(&app, "lastfm", "lena").await;
    assert!(page.contains("lehnt den Schlüssel dieser Instanz ab"));
    post(&app, "/betreiben/lastfm", "key=+abc123+").await;
    let operate = open(&app, "/betreiben").await.body;
    assert!(operate.contains("Ist eingetragen") && !operate.contains("abc123"));
    let page = connect_to(&app, "lastfm", "wer").await;
    assert!(page.contains("„wer“ kennt Last.fm nicht."));
    let page = connect_to(&app, "lastfm", "lena").await;
    assert!(page.contains("Lotte Fluss") && page.contains("Ada Umspann, Rasterfeld"));
    for (event, name) in [(1, "ADA UMSPANN"), (3, "Lotte Fluss")] {
        let page = open(&app, &format!("/event/{event}")).await.body;
        assert!(page.contains(&format!("Du hörst viel {name}.")), "{name}");
    }

    // Without the key nobody is asked, but people can still leave.
    post(&app, "/betreiben/lastfm", "").await;
    assert!(connect(&app, "lena")
        .await
        .contains("Dein Name bei Last.fm"));
    let page = connect_to(&app, "lastfm", "").await;
    assert!(!page.contains("Dein Name bei Last.fm") && !page.contains("Lotte Fluss"));
}
