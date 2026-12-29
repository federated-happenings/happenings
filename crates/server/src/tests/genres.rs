//! What artists, their evenings and venues are known for (ADR 0053).

use super::*;
use happenings_core::{EventCandidate, SchemaType, Visibility};
use happenings_store::{ArtistProfile, Match};

/// An evening in the hall. Returns its number and those of the artists.
async fn evening(app: &App, title: &str, text: &str, who: &[&str], day: i64) -> (i64, Vec<i64>) {
    let hall = happenings_store::Venue {
        id: "halle".into(),
        name: "Halle".into(),
        ..Default::default()
    };
    app.store.save_venue(&hall).await.unwrap();
    let url = "https://halle.example/";
    let channel = app.store.add_channel("halle", url, "web", 72);
    let c = EventCandidate {
        source_uid: Some(title.into()),
        schema_type: SchemaType::MusicEvent,
        description: Some(text.into()),
        performers: who.iter().map(|w| w.to_string()).collect(),
        ..EventCandidate::new(title, Utc::now() + Duration::days(day))
    };
    let channel = channel.await.unwrap();
    app.store.observe(channel, "halle", &c).await.unwrap();
    let all = app.store.evenings(None).await.unwrap();
    let e = all.iter().find(|e| e.title == title).unwrap();
    (e.event_id.unwrap(), e.artists().collect())
}

async fn at_musicbrainz(app: &App, artist: i64, genres: &str) {
    let m = Match {
        artist_id: artist,
        state: "done".into(),
        genres: genres.into(),
        next_at: Utc::now() + Duration::days(9),
        ..Match::default()
    };
    app.store.save_match(&m).await.unwrap();
}

#[tokio::test]
async fn events_get_the_genres_of_everybody_on_stage() {
    let app = app(|_| {}).await;
    started(&app).await;
    let (id, who) = evening(&app, "Nacht", "", &["Ada", "Bo", "Cem"], 3).await;
    at_musicbrainz(&app, who[0], "electronic\ntechno").await;
    at_musicbrainz(&app, who[1], "techno\ndub techno").await;
    let p = ArtistProfile {
        artist_id: who[2],
        state: "done".into(),
        what: "Bildhauer".into(),
        // A subject, an art that does not suit a concert, and one that does.
        fields: "Licht\nKeramik\nAmbient".into(),
        sources: "https://cem.example/".into(),
        next_at: Utc::now() + Duration::days(9),
        ..ArtistProfile::default()
    };
    app.store.save_profile(&p).await.unwrap();

    let page = open(&app, &format!("/event/{id}")).await.body;
    let list = "<ul><li>Techno</li><li>Elektronisch</li><li>Dub Techno</li><li>Ambient</li></ul>";
    assert!(page.contains(list), "{page}");
    assert!(page.contains("Genre von Cem") && page.contains("https://cem.example/"));
    assert!(!page.contains("<li>Keramik"));
    // What the event says itself goes first.
    let (own, _) = evening(&app, "Jazzabend", "Ein Abend voller Jazz.", &["Ada"], 4).await;
    let page = open(&app, &format!("/event/{own}")).await.body;
    assert!(page.contains("<ul><li>Jazz</li></ul>") && !page.contains("Genre von"));
}

#[tokio::test]
async fn evenings_teach_about_artists_but_not_in_a_circle() {
    let app = app(|_| {}).await;
    started(&app).await;
    let (first, who) = evening(&app, "Eins", "", &["Dora"], 3).await;
    let (second, _) = evening(&app, "Zwei", "", &["Dora", "Emil"], 4).await;
    let (third, _) = evening(&app, "Drei", "", &["Emil"], 5).await;
    read_page(&app, first, "Konzert\nPost-Punk", "").await;
    let page = open(&app, &format!("/event/{second}")).await.body;
    assert!(page.contains("<li>Post-Punk</li>") && page.contains("Andere Events hier"));
    assert!(!page.contains("<li>Konzert"), "{page}");
    // Emil only played with Dora, on an evening that says nothing itself.
    let page = open(&app, &format!("/event/{third}")).await.body;
    assert!(!page.contains("Post-Punk"));
    let page = open(&app, &format!("/kuenstler/{}", who[0])).await.body;
    assert!(page.contains("Post-Punk") && page.contains("Genres nach den Events hier"));
}

