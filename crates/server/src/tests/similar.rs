//! Events that are alike (issue 35), with a small embedding model on this machine.

use super::*;
use crate::present::{Person, World};
use crate::similar;
use axum::http::HeaderMap;
use axum::Json;
use happenings_core::EventCandidate;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const THEMES: [&str; 8] = [
    "Synth", "Techno", "Lyrik", "Klima", "Malerei", "Puppen", "Orgel", "Rad",
];

#[derive(Default)]
struct Seen {
    texts: Vec<String>,
    keys: Vec<String>,
    down: bool,
}

/// Knows eight themes, and thinks that all texts have a lot in common, like real ones do.
/// Texts with "Endlos" are too long for it.
async fn small_model(seen: Arc<Mutex<Seen>>) -> String {
    let answer = move |head: HeaderMap, Json(q): Json<Value>| async move {
        let mut seen = seen.lock().unwrap();
        let texts = q["input"].as_array().unwrap().iter();
        let texts: Vec<String> = texts.map(|t| t.as_str().unwrap().into()).collect();
        if seen.down {
            return (StatusCode::BAD_GATEWAY, Json(json!({})));
        }
        if q["model"] != "klein" {
            return (StatusCode::NOT_FOUND, Json(json!({})));
        }
        if texts.iter().any(|t| t.contains("Endlos") || t.len() > 1000) {
            return (StatusCode::BAD_REQUEST, Json(json!({})));
        }
        let vector = |(i, t): (usize, &String)| {
            let mut v = vec![3.0];
            let text = t.replace("Rave", "Techno");
            let theme = |w: &&str| f64::from(u8::from(text.contains(*w)));
            v.extend(THEMES.iter().map(theme));
            let rest = Sha256::digest(t);
            v.extend(rest.iter().take(8).map(|b| f64::from(*b) / 1000.0));
            json!({"index": i, "embedding": v})
        };
        let data: Vec<_> = texts.iter().enumerate().map(vector).collect();
        let key = head.get("authorization").map(|k| k.to_str().unwrap());
        seen.keys.push(key.unwrap_or_default().into());
        seen.texts.extend(texts);
        (StatusCode::OK, Json(json!({"data": data})))
    };
    let router = Router::new().route("/v1/embeddings", axum::routing::post(answer));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    address
}

