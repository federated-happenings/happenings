//! An index, the module for the Fediverse and another server, all together.

use crate::{inner, outlets, routes, App, Settings, Store};
use axum::body::Body as Http;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::Router;
use chrono::{DateTime, Duration, Utc};
use happenings_core::EventCandidate;
use happenings_network::{Body, Identity, Signed, Venue};
use happenings_output_activitypub::{self as ap, ActivityPub, Key};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

/// Another server with one account, and what arrived there.
struct There {
    base: String,
    key: Key,
    got: Arc<Mutex<Vec<Value>>>,
    /// What it answers from now on: 200, or no account and no inbox any more.
    status: Arc<Mutex<StatusCode>>,
}

async fn there() -> There {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let key = Key::from_pem(&Key::generate().unwrap()).unwrap();
    let ada = format!("{base}/ada");
    let account = json!({
        "id": ada, "type": "Person", "inbox": format!("{ada}/inbox"),
        "endpoints": { "sharedInbox": format!("{base}/inbox") },
        "publicKey": { "id": format!("{ada}#key"), "owner": ada, "publicKeyPem": key.public_pem() },
    });
    let (got, status) = (Arc::default(), Arc::new(Mutex::new(StatusCode::OK)));
    let (inbox, now, here): (Arc<Mutex<Vec<Value>>>, _, _) =
        (Arc::clone(&got), Arc::clone(&status), Arc::clone(&status));
    let router = Router::new()
        .route(
            "/ada",
            get(move || async move { (*here.lock().unwrap(), account.to_string()) }),
        )
        .route(
            "/inbox",
            post(move |body: String| async move {
                let status: StatusCode = *now.lock().unwrap();
                if status.is_success() {
                    inbox
                        .lock()
                        .unwrap()
                        .push(serde_json::from_str(&body).unwrap());
                }
                status
            }),
        );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    There {
        base,
        key,
        got,
        status,
    }
}

impl There {
    fn ada(&self) -> String {
        format!("{}/ada", self.base)
    }

    /// (type, title) of what arrived since last time.
    fn news(&self) -> Vec<(String, String)> {
        let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let all = std::mem::take(&mut *self.got.lock().unwrap());
        all.iter()
            .map(|m| (word(&m["type"]), word(&m["object"]["name"])))
            .collect()
    }

    async fn say(&self, r: &Router, message: Value) -> StatusCode {
        let body = message.to_string();
        let headers = self.key.sign(
            &format!("{}#key", self.ada()),
            "index.example",
            "/ap-inbox",
            Some(body.as_bytes()),
            Utc::now(),
        );
        let mut request = axum::http::Request::post("/ap-inbox");
        for (k, v) in headers.unwrap() {
            request = request.header(k, v);
        }
        let request = request.body(Http::from(body)).unwrap();
        r.clone().oneshot(request).await.unwrap().status()
    }

    fn follow(&self) -> Value {
        json!({ "id": format!("{}#1", self.ada()), "type": "Follow", "actor": self.ada(),
            "object": "https://index.example/ap/hof_12_inoffiziell" })
    }
}

async fn index() -> (App, ActivityPub) {
    let url = "https://index.example".to_owned();
    let tz = chrono_tz::Europe::Berlin;
    let settings = ap::Settings {
        base: url.clone(),
        tz,
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        private: true,
    };
    let fediverse = ActivityPub::in_memory(settings).await.unwrap();
    let settings = Settings {
        name: "Test".into(),
        open: true,
        token: Some("geheim".into()),
        url,
        tz,
        quota: 1000,
        outlets: vec![Arc::new(fediverse.clone())],
        contact: Some("index@example.org".into()),
    };
    let store = Store::in_memory().await.unwrap();
    (inner(store, settings), fediverse)
}

async fn round((app, fediverse): &(App, ActivityPub), now: DateTime<Utc>) {
    outlets::tell(app, fediverse, now).await.unwrap();
    fediverse.deliver(now).await.unwrap();
}

