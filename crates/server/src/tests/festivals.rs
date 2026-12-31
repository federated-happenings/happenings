//! Sales with dates, line-ups that come late, and whom somebody saw (issue 87).

use super::*;
use happenings_core::{EventCandidate, SchemaType};

fn festival(url: &str, days: i64) -> EventCandidate {
    let start = Utc::now() + Duration::days(days);
    EventCandidate {
        schema_type: SchemaType::Festival,
        end_date: Some(start + Duration::days(3)),
        url: Some(url.into()),
        ..EventCandidate::new("Seefunken", start)
    }
}

/// The festival's page, which can change, and a model that reads what is there.
async fn field(page: Arc<Mutex<String>>) -> (String, Arc<Mutex<u32>>) {
    let asked = Arc::new(Mutex::new(0));
    let count = asked.clone();
    let sale = (Utc::now() + Duration::days(4)).with_timezone(&chrono_tz::Europe::Berlin);
    let iso = sale.format("%Y-%m-%dT20:00").to_string();
    let site = Router::new()
        .route("/", get(move || {
            let text = page.lock().unwrap().clone();
            async move { Html(text) }
        }))
        .route(
            "/v1/chat/completions",
            axum::routing::post(move |body: String| async move {
                *count.lock().unwrap() += 1;
                let artists = match body.contains("Ada Umspann") {
                    true => vec!["Ada Umspann", "Trafo Süd"],
                    false => vec![],
                };
                let content = serde_json::json!({"description": null, "genres": [], "artists": artists,
                    "sales": [{"label": "Runde 1", "start": iso, "end": null, "note": "Mit Verlosung"}]});
                axum::Json(serde_json::json!({"choices": [{"message": {"content": content.to_string()}}]}))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    (address, asked)
}

async fn meadow(app: &App) -> i64 {
    let v = happenings_store::Venue {
        id: "wiese".into(),
        name: "Wiese".into(),
        ..Default::default()
    };
    app.store.save_venue(&v).await.unwrap();
    let url = "https://wiese.example";
    app.store
        .add_channel("wiese", url, "web", 72)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_sale_is_announced_until_there_is_a_ticket() {
    let day = (Utc::now() + Duration::days(4)).with_timezone(&chrono_tz::Europe::Berlin);
    let text = format!(
        "<h1>Seefunken</h1><p>Seefunken, drei Tage Musik am See. Runde 1 am {} um 20 Uhr, mit Verlosung. Wer spielt, sagen wir spät.</p>",
        day.format("%d.%m.")
    );
    let page = Arc::new(Mutex::new(text.clone()));
    let (site, asked) = field(page.clone()).await;
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(format!("{site}/v1")), Some("test-8b".into()));
    })
    .await;
    let me = started(&app).await;
    let c = meadow(&app).await;
    let url = format!("{site}/");
    app.store
        .observe(c, "wiese", &festival(&url, 90))
        .await
        .unwrap();
    crate::research::next(&app).await.unwrap();
    let page_now = open(&app, "/event/1").await.body;
    assert!(page_now.contains("Runde 1 ab") && page_now.contains("Mit Verlosung"));
    assert!(page_now.contains("Ticket schon gekauft"));
    assert!(!open(&app, "/").await.body.contains("Runde 1"));

    post(&app, "/event/1/antwort", "answer=maybe").await;
    for path in ["/", "/dabei"] {
        assert!(open(&app, path).await.body.contains("Runde 1 ab"), "{path}");
    }
    let p = app.store.owner().await.unwrap().unwrap();
    let feed = pages::feeds::address(&app, &p, "me");
    let feed = feed.split_once("/feeds").unwrap().1.to_owned();
    let feed = open(&app, &format!("/feeds{feed}")).await.body;
    assert!(feed.contains("SUMMARY:Seefunken: Runde 1"), "{feed}");

    // Weeks later the page says who plays. The same page is not asked about twice.
    let old = || async {
        let mut r = app.store.research(1).await.unwrap().unwrap();
        assert!(r.next_at > Utc::now() + Duration::days(6));
        r.next_at = Utc::now() - Duration::hours(1);
        app.store.save_research(&r).await.unwrap();
        crate::research::next(&app).await.unwrap();
    };
    old().await;
    assert_eq!(*asked.lock().unwrap(), 1);
    *page.lock().unwrap() = format!("{text}<p>Ada Umspann, Trafo Süd</p>");
    old().await;
    let e = app.store.event(1).await.unwrap().unwrap();
    assert_eq!(e.artists.len(), 2);

    post(&app, "/event/1/ticket", "on=1").await;
    assert!(!open(&app, "/").await.body.contains("Runde 1"));
    assert!(app.store.purchases(me).await.unwrap().contains(&1));
}

#[tokio::test]
async fn whom_you_saw_counts_not_everybody() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let c = meadow(&app).await;
    let mut was = festival("https://wiese.example/2026", -10);
    was.performers = vec!["Ada Umspann".into(), "Trafo Süd".into()];
    app.store.observe(c, "wiese", &was).await.unwrap();
    assert!(open(&app, "/event/1").await.body.contains("Ich war da"));
    post(&app, "/event/1/antwort", "answer=yes").await;
    let page = open(&app, "/dabei").await.body;
    assert!(page.contains("Da warst du") && page.contains("Wen hast du gesehen?"));

    let e = app.store.event(1).await.unwrap().unwrap();
    let ada = e.artists[0].id;
    // Somebody who did not play there is no answer.
    post(&app, "/event/1/erlebt", &format!("artist={ada}&artist=999")).await;
    assert_eq!(app.store.saw(me).await.unwrap().len(), 1);
    for (i, who) in ["Ada Umspann", "Trafo Süd"].iter().enumerate() {
        let start = Utc::now() + Duration::days(5 + i as i64);
        let e = EventCandidate {
            performers: vec![(*who).into()],
            ..EventCandidate::new(format!("Konzert {i}"), start)
        };
        app.store.observe(c, "wiese", &e).await.unwrap();
    }
    let page = open(&app, "/event/2").await.body;
    assert!(page.contains("Du hast Ada Umspann schon gesehen."));
    // Its neighbour's row may say so, its own reasons do not.
    let page = open(&app, "/event/3").await.body;
    assert!(!page.contains("schon gesehen."));
}