/// Five evenings of each theme, all in one house and of no kind we know.
async fn house(app: &App) -> i64 {
    let me = started(app).await;
    let venue = happenings_store::Venue {
        id: "haus".into(),
        name: "Haus".into(),
        ..Default::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    for n in 0..5 {
        for theme in THEMES {
            tell(app, &format!("Abend {n}"), &format!("{theme}, Teil {n}"), n).await;
        }
    }
    me
}

async fn tell(app: &App, title: &str, text: &str, day: i64) -> i64 {
    let url = "https://haus.example";
    let c = app.store.add_channel("haus", url, "web", 72).await.unwrap();
    let title = format!("{title} {}", text.split(',').next().unwrap());
    let mut e = EventCandidate::new(title.clone(), Utc::now() + Duration::days(day + 1));
    e.description = Some(text.into());
    app.store.observe(c, "haus", &e).await.unwrap();
    id_of(app, &title).await
}

async fn id_of(app: &App, title: &str) -> i64 {
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    all.iter().find(|e| e.title == title).unwrap().id
}

async fn score(app: &App, title: &str) -> f64 {
    let me = app.store.owner().await.unwrap().unwrap();
    let world = World::load(app, Some(me.id)).await.unwrap();
    let person = Person::load(app, me).await.unwrap();
    let e = world.events.iter().find(|e| e.title == title).unwrap();
    person.score(e, world.place(e))
}

async fn compared(app: &App) -> Result<(), similar::SimilarError> {
    similar::round(app, Utc::now()).await
}

#[tokio::test]
async fn what_is_like_a_yes_hangs_higher() {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let url = small_model(seen.clone()).await;
    let app = app(|c| {
        c.embedding_url = Some(url);
        c.embedding_model = Some("klein".into());
        c.embedding_key = Some("geheim".into());
    })
    .await;
    let me = house(&app).await;
    compared(&app).await.unwrap();
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.texts.len(), 40);
        assert!(seen.texts.contains(&"Abend 0 Synth\nSynth, Teil 0".into()));
        assert!(seen.keys.iter().all(|k| k == "Bearer geheim"));
    }
    let yes = id_of(&app, "Abend 0 Synth").await;
    let no = id_of(&app, "Abend 0 Lyrik").await;
    for (event, answer) in [(yes, Answer::Yes), (no, Answer::No)] {
        app.store.answer(me, event, answer, "web").await.unwrap();
    }
    let other = score(&app, "Abend 3 Klima").await;
    assert_eq!(other, 0.0);
    assert!(score(&app, "Abend 3 Synth").await > 4.0);
    assert!(score(&app, "Abend 3 Lyrik").await < -4.0);
    // An answer says nothing about the event itself.
    assert_eq!(score(&app, "Abend 0 Synth").await, 0.0);

    let like = id_of(&app, "Abend 3 Synth").await;
    let page = open(&app, &format!("/event/{like}")).await.body;
    assert!(page.contains("Ähnlich wie „Abend 0 Synth“, da hast du Ja gesagt."));
    let page = open(&app, "/einstellungen/geschmack").await.body;
    assert!(page.contains("Ähnliche Events"));
    app.store.set_weight(me, "similar", 0.0).await.unwrap();
    assert_eq!(score(&app, "Abend 3 Synth").await, 0.0);

    // Nothing new, nothing asked.
    compared(&app).await.unwrap();
    assert_eq!(seen.lock().unwrap().texts.len(), 40);
}

#[tokio::test]
async fn private_events_stay_here_and_a_long_text_stops_nobody() {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let url = small_model(seen.clone()).await;
    let app = app(|c| {
        c.embedding_url = Some(url);
        c.embedding_model = Some("klein".into());
    })
    .await;
    let me = house(&app).await;
    tell(&app, "Lesung", "Endlos, sehr lang", 2).await;
    let long = format!("Orgel, {}", "viele Pfeifen ".repeat(100));
    let long = tell(&app, "Konzert", &long, 2).await;
    let mut e = EventCandidate::new("Geburtstag bei Lena", Utc::now() + Duration::days(3));
    e.visibility = happenings_core::Visibility::Private;
    let own = app.store.enter(me, "haus", &e).await.unwrap();
    app.store.answer(me, own, Answer::Yes, "web").await.unwrap();

    compared(&app).await.unwrap();
    let read = seen.lock().unwrap().texts.clone();
    assert_eq!(read.len(), 41);
    assert!(!read.iter().any(|t| t.contains("Lena")));
    assert_eq!(app.store.embeddings().await.unwrap().len(), 41);
    assert!(app.similar.alike().text(own).is_none());
    assert!(app.similar.alike().text(long).is_some());
    // The others are compared all the same.
    let synth = id_of(&app, "Abend 1 Synth").await;
    let alike = app.similar.alike();
    let near = alike.around(alike.text(synth).unwrap()).count();
    assert_eq!(near, 5);
}