async fn put(app: &App, me: &Identity, records: Vec<Signed>) {
    app.store.admit(&me.key(), "open", 9).await.unwrap();
    let open: Vec<_> = records
        .iter()
        .map(|s| (s.open(&me.key()).unwrap(), s))
        .collect();
    app.store.put(&open).await.unwrap();
}

fn hello(me: &Identity, at: DateTime<Utc>, fediverse: bool) -> Signed {
    let name = "Tal".into();
    let networks = if fediverse {
        vec![ap::NETWORK.into()]
    } else {
        Vec::new()
    };
    me.sign("instance", at, Body::Instance { name, networks })
}

fn hof(me: &Identity, at: DateTime<Utc>) -> Signed {
    let v = Venue {
        name: "Hof 12".into(),
        city: "Wuppertal".into(),
        ..Venue::default()
    };
    me.sign("venue/a", at, Body::Venue(v))
}

fn event(me: &Identity, at: DateTime<Utc>, id: &str, title: &str, days: i64) -> Signed {
    let event = Box::new(EventCandidate::new(
        title,
        Utc::now() + Duration::days(days),
    ));
    let venue = "venue/a".into();
    me.sign(format!("event/{id}"), at, Body::Event { venue, event })
}

async fn read(r: &Router, path: &str, accept: &str) -> (StatusCode, String) {
    let request = axum::http::Request::get(path).header("accept", accept);
    let request = request.body(Http::empty()).unwrap();
    let answer = r.clone().oneshot(request).await.unwrap();
    let status = answer.status();
    let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX).await;
    let text = String::from_utf8_lossy(&bytes.unwrap()).into_owned();
    (status, text)
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

