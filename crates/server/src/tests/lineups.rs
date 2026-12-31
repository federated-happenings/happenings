//! Who plays, as the event's own page says (ADR 0070).

use super::*;
use happenings_core::{EventCandidate, SchemaType};

/// A club whose programme names no artists, and a model that reads the page of the night.
async fn club(names: Arc<Mutex<Vec<&'static str>>>) -> (App, String, Arc<Mutex<u32>>) {
    let asked = Arc::new(Mutex::new(0));
    let count = asked.clone();
    let site = Router::new()
        .route("/nacht", get(|| async {
            Html("<h1>Kellernacht</h1><p>Kellernacht auf zwei Floors.</p><h2>Keller</h2><p>Ada Umspann, Trafo Süd</p><h2>Dach</h2><p>Kabelbrand, DJ Nordbahn und viele, viele andere</p>")
        }))
        .route(
            "/v1/chat/completions",
            axum::routing::post(move || async move {
                *count.lock().unwrap() += 1;
                let names = names.lock().unwrap().clone();
                if names.is_empty() {
                    return Err(StatusCode::BAD_GATEWAY);
                }
                let content = serde_json::json!({"description": null, "genres": ["Floors"], "artists": names, "sales": []});
                Ok(axum::Json(serde_json::json!({"choices": [{"message": {"content": content.to_string()}}]})))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(format!("{at}/v1")), Some("test-8b".into()));
    })
    .await;
    started(&app).await;
    let v = happenings_store::Venue {
        id: "keller".into(),
        name: "Keller".into(),
        ..Default::default()
    };
    app.store.save_venue(&v).await.unwrap();
    let c = app.store.add_channel("keller", &at, "web", 72).await;
    let night = EventCandidate {
        schema_type: SchemaType::MusicEvent,
        performers: vec!["Trafo Süd & Band".into()],
        url: Some(format!("{at}/nacht")),
        ..EventCandidate::new("Kellernacht", Utc::now() + Duration::days(3))
    };
    app.store
        .observe(c.unwrap(), "keller", &night)
        .await
        .unwrap();
    (app, at, asked)
}

async fn playing(app: &App) -> Vec<String> {
    let e = app.store.event(1).await.unwrap().unwrap();
    e.artists.into_iter().map(|a| a.name).collect()
}