#[tokio::test]
async fn admins_choose_the_model() {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let url = small_model(seen.clone()).await;
    let app = app(|_| {}).await;
    house(&app).await;
    assert!(open(&app, "/agenten").await.body.contains("bge-m3"));
    let form = |name: &str, key: &str| format!("name={name}&url={url}/embeddings&key={key}");
    let went = post(&app, "/agenten/aehnlich", &form("klein", "geheim")).await;
    let page = open(&app, went.location.split('#').next().unwrap()).await;
    assert!(page.body.contains("das Modell vergleicht richtig"));
    assert!(!page.body.contains("geheim"));
    compared(&app).await.unwrap();
    let page = open(&app, "/agenten").await.body;
    assert!(page.contains("40 Events verglichen."));

    // The key stays with its server, and only there.
    post(&app, "/agenten/aehnlich", &form("klein", "")).await;
    let setup = similar::setup(&app).await.unwrap().unwrap();
    assert_eq!(setup.key.as_deref(), Some("geheim"));
    let elsewhere = "name=klein&url=http://127.0.0.1:9&key=";
    post(&app, "/agenten/aehnlich", elsewhere).await;
    assert!(similar::setup(&app).await.unwrap().unwrap().key.is_none());

    post(&app, "/agenten/aehnlich", &form("anderes", "")).await;
    let page = open(&app, "/agenten?aehnlich=neu").await.body;
    assert!(page.contains("kennt dieses Modell nicht"));
    assert!(compared(&app).await.is_err());

    // Without an address there has to be a language model.
    let nowhere = post(&app, "/agenten/aehnlich", "name=klein").await;
    assert_eq!(nowhere.status, StatusCode::UNPROCESSABLE_ENTITY);

    post(&app, "/agenten/aehnlich", "set=off").await;
    compared(&app).await.unwrap();
    assert!(app.store.embeddings().await.unwrap().is_empty());
}

#[tokio::test]
async fn while_the_model_is_away_the_last_comparison_counts() {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let url = small_model(seen.clone()).await;
    let app = app(|c| {
        c.embedding_url = Some(url);
        c.embedding_model = Some("klein".into());
    })
    .await;
    let me = house(&app).await;
    compared(&app).await.unwrap();
    let yes = id_of(&app, "Abend 0 Rad").await;
    app.store.answer(me, yes, Answer::Yes, "web").await.unwrap();
    seen.lock().unwrap().down = true;
    tell(&app, "Neu", "Rad, ganz neu", 6).await;
    assert!(compared(&app).await.is_err());
    assert!(score(&app, "Abend 2 Rad").await > 4.0);
    assert_eq!(score(&app, "Neu Rad").await, 0.0);
    assert!(open(&app, "/agenten").await.body.contains("Status 502"));

    seen.lock().unwrap().down = false;
    compared(&app).await.unwrap();
    assert!(score(&app, "Neu Rad").await > 4.0);
}

#[tokio::test]
async fn venues_with_a_similar_programme_are_suggested() {
    let url = small_model(Arc::new(Mutex::new(Seen::default()))).await;
    let app = app(|c| {
        c.embedding_url = Some(url);
        c.embedding_model = Some("klein".into());
    })
    .await;
    started(&app).await;
    // Two venues for each theme, under titles that have nothing in common.
    for (n, theme) in THEMES.iter().enumerate() {
        for side in ["a", "b"] {
            let venue = happenings_store::Venue {
                id: format!("{side}-{n}"),
                name: format!("Haus {side}{n}"),
                ..Default::default()
            };
            app.store.save_venue(&venue).await.unwrap();
            let url = "https://haus.example";
            let c = app.store.add_channel(&venue.id, url, "web", 72);
            let c = c.await.unwrap();
            for day in 1..5 {
                let title = format!("Abend {side}{n}{day}");
                let mut e = EventCandidate::new(title, Utc::now() + Duration::days(day));
                e.description = Some(format!("{theme}, zum {day}. Mal"));
                app.store.observe(c, &venue.id, &e).await.unwrap();
            }
        }
    }
    post(&app, "/ort/a-3/folgen", "on=1").await;
    let words = "Das Programm ähnelt dem von Haus a3.";
    assert!(!open(&app, "/orte").await.body.contains(words));
    compared(&app).await.unwrap();
    let page = open(&app, "/orte").await.body;
    assert_eq!(page.matches(words).count(), 1, "{page}");
    let (before, _) = page.split_once(words).unwrap();
    assert!(before
        .rsplit("<article")
        .next()
        .unwrap()
        .contains("/ort/b-3"));
}