#[tokio::test]
async fn a_venue_remembers_its_evenings() {
    let app = app(|_| {}).await;
    started(&app).await;
    let mut dora = 0;
    for n in 0..4 {
        let (id, who) = evening(&app, &format!("Abend {n}"), "", &["Dora"], 3 + n).await;
        if n < 2 {
            read_page(&app, id, "Techno", "").await;
        }
        dora = who[0];
    }
    evening(&app, "Session", "Freitags ist Jazz.", &[], 9).await;
    let hall = || async { open(&app, "/ort/halle").await.body };
    let page = hall().await;
    assert!(page.contains("Was hier läuft") && page.contains("Aus 5 Events"));
    assert!(page.find(">Techno <small>") < page.find(">Jazz <small>"));

    // Half a year later the events are gone, but not what they said.
    let later = Utc::now() + Duration::days(180);
    app.store
        .retire(later, crate::taste::last_words)
        .await
        .unwrap();
    app.store.tidy(later).await.unwrap();
    let left = app.store.evenings(None).await.unwrap();
    assert!(left.len() == 5 && left.iter().all(|e| e.event_id.is_none()));
    assert!(app.store.artist(dora).await.unwrap().is_some());
    let after = hall().await;
    assert!(after.contains("Aus 5 Events") && after.contains(">Techno <small>"));
    // Learning about an artist later still helps old evenings.
    at_musicbrainz(&app, dora, "house").await;
    assert!(hall().await.contains(">House <small>"));

    let never = Utc::now() + Duration::days(4 * 365);
    app.store
        .retire(never, crate::taste::last_words)
        .await
        .unwrap();
    assert!(app.store.evenings(None).await.unwrap().is_empty());
}

#[tokio::test]
async fn private_evenings_say_nothing_to_others() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let c = EventCandidate {
        schema_type: SchemaType::MusicEvent,
        performers: vec!["Dora".into()],
        description: Some("Techno".into()),
        visibility: Visibility::Private,
        ..EventCandidate::new("Geburtstag", Utc::now() + Duration::days(2))
    };
    evening(&app, "Offen", "", &[], 3).await;
    app.store.enter(me, "halle", &c).await.unwrap();
    let all = app.store.evenings(None).await.unwrap();
    assert_eq!(all.len(), 1);
    let dora = app.store.artist_named("Dora").await.unwrap();
    assert!(!app.store.wonder(dora, Utc::now()).await.unwrap());
    let later = Utc::now() + Duration::days(200);
    app.store
        .retire(later, crate::taste::last_words)
        .await
        .unwrap();
    app.store.tidy(later).await.unwrap();
    assert!(app.store.evenings(None).await.unwrap().is_empty());
}

#[tokio::test]
async fn whoever_is_looked_at_is_next() {
    let app = app(|_| {}).await;
    started(&app).await;
    let now = Utc::now();
    let (_, soon) = evening(&app, "Bald", "", &["Ada"], 1).await;
    let (_, late) = evening(&app, "Später", "", &["Bo"], 30).await;
    let due = |all| app.store.due_profile(now + Duration::minutes(1), all);
    assert_eq!(due(false).await.unwrap(), None, "MusicBrainz goes first");
    assert_eq!(due(true).await.unwrap(), Some((soon[0], false)));
    open(&app, &format!("/kuenstler/{}", late[0])).await;
    assert_eq!(due(true).await.unwrap(), Some((late[0], false)));
    let matches = app.store.due_matches(now + Duration::minutes(1)).await;
    assert_eq!(matches.unwrap()[0], late[0]);
    // MusicBrainz lists genres, but does not say who somebody is.
    at_musicbrainz(&app, soon[0], "techno").await;
    at_musicbrainz(&app, late[0], "techno").await;
    assert_eq!(due(false).await.unwrap(), Some((late[0], false)));
}
