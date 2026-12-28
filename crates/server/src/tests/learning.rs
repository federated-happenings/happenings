//! What answers teach (issue 36), from the calendar to the wall.

use super::*;
use crate::present::{Person, World};
use happenings_core::{EventCandidate, SchemaType};

/// Nights in two clubs that differ in their music alone.
async fn nights(app: &App) -> i64 {
    let me = started(app).await;
    for (id, name) in [("nord", "Club Nord"), ("sued", "Club Süd")] {
        let venue = happenings_store::Venue {
            id: id.into(),
            name: name.into(),
            ..Default::default()
        };
        app.store.save_venue(&venue).await.unwrap();
        let url = format!("https://{id}.example");
        let c = app.store.add_channel(id, &url, "web", 72).await.unwrap();
        for (i, music) in [
            "Techno", "Schlager", "Techno", "Schlager", "Techno", "Schlager",
        ]
        .iter()
        .enumerate()
        {
            let start = Utc::now() + Duration::days(i as i64 + 1);
            let mut e = EventCandidate::new(format!("{music} {i} im {name}"), start);
            e.schema_type = SchemaType::DanceEvent;
            e.performers = vec![format!("DJ {id} {i}")];
            app.store.observe(c, id, &e).await.unwrap();
        }
    }
    me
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

#[tokio::test]
async fn answers_from_the_calendar_sort_the_wall() {
    let app = app(|_| {}).await;
    let me = nights(&app).await;
    let mut settings = app.store.owner().await.unwrap().unwrap().settings;
    settings.invite_to = "ich@example.org".into();
    app.store.save_settings(me, &settings).await.unwrap();
    assert_eq!(score(&app, "Techno 4 im Club Süd").await, 0.0);

    for (title, answer) in [
        ("Techno 0 im Club Nord", Answer::Yes),
        ("Techno 2 im Club Süd", Answer::Yes),
        ("Schlager 1 im Club Nord", Answer::No),
        ("Schlager 3 im Club Süd", Answer::No),
    ] {
        let uid = crate::invites::uid(id_of(&app, title).await, me);
        let taken = crate::invites::take_reply(&app, &uid, "ich@example.org", answer).await;
        assert!(taken.unwrap());
    }
    // Same kind of evening, same places: only the music tells them apart.
    assert!(score(&app, "Techno 4 im Club Süd").await > 5.0);
    assert!(score(&app, "Schlager 5 im Club Süd").await < -5.0);

    let techno = id_of(&app, "Techno 4 im Club Süd").await;
    let page = open(&app, &format!("/event/{techno}")).await.body;
    assert!(page.contains("Du sagst eher Ja zu: Techno (2 von 2)."));
    let schlager = id_of(&app, "Schlager 5 im Club Süd").await;
    let page = open(&app, &format!("/event/{schlager}")).await.body;
    assert!(page.contains("Du sagst eher Nein zu: Schlager (2 von 2)."));
}

#[tokio::test]
async fn people_see_what_was_learned_and_can_object() {
    let app = app(|_| {}).await;
    nights(&app).await;
    let page = open(&app, "/einstellungen/geschmack").await.body;
    assert!(page.contains("Lernt aus deinen Antworten"));
    for title in ["Techno 0 im Club Nord", "Techno 2 im Club Nord"] {
        let id = id_of(&app, title).await;
        post(&app, &format!("/event/{id}/antwort"), "answer=yes").await;
    }
    let page = open(&app, "/einstellungen/geschmack").await.body;
    assert!(page.contains("Eher Ja") && !page.contains("Eher Nein"));
    for name in ["Techno", "Club Nord", "Party", "DJ nord 0"] {
        assert!(page.contains(&format!("<b>{name}</b>")), "{name}");
    }
    assert!(page.contains("2-mal Ja") && page.contains("Einmal Ja"));

    let before = score(&app, "Techno 4 im Club Nord").await;
    let form = "key=genre%3Atechno&value=0";
    let to = post(&app, "/einstellungen/geschmack/gewicht", form).await;
    assert_eq!(to.location, "/einstellungen/geschmack");
    assert!(score(&app, "Techno 4 im Club Nord").await < before);
    let page = open(&app, "/einstellungen/geschmack").await.body;
    assert!(page.contains("Zählt nicht mehr"));
    // Taking an answer back is forgotten at once.
    for title in ["Techno 0 im Club Nord", "Techno 2 im Club Nord"] {
        let id = id_of(&app, title).await;
        post(&app, &format!("/event/{id}/antwort"), "answer=open").await;
    }
    assert_eq!(score(&app, "Techno 4 im Club Nord").await, 0.0);
}

#[tokio::test]
async fn a_search_for_a_genre_finds_what_belongs_to_it() {
    let app = app(|_| {}).await;
    nights(&app).await;
    let page = open(&app, "/suche").await.body;
    assert!(page.contains(r#"href="/suche?q=Elektronisch""#) && page.contains("Schlager"));
    let page = open(&app, "/suche?q=electronic").await.body;
    assert!(page.contains("Techno 4 im Club Nord") && !page.contains("Schlager 1"));
    let page = open(&app, "/suche?q=techno+nord").await.body;
    assert!(page.contains("Techno 4 im Club Nord") && !page.contains("Club Süd"));
}