#[tokio::test]
async fn how_it_was_is_asked_once_and_counts() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let c = meadow(&app).await;
    let night = |title: &str, days, who: &str| EventCandidate {
        schema_type: SchemaType::MusicEvent,
        performers: vec![who.into()],
        ..EventCandidate::new(title, Utc::now() + Duration::days(days))
    };
    let all = [
        night("Altes Konzert", -30, "Trafo Süd"),
        night("Vorgestern", -2, "Ada Umspann"),
        night("Gestern", -1, "Trafo Süd"),
        night("Bald", 5, "Ada Umspann"),
        night("Demnächst", 6, "Trafo Süd"),
    ];
    for e in &all {
        app.store.observe(c, "wiese", e).await.unwrap();
    }
    let ask = "Wie war’s?";
    assert!(!open(&app, "/").await.body.contains(ask), "nowhere yet");
    for id in 1..=3 {
        post(&app, &format!("/event/{id}/antwort"), "answer=yes").await;
    }
    let slip = |body: String| {
        let part = body
            .split_once(ask)
            .map(|p| p.1.split("</form>").next().unwrap().to_owned());
        part.unwrap_or_default()
    };
    // The last one first, and what is long ago is not asked about.
    assert!(slip(open(&app, "/").await.body).contains("Trafo Süd"));
    post(&app, "/event/3/gesehen", "value=nicht").await;
    assert!(slip(open(&app, "/").await.body).contains("Ada Umspann"));
    post(&app, "/event/2/gesehen", "value=gefallen").await;
    assert_eq!(slip(open(&app, "/").await.body), "");
    let seen = app.store.seen(me).await.unwrap();
    assert_eq!((seen[&2], seen[&3]), (Some(true), Some(false)));

    let good = open(&app, "/event/4").await.body;
    assert!(good.contains("Ein Abend mit Ada Umspann hat dir gefallen."));
    // Once yes, long ago, and once not so good, which is stronger than nothing.
    post(&app, "/event/1/antwort", "answer=open").await;
    let bad = open(&app, "/event/5").await.body;
    assert!(bad.contains("Ein Abend mit Trafo Süd war nicht so gut."));
    let ids = app.store.event(3).await.unwrap().unwrap();
    let trafo = ids.artists[0].id;
    post(&app, "/event/3/erlebt", &format!("artist={trafo}")).await;
    let bad = open(&app, "/event/5").await.body;
    assert!(
        !bad.contains("schon gesehen."),
        "no praise for a bad evening"
    );

    // It is no exhibition.
    let museum = open(&app, "/museen?zeig=gesehen").await.body;
    assert!(!museum.contains("Vorgestern"));
    // Not there after all: neither a yes nor an opinion is left.
    let page = open(&app, "/event/3").await.body;
    assert!(page.contains(ask) && page.contains("War nicht da"));
    post(&app, "/event/3/gesehen", "value=nicht-da").await;
    assert!(!app.store.seen(me).await.unwrap().contains_key(&3));
    let been = open(&app, "/dabei").await.body;
    assert!(been.contains("Vorgestern") && !been.contains("Gestern</b>"));
    assert!(open(&app, "/event/3").await.body.contains("Ich war da"));
}