#[tokio::test]
async fn a_club_night_gets_its_names_and_can_be_read_again() {
    let names = Arc::new(Mutex::new(vec!["Ada Umspann", "Trafo Süd", "Madonna"]));
    let (app, _, asked) = club(names.clone()).await;
    let page = open(&app, "/event/1").await.body;
    assert!(page.contains("noch nicht gelesen") && page.contains("Wird gelesen"));

    crate::research::next(&app).await.unwrap();
    // Nobody who is not printed there, and nobody twice.
    assert_eq!(playing(&app).await, ["Trafo Süd & Band", "Ada Umspann"]);
    let page = open(&app, "/event/1").await.body;
    assert!(page.contains("Eventseite, Sprachmodell (test-8b), 2 Namen"));
    assert!(page.contains("gelesen gerade eben") && page.contains("Neu lesen"));
    assert!(page.contains(r#"/nacht" target="_blank" rel="noopener"#));

    // The page is the same, but somebody asked. What is known stays if it goes wrong.
    names.lock().unwrap().clear();
    let to = post(&app, "/event/1/lesen", "").await.location;
    assert_eq!(to, "/event/1#quelle");
    assert!(open(&app, "/event/1").await.body.contains("Wird gelesen"));
    crate::research::next(&app).await.unwrap();
    assert!(*asked.lock().unwrap() > 1);
    let r = app.store.research(1).await.unwrap().unwrap();
    assert!(r.state == "done" && !r.note.is_empty() && r.genres == "Floors");

    names.lock().unwrap().extend(["Kabelbrand", "Ada Umspann"]);
    post(&app, "/event/1/lesen", "").await;
    crate::research::next(&app).await.unwrap();
    let all = playing(&app).await;
    assert_eq!(all, ["Trafo Süd & Band", "Ada Umspann", "Kabelbrand"]);
    let r = app.store.research(1).await.unwrap().unwrap();
    assert!(!r.again && r.note.is_empty());
}

#[tokio::test]
async fn an_outage_does_not_forget_who_asked() {
    let names = Arc::new(Mutex::new(vec!["Ada Umspann"]));
    let (app, ..) = club(names.clone()).await;
    crate::research::next(&app).await.unwrap();
    names.lock().unwrap().clear();
    // The second failure in a row is the model's, not the event's.
    for _ in 0..2 {
        post(&app, "/event/1/lesen", "").await;
        crate::research::next(&app).await.unwrap();
    }
    let r = app.store.research(1).await.unwrap().unwrap();
    assert!(r.again && r.state == "done" && r.next_at > Utc::now());
}

/// A club with floors whose pages a recipe knows, and no model. The hours come later.
async fn floors() -> (App, i64, Arc<Mutex<bool>>) {
    let timed = Arc::new(Mutex::new(false));
    let now = timed.clone();
    let start = night();
    let page = move || async move {
        let at = |h: i64| match *now.lock().unwrap() {
            true => format!(
                r#" data-at="{}""#,
                (start + Duration::hours(h)).to_rfc3339()
            ),
            false => String::new(),
        };
        let set = |h, name: &str| format!("<li{}><b>{name}</b></li>", at(h));
        Html(format!(
            "<h1>Kellernacht</h1><p>Eine lange Nacht im ganzen Haus, bis alle nach Hause wollen, und noch etwas länger.</p>
             <section><h2>Keller</h2>{}{}</section><section><h2>Dach</h2>{}{}</section>",
            set(3, "Trafo Süd <i>live</i>"),
            set(0, "Ada Umspann"),
            set(1, "Kabelbrand"),
            // Another evening on the same page.
            set(24 * 9, "DJ Nordbahn"),
        ))
    };
    let site = Router::new().route("/nacht/1", get(page));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let mut app = app(|_| {}).await;
    let recipe = format!(
        r#"
        [recipe]
        id = "keller"
        version = "1"
        source_url = "{at}/programm"
        strategy = "jsonld"
        saved = "2026-12-31"
        [lineup]
        pages = "/nacht/"
        group = "section"
        stage = "h2"
        item = "li"
        name = "b"
        label = "i"
        start = "li@data-at""#
    );
    let recipe = happenings_extract_recipe::Recipe::parse(&recipe).unwrap();
    Arc::get_mut(&mut app.0).unwrap().reader.recipes = vec![recipe];
    let me = started(&app).await;
    let v = happenings_store::Venue {
        id: "keller".into(),
        name: "Keller".into(),
        address: "Hofstraße 1".into(),
        ..Default::default()
    };
    app.store.save_venue(&v).await.unwrap();
    let c = app.store.add_channel("keller", &at, "web", 72).await;
    let night = EventCandidate {
        schema_type: SchemaType::DanceEvent,
        performers: vec!["Resi Dent".into()],
        url: Some(format!("{at}/nacht/1")),
        ..EventCandidate::new("Kellernacht", start)
    };
    let c = c.unwrap();
    app.store.observe(c, "keller", &night).await.unwrap();
    (app, me, timed)
}

/// On the hour, four days from now.
fn night() -> chrono::DateTime<Utc> {
    use chrono::{DurationRound, TimeDelta};
    let later = Utc::now() + Duration::days(4);
    later.duration_trunc(TimeDelta::hours(1)).unwrap()
}

#[tokio::test]
async fn a_line_up_has_floors_and_later_hours() {
    let (app, _, timed) = floors().await;
    crate::research::next(&app).await.unwrap();
    let all = [
        "Resi Dent",
        "Trafo Süd",
        "Ada Umspann",
        "Kabelbrand",
        "DJ Nordbahn",
    ];
    assert_eq!(playing(&app).await, all);
    let page = open(&app, "/event/1").await.body;
    assert!(page.contains("Keller<small>2 Sets</small>") && page.contains("data-untimed"));
    assert!(page.contains("Außerdem") && page.contains("Resi Dent"));

    // Three days before it is read again, and so on until six hours before.
    let r = app.store.research(1).await.unwrap().unwrap();
    assert!(r.late && r.next_at == night() - Duration::hours(72));
    *timed.lock().unwrap() = true;
    post(&app, "/event/1/lesen", "").await;
    crate::research::next(&app).await.unwrap();
    let page = open(&app, "/event/1").await.body;
    let first = crate::labels::time(night(), app.config.tz);
    assert!(page.contains("2 Sets, ab ") && page.contains(&format!("<time>{first}</time>")));
    let at = |name: &str| page.find(&format!(">{name}</a>")).unwrap();
    assert!(at("Ada Umspann") < at("Trafo Süd"), "sorted by hour");
    assert!(page.contains("<small>live</small>") && page.contains("mit Uhrzeiten"));
    let slots = app.store.research(1).await.unwrap().unwrap();
    let slots = slots.details().slots;
    assert_eq!(slots.iter().filter(|s| s.start.is_some()).count(), 3);

    // The page goes on printing names that a person corrected or removed.
    let of = |name: &'static str| app.store.artist_named(name);
    let (trafo, ada) = (
        of("Trafo Süd").await.unwrap(),
        of("Ada Umspann").await.unwrap(),
    );
    app.store.rename_artist(trafo, "Süd").await.unwrap();
    app.store.remove_artist(ada).await.unwrap();
    let page = open(&app, "/event/1").await.body;
    assert!(page.contains(">Süd</a>") && !page.contains("Trafo Süd"));
    assert!(!page.contains("Ada Umspann"));
}

#[tokio::test]
async fn a_floor_gets_a_page_only_by_hand() {
    let (app, me, _) = floors().await;
    crate::research::next(&app).await.unwrap();
    let page = open(&app, "/ort/keller").await.body;
    // The venue is no floor of itself.
    assert!(page.contains(r#"name="name" value="Dach""#) && !page.contains(r#"value="Keller">K"#));
    assert_eq!(app.store.venues().await.unwrap().len(), 1);

    // Only what a page names.
    post(&app, "/ort/keller/floors", "name=Garage").await;
    assert_eq!(app.store.venues().await.unwrap().len(), 1);
    let to = post(&app, "/ort/keller/floors", "name=Dach").await.location;
    assert_eq!(to, "/ort/keller#floors");
    let floor = app.store.venue("dach").await.unwrap().unwrap();
    assert!(floor.floor && floor.address == "Hofstraße 1");
    // A floor is no house, so nobody asks in which one the event is.
    assert!(app.store.houses("keller").await.unwrap().is_empty());
    let page = open(&app, "/ort/keller").await.body;
    assert!(page.contains(r#"id="floors""#) && !page.contains("fehlt das Haus"));
    let page = open(&app, "/ort/dach").await.body;
    assert!(page.contains("Ein Floor von") && page.contains("Kellernacht"));
    assert!(open(&app, "/event/1")
        .await
        .body
        .contains(r#"href="/ort/dach""#));

    // Whoever follows the floor has the night on the wall.
    assert!(!open(&app, "/").await.body.contains("Kellernacht"));
    app.store
        .set_follow(me, "venue", "dach", true)
        .await
        .unwrap();
    assert!(open(&app, "/").await.body.contains("Kellernacht"));

    let page = open(&app, "/ort/keller/haeuser").await.body;
    assert!(page.contains("/ort/dach/haus-entfernen"));
    post(&app, "/ort/dach/haus-entfernen", "").await;
    assert!(app.store.venue("dach").await.unwrap().is_none());
    assert!(app.store.event(1).await.unwrap().is_some());
}

#[tokio::test]
async fn who_has_a_player_gets_a_key_and_nothing_is_loaded_before() {
    let (app, ..) = floors().await;
    crate::research::next(&app).await.unwrap();
    let path = "/event/1";
    assert!(!open(&app, path).await.body.contains("data-play"));
    let e = app.store.event(1).await.unwrap().unwrap();
    let ada = e.artists.iter().find(|a| a.name == "Ada Umspann").unwrap();
    app.store
        .set_artist_links(ada.id, None, "https://soundcloud.com/ada-umspann")
        .await
        .unwrap();
    let page = open(&app, path).await;
    assert_eq!(page.body.matches("data-play=").count(), 1);
    assert!(page
        .body
        .contains(r#"href="https://soundcloud.com/ada-umspann" target="_blank""#));
    assert!(page.body.contains(r#"aria-label="Ada Umspann anhören""#));
    assert!(!page.body.contains("<iframe"));
}
