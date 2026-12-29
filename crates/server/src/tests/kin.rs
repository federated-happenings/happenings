//! Artists like another one (ADR 0057).

use super::*;
use happenings_core::{EventCandidate, SchemaType};
use happenings_store::Venue;

/// An evening in `days` days; returns the artists.
async fn evening(app: &App, title: &str, who: &[&str], days: i64) -> Vec<i64> {
    let venue = Venue {
        id: "halle".into(),
        name: "Halle".into(),
        ..Venue::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let url = "https://halle.example/";
    let channel = app.store.add_channel("halle", url, "web", 72);
    let c = EventCandidate {
        source_uid: Some(title.into()),
        schema_type: SchemaType::MusicEvent,
        performers: who.iter().map(|w| w.to_string()).collect(),
        ..EventCandidate::new(title, Utc::now() + Duration::days(days))
    };
    let channel = channel.await.unwrap();
    app.store.observe(channel, "halle", &c).await.unwrap();
    let all = app.store.evenings(None).await.unwrap();
    let e = all.iter().find(|e| e.title == title).unwrap();
    e.artists().collect()
}

async fn plays(app: &App, artist: i64, genre: &str) {
    let form = format!("dazu={genre}");
    post(app, &format!("/kuenstler/{artist}/genres"), &form).await;
}

/// The section, or nothing.
async fn like(app: &App, artist: i64) -> String {
    let page = open(app, &format!("/kuenstler/{artist}")).await.body;
    let after = page.split_once("Ähnlich und bald").map(|p| p.1);
    let section = after.and_then(|a| a.split("<h2").next());
    section.unwrap_or_default().to_owned()
}

#[tokio::test]
async fn who_is_alike_and_plays_soon() {
    let app = app(|_| {}).await;
    started(&app).await;
    let ada = evening(&app, "Eins", &["Ada"], 3).await[0];
    let bo = evening(&app, "Zwei", &["Bo"], 5).await[0];
    let cem = evening(&app, "Drei", &["Cem"], 6).await[0];
    let late = evening(&app, "Vier", &["Dora"], 200).await[0];
    assert_eq!(like(&app, ada).await, "");
    plays(&app, ada, "Techno").await;
    plays(&app, bo, "Dub Techno").await;
    plays(&app, cem, "Jazz").await;
    plays(&app, late, "Techno").await;

    let section = like(&app, ada).await;
    assert!(section.contains("Bo") && section.contains("Techno") && section.contains("Halle"));
    assert!(!section.contains("Cem") && !section.contains("Dora"));

    // Whoever said no to the evening does not want to hear of it again.
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    let id = events.iter().find(|e| e.title == "Zwei").unwrap().id;
    post(&app, &format!("/event/{id}/antwort"), "answer=no").await;
    assert_eq!(like(&app, ada).await, "");
}

#[tokio::test]
async fn a_shared_stage_counts_without_genres() {
    let app = app(|_| {}).await;
    started(&app).await;
    let who = evening(&app, "Zusammen", &["Ada", "Bo"], 3).await;
    let ada = who[0];
    // The evening they share is on the page already.
    assert_eq!(like(&app, ada).await, "");
    evening(&app, "Allein", &["Bo"], 9).await;
    let section = like(&app, ada).await;
    assert!(section.contains("Bo") && section.contains("Gemeinsam auf der Bühne"));
}
