//! Exhibitions by house (issue 81).

use super::*;
use happenings_core::{EventCandidate, SchemaType};

fn run(title: &str, from: i64, until: i64) -> EventCandidate {
    let now = Utc::now();
    EventCandidate {
        schema_type: SchemaType::ExhibitionEvent,
        end_date: Some(now + Duration::days(until)),
        all_day: true,
        ..EventCandidate::new(title, now + Duration::days(from))
    }
}

#[tokio::test]
async fn cards_say_what_is_new_and_remember_what_was_good() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let haus = happenings_store::Venue {
        id: "haus".into(),
        name: "Kunsthaus".into(),
        ..Default::default()
    };
    app.store.save_venue(&haus).await.unwrap();
    let url = "https://haus.example";
    let c = app.store.add_channel("haus", url, "web", 72).await.unwrap();
    let shows = [
        run("Licht am Fluss", -5, 90),
        run("Alte Karten", -100, 9),
        run("Sammlung", -300, 300),
        run("Glas", 20, 80),
    ];
    for s in &shows {
        app.store.observe(c, "haus", s).await.unwrap();
    }
    // Read again a week later, the page names no first day. Nothing moves or doubles.
    for mut s in shows.clone() {
        s.start_date = s.start_date.max(Utc::now());
        app.store.observe(c, "haus", &s).await.unwrap();
    }
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    assert_eq!(all.len(), 4);
    let id = |t: &str| all.iter().find(|e| e.title == t).unwrap().id;
    let sammlung = app.store.event(id("Sammlung")).await.unwrap().unwrap();
    assert!(sammlung.start_date < Utc::now() - Duration::days(299));
    assert!(sammlung.previous_start.is_none());

    let page = open(&app, "/museen").await.body;
    assert_eq!(
        page.matches("class=\"museum\"").count(),
        1,
        "one house, one card"
    );
    assert!(page.contains("<i>Neu</i>") && page.contains("<i>Noch 9 Tage</i>"));
    let new = open(&app, "/museen?zeig=neu").await.body;
    assert!(new.contains("Licht am Fluss") && !new.contains("Sammlung"));
    let ends = open(&app, "/museen?zeig=endet").await.body;
    assert!(ends.contains("Alte Karten") && !ends.contains("Licht am Fluss"));

    let licht = id("Licht am Fluss");
    post(
        &app,
        &format!("/event/{}/antwort", id("Glas")),
        "answer=yes",
    )
    .await;
    let want = open(&app, "/museen?zeig=will").await.body;
    assert!(want.contains("Glas") && !want.contains("Sammlung"));
    post(&app, &format!("/event/{licht}/gesehen"), "value=ja").await;
    assert!(open(&app, "/museen")
        .await
        .body
        .contains("Hat mir gefallen"));
    post(&app, &format!("/event/{licht}/gesehen"), "value=gefallen").await;
    assert_eq!(app.store.seen(me).await.unwrap()[&licht], Some(true));
    assert!(
        !open(&app, "/").await.body.contains("Licht am Fluss"),
        "off the wall"
    );
    let other = open(&app, &format!("/event/{}", id("Sammlung"))).await.body;
    assert!(other.contains("Bei Kunsthaus hat dir schon eine Ausstellung gefallen."));

    // The archive outlives the exhibition.
    app.store
        .tidy(Utc::now() + Duration::days(900))
        .await
        .unwrap();
    let seen = open(&app, "/museen?zeig=gesehen").await.body;
    assert!(seen.contains("Licht am Fluss") && !seen.contains("Sammlung"));
    post(&app, &format!("/event/{licht}/gesehen"), "value=weg").await;
    assert!(app.store.seen(me).await.unwrap().is_empty());
}