#[tokio::test]
async fn rounds_by_hand_and_from_agents() {
    let app = app(|_| {}).await;
    started(&app).await;
    let day = |n| (Utc::now() + Duration::days(n)).format("%Y-%m-%d");
    let form = format!(
        "wer=alle&title=Kongress&date={}&venue=Halle&kind=EducationEvent&sale_date={}&sale_time=20:00&sale_label=Runde+2&sale_date={}&sale_time=&sale_label=Runde+1&sale_date=&sale_time=&sale_label=",
        day(60), day(20), day(10)
    );
    let to = post(&app, "/neu", &form).await.location;
    let page = open(&app, &to).await.body;
    let (one, two) = (page.find("Runde 1 ab"), page.find("Runde 2 ab"));
    assert!(one.is_some() && one < two);
    let edit = open(&app, &format!("{to}/bearbeiten")).await.body;
    assert!(edit.contains(r#"value="Runde 2""#));

    let parcel: crate::desk::Parcel = serde_json::from_value(serde_json::json!({
        "venue": "halle", "source": "https://halle.example", "events": [
            {"title": "Camp", "start": day(70).to_string(), "sales": [{"start": day(9).to_string(), "note": "Nur mit Anmeldung"}]},
            {"title": "Falsch", "start": day(70).to_string(), "sales": [{"start": "bald"}]}
        ]
    }))
    .unwrap();
    let thanks = crate::desk::submit(&app, parcel).await.unwrap();
    assert_eq!((thanks.new, thanks.refused.len()), (1, 1));
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let camp = all.iter().find(|e| e.title == "Camp").unwrap();
    assert!(camp.sales[0].all_day);
}

#[tokio::test]
async fn a_festival_that_comes_is_not_said_to_be_on() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let channel = meadow(&app).await;
    follow_all(&app, me).await;
    let said = festival("https://wiese.example/f", 6);
    app.store.observe(channel, "wiese", &said).await.unwrap();
    let first = said.start_date.with_timezone(&app.config.tz);
    let wall = open(&app, "/").await.body;
    let day = first.format("%-d.%-m.");
    assert!(
        wall.contains(&format!("ab {day}")) || wall.contains(&format!("<small>ab</small>{day}"))
    );
    assert!(!wall.contains("Läuft länger"));
}