#[tokio::test]
async fn a_follower_hears_what_is_new_changed_and_withdrawn() {
    let (all, ada) = (index().await, there().await);
    let (app, fediverse) = &all;
    let r = routes(app.clone());
    let tal = Identity::from_seed(&"0a".repeat(32)).unwrap();
    let start = Utc::now();
    let ago = |m: i64| start - Duration::minutes(m);
    let first = vec![
        hello(&tal, ago(60), true),
        hof(&tal, ago(60)),
        event(&tal, ago(60), "1", "Chor", 3),
    ];
    put(app, &tal, first).await;
    round(&all, start).await;

    // Found by name, and the page behind a shared link is the event itself.
    let find = "/.well-known/webfinger?resource=acct:hof_12_inoffiziell@index.example";
    let (_, found) = read(&r, find, "*/*").await;
    assert!(
        found.contains(r#""href":"https://index.example/ap/hof_12_inoffiziell""#),
        "{found}"
    );
    let (_, actor) = read(&r, "/ap/hof_12_inoffiziell", ap::MIME).await;
    assert!(actor.contains("inoffiziell") && actor.contains("BEGIN PUBLIC KEY"));
    assert!(read(&r, "/k/hof_12_inoffiziell", "text/html")
        .await
        .1
        .contains("@hof_12_inoffiziell@index.example"));
    let page = format!("/i/{}/e/1", tal.key());
    assert!(read(&r, &page, ap::MIME)
        .await
        .1
        .contains(r#""type":"Event""#));
    assert!(read(&r, &page, "text/html")
        .await
        .1
        .contains("<!doctype html>"));

    // Nobody can follow in somebody else's name.
    let stranger = there().await;
    assert_eq!(
        stranger.say(&r, ada.follow()).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(fediverse.followers("hof_12_inoffiziell").await.unwrap(), 0);

    assert_eq!(ada.say(&r, ada.follow()).await, StatusCode::ACCEPTED);
    round(&all, Utc::now()).await;
    assert_eq!(ada.news(), [pair("Accept", "")]);
    let later = Utc::now() + Duration::minutes(1);
    round(&all, later).await;
    assert_eq!(ada.news(), [pair("Create", "Chor")]);

    put(
        app,
        &tal,
        vec![
            event(&tal, ago(50), "1", "Chor II", 3),
            event(&tal, ago(50), "2", "Lesung", 4),
        ],
    )
    .await;
    round(&all, later).await;
    assert_eq!(
        ada.news(),
        [pair("Update", "Chor II"), pair("Create", "Lesung")]
    );
    // The same once more is no news.
    put(app, &tal, vec![hof(&tal, ago(40))]).await;
    round(&all, later).await;
    assert!(ada.news().is_empty());

    // One that is missing may come back. After a day nobody waits for it.
    put(app, &tal, vec![tal.sign("event/2", ago(30), Body::Gone)]).await;
    round(&all, later).await;
    assert!(ada.news().is_empty());
    round(&all, later + Duration::days(1)).await;
    assert_eq!(ada.news(), [pair("Delete", "")]);
    // Who no longer wants to be there is gone at once.
    put(app, &tal, vec![hello(&tal, ago(20), false)]).await;
    round(&all, later).await;
    assert_eq!(ada.news(), [pair("Delete", "")]);
    assert_eq!(
        read(&r, "/ap/hof_12_inoffiziell", ap::MIME).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(read(&r, find, "*/*").await.0, StatusCode::NOT_FOUND);
    assert_eq!(read(&r, &page, ap::MIME).await.0, StatusCode::NOT_FOUND);
    assert_eq!(read(&r, &page, "text/html").await.0, StatusCode::OK);
}

#[tokio::test]
async fn a_whole_season_does_not_come_at_once() {
    let (all, ada) = (index().await, there().await);
    let (app, _) = &all;
    let r = routes(app.clone());
    let tal = Identity::from_seed(&"0a".repeat(32)).unwrap();
    let (now, at) = (Utc::now(), Utc::now() - Duration::minutes(9));
    let first = vec![
        hello(&tal, at, true),
        hof(&tal, at),
        event(&tal, at, "0", "Chor", 3),
    ];
    put(app, &tal, first).await;
    round(&all, now).await;
    ada.say(&r, ada.follow()).await;
    round(&all, now + Duration::minutes(1)).await;
    ada.news();
    let season = (1..=8)
        .rev()
        .map(|i| event(&tal, at, &i.to_string(), &format!("Abend {i}"), 10 + i))
        .collect();
    put(app, &tal, season).await;
    for _ in 0..2 {
        round(&all, now + Duration::minutes(2)).await;
    }
    let told: Vec<_> = (1..=5)
        .map(|i| pair("Create", &format!("Abend {i}")))
        .collect();
    assert_eq!(ada.news(), told, "soonest first");
    round(&all, now + Duration::hours(25)).await;
    assert_eq!(ada.news().len(), 3);
}

#[tokio::test]
async fn servers_that_are_away_and_accounts_that_are_gone() {
    let (all, ada) = (index().await, there().await);
    let (app, fediverse) = &all;
    let r = routes(app.clone());
    let tal = Identity::from_seed(&"0a".repeat(32)).unwrap();
    let (now, at) = (Utc::now(), Utc::now() - Duration::minutes(9));
    let mut invented = EventCandidate::new("Erfunden", now + Duration::days(2));
    invented.provenance.extractor = "demo".into();
    let invented = Body::Event {
        venue: "venue/a".into(),
        event: Box::new(invented),
    };
    let first = vec![
        hello(&tal, at, true),
        hof(&tal, at),
        event(&tal, at, "1", "Chor", 3),
        tal.sign("event/2", at, invented),
    ];
    put(app, &tal, first).await;
    round(&all, now).await;
    assert_eq!(
        app.store
            .programme(ap::NETWORK, "hof_12_inoffiziell", 9)
            .await
            .unwrap()
            .len(),
        1
    );

    ada.say(&r, ada.follow()).await;
    *ada.status.lock().unwrap() = StatusCode::BAD_GATEWAY;
    let soon = now + Duration::minutes(1);
    round(&all, soon).await;
    *ada.status.lock().unwrap() = StatusCode::OK;
    round(&all, soon).await;
    assert!(ada.news().is_empty(), "not yet");
    round(&all, soon + Duration::minutes(3)).await;
    assert_eq!(ada.news(), [pair("Accept", ""), pair("Create", "Chor")]);

    let farewell = json!({ "id": "x", "type": "Delete", "actor": ada.ada(), "object": ada.ada() });
    ada.say(&r, farewell.clone()).await;
    assert_eq!(
        fediverse.followers("hof_12_inoffiziell").await.unwrap(),
        1,
        "still there"
    );
    *ada.status.lock().unwrap() = StatusCode::GONE;
    ada.say(&r, farewell).await;
    assert_eq!(fediverse.followers("hof_12_inoffiziell").await.unwrap(), 0);

    *ada.status.lock().unwrap() = StatusCode::OK;
    ada.say(&r, ada.follow()).await;
    assert_eq!(fediverse.followers("hof_12_inoffiziell").await.unwrap(), 1);
    let undo = json!({ "id": "y", "type": "Undo", "actor": ada.ada(), "object": ada.follow() });
    assert_eq!(ada.say(&r, undo).await, StatusCode::ACCEPTED);
    assert_eq!(fediverse.followers("hof_12_inoffiziell").await.unwrap(), 0);
}

#[tokio::test]
async fn a_venue_that_does_not_want_it_is_left_alone() {
    let (all, ada) = (index().await, there().await);
    let (app, fediverse) = &all;
    let r = routes(app.clone());
    let tal = Identity::from_seed(&"0a".repeat(32)).unwrap();
    let (now, at) = (Utc::now(), Utc::now() - Duration::minutes(9));
    let reads = |me: &Identity| {
        vec![
            hello(me, at, true),
            hof(me, at),
            event(me, at, "1", "Chor", 3),
        ]
    };
    put(app, &tal, reads(&tal)).await;
    round(&all, now).await;
    ada.say(&r, ada.follow()).await;
    round(&all, now + Duration::minutes(1)).await;
    ada.news();

    let path = "/k/hof_12_inoffiziell";
    let (_, page) = read(&r, path, "text/html").await;
    assert!(page.contains("mailto:index@example.org") && !page.contains("Abschalten"));
    let press = |cookie: String, body: &'static str| {
        let request = axum::http::Request::post(path)
            .header("cookie", cookie)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Http::from(body))
            .unwrap();
        let r = r.clone();
        async move { r.oneshot(request).await.unwrap().status() }
    };
    let operator = format!("index={}", crate::pass("geheim"));
    let no = press("index=x".into(), "closed=true").await;
    assert_eq!(no, StatusCode::FORBIDDEN);
    press(operator.clone(), "closed=true").await;
    round(&all, now + Duration::minutes(2)).await;
    let got = std::mem::take(&mut *ada.got.lock().unwrap());
    assert_eq!(got.len(), 2, "first the event, then the account");
    assert_eq!(got[0]["object"]["type"], "Tombstone");
    assert_eq!(
        got[1]["object"],
        "https://index.example/ap/hof_12_inoffiziell"
    );
    let followers = fediverse.followers("hof_12_inoffiziell").await.unwrap();
    assert_eq!(followers, 0);
    let actor = read(&r, "/ap/hof_12_inoffiziell", ap::MIME).await;
    assert_eq!(actor.0, StatusCode::NOT_FOUND);
    let (status, page) = read(&r, path, "text/html").await;
    assert!(status == StatusCode::GONE && page.contains("abgeschaltet"));

    // Another instance that reads the same place does not bring it back.
    let berg = Identity::from_seed(&"0b".repeat(32)).unwrap();
    put(app, &berg, reads(&berg)).await;
    round(&all, now + Duration::minutes(3)).await;
    let second = "/ap/hof_12_inoffiziell_2";
    assert_eq!(read(&r, second, ap::MIME).await.0, StatusCode::NOT_FOUND);
    assert!(ada.news().is_empty());

    press(operator, "").await;
    round(&all, now + Duration::minutes(4)).await;
    assert_eq!(read(&r, second, ap::MIME).await.0, StatusCode::OK);
    let (_, outbox) = read(&r, "/ap/hof_12_inoffiziell/outbox", ap::MIME).await;
    assert!(outbox.contains("Chor"), "{outbox}");
}
