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
    assert!(!page.contains("<li>Post-Punk"));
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

#[tokio::test]
async fn dates_of_a_series_help_each_other() {
    let app = app(|_| {}).await;
    started(&app).await;
    let mut ids = Vec::new();
    for (n, who) in ["Ada", "Bo", "Cem", "Dora"].iter().enumerate() {
        let title = format!("Kellerklang: {who}");
        ids.push(evening(&app, &title, "", &[], 3 + n as i64).await.0);
        evening(&app, &format!("Konzert {who}"), "", &[], 9 + n as i64).await;
    }
    let konzert = evening(&app, "Konzert Emil", "", &[], 20).await.0;
    let last = format!("/event/{}", ids[3]);
    read_page(&app, ids[0], "Jazz", "").await;
    crate::series::round(&app).await.unwrap();
    assert!(
        !open(&app, &last).await.body.contains("<li>Jazz"),
        "one is no proof"
    );
    read_page(&app, ids[1], "Jazz\nBlues", "").await;
    crate::series::round(&app).await.unwrap();
    let page = open(&app, &last).await.body;
    assert!(
        page.contains("<li>Jazz</li>") && page.contains("Genre von „Kellerklang“"),
        "{page}"
    );
    // That something is a concert makes no series.
    let page = open(&app, &format!("/event/{konzert}")).await.body;
    assert!(!page.contains("<li>Jazz"));
    let page = open(&app, "/ort/halle").await.body;
    assert!(
        page.contains("<b>Kellerklang</b></a><small>4 Events, Jazz"),
        "{page}"
    );
    assert!(page.contains("Aus 4 Events"));
}

#[tokio::test]
async fn an_exhibition_counts_as_long_as_it_is_on() {
    let app = app(|_| {}).await;
    started(&app).await;
    evening(&app, "Offen", "", &[], 1).await;
    let url = "https://halle.example/";
    let channel = app
        .store
        .add_channel("halle", url, "web", 72)
        .await
        .unwrap();
    let show = |title: &str, text: &str, from: i64, to: i64| EventCandidate {
        source_uid: Some(title.into()),
        schema_type: SchemaType::ExhibitionEvent,
        description: Some(text.into()),
        end_date: Some(Utc::now() + Duration::days(to)),
        ..EventCandidate::new(title, Utc::now() + Duration::days(from))
    };
    for c in [
        show("Sammlung", "Malerei aus drei Jahrhunderten.", -2000, 300),
        show("Neu", "Skulpturen im Garten.", -5, 60),
        show("Bald", "Fotografie der Stadt.", 10, 90),
    ] {
        app.store.observe(channel, "halle", &c).await.unwrap();
    }
    let page = open(&app, "/ort/halle").await.body;
    for what in ["Malerei", "Skulptur", "Fotografie"] {
        assert!(page.contains(&format!(">{what} <small>33 %")), "{page}");
    }
}

#[tokio::test]
async fn painters_bring_their_style() {
    let app = app(|_| {}).await;
    started(&app).await;
    evening(&app, "Offen", "", &[], 1).await;
    let url = "https://halle.example/";
    let channel = app.store.add_channel("halle", url, "web", 72);
    let show = EventCandidate {
        schema_type: SchemaType::ExhibitionEvent,
        performers: vec!["Berthe Blau".into()],
        end_date: Some(Utc::now() + Duration::days(30)),
        ..EventCandidate::new("Licht am Fluss", Utc::now() + Duration::days(2))
    };
    let channel = channel.await.unwrap();
    app.store.observe(channel, "halle", &show).await.unwrap();
    let p = ArtistProfile {
        artist_id: app.store.artist_named("Berthe Blau").await.unwrap(),
        state: "done".into(),
        what: "Malerin".into(),
        fields: "Impressionisten\nBarock\nFlüsse".into(),
        next_at: Utc::now() + Duration::days(9),
        ..ArtistProfile::default()
    };
    app.store.save_profile(&p).await.unwrap();
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let id = all.iter().find(|e| e.title == "Licht am Fluss").unwrap().id;
    let page = open(&app, &format!("/event/{id}")).await.body;
    let list = "<ul><li>Impressionismus</li><li>Barockkunst</li></ul>";
    assert!(page.contains(list), "{page}");
}

#[tokio::test]
async fn an_organiser_is_known_for_evenings_elsewhere() {
    let app = app(|_| {}).await;
    started(&app).await;
    for n in 0..3 {
        evening(
            &app,
            &format!("Abend {n}"),
            "Ein Abend mit Jazz.",
            &[],
            3 + n,
        )
        .await;
    }
    let who = happenings_store::Venue {
        id: "reihe".into(),
        name: "Reihe".into(),
        ..Default::default()
    };
    app.store.save_venue(&who).await.unwrap();
    let site = "https://reihe.example/";
    let own = app
        .store
        .add_channel("reihe", site, "web", 72)
        .await
        .unwrap();
    let rules = happenings_store::Rules {
        roams: true,
        ..Default::default()
    };
    app.store.set_rules(own, &rules).await.unwrap();
    let tour = app
        .store
        .add_channel("halle", site, "tour", 72)
        .await
        .unwrap();
    for n in 0..3 {
        let title = format!("Abend {n}");
        let start = Utc::now() + Duration::days(3 + n);
        let c = EventCandidate::new(title, start);
        app.store.observe(tour, "halle", &c).await.unwrap();
    }
    let page = open(&app, "/ort/reihe").await.body;
    assert!(
        page.contains("Aus 3 Events") && page.contains(">Jazz <small>100 %"),
        "{page}"
    );
    // It is still theirs when the events are gone.
    let later = Utc::now() + Duration::days(180);
    app.store
        .retire(later, crate::taste::last_words)
        .await
        .unwrap();
    assert_eq!(app.store.evenings(Some("reihe")).await.unwrap().len(), 3);
}

#[tokio::test]
async fn a_person_has_the_last_word_about_genres() {
    let app = app(|_| {}).await;
    started(&app).await;
    let (id, who) = evening(&app, "Nacht", "", &["Ada"], 3).await;
    let (other, _) = evening(&app, "Noch eine", "", &["Ada"], 4).await;
    at_musicbrainz(&app, who[0], "techno\ndub techno").await;
    let page = |path: String| {
        let app = app.clone();
        async move { open(&app, &path).await.body }
    };
    let event = format!("/event/{id}");
    let to = post(&app, &format!("{event}/genres"), "weg=Techno").await;
    assert_eq!(to.location, format!("{event}#genres"));
    let body = page(event.clone()).await;
    assert!(body.contains("<ul><li>Dub Techno</li></ul>"), "{body}");
    assert!(body.contains("Zurücksetzen") && !body.contains("Genre von Ada"));
    // The other evening is as before, and Ada is not known for what one evening says.
    let body = page(format!("/event/{other}")).await;
    assert!(body.contains("<li>Techno</li>") && body.contains("Dort geändert"));

    // Said of the artist, it holds for all her evenings but the corrected one.
    let ada = format!("/kuenstler/{}/genres", who[0]);
    for tap in ["weg=techno", "weg=Dub+Techno", "dazu=hiphop"] {
        post(&app, &ada, tap).await;
    }
    let body = page(format!("/event/{other}")).await;
    assert!(body.contains("<ul><li>Hip-Hop</li></ul>"), "{body}");
    assert!(page(event.clone()).await.contains("<li>Dub Techno</li>"));
    // Nothing fits: then nobody guesses either.
    post(&app, &format!("{event}/genres"), "weg=Dub+Techno").await;
    assert!(!page(event.clone()).await.contains("<ul><li>"));
    post(&app, &format!("{event}/genres"), "zurueck=1").await;
    assert!(page(event.clone()).await.contains("<li>Hip-Hop</li>"));

    for wrong in ["dazu=Konzert", "dazu=%21%21"] {
        let to = post(&app, &ada, wrong).await;
        assert!(to.status.is_client_error(), "{wrong}");
    }
}

#[tokio::test]
async fn corrected_evenings_teach_and_are_remembered() {
    let app = app(|_| {}).await;
    started(&app).await;
    let (id, who) = evening(&app, "Nacht", "", &["Dora"], 3).await;
    evening(&app, "Noch eine", "", &["Dora"], 4).await;
    post(&app, &format!("/event/{id}/genres"), "dazu=Jazz").await;
    let dora = format!("/kuenstler/{}", who[0]);
    assert!(open(&app, &dora).await.body.contains("Jazz</p>"));
    post(&app, &format!("/event/{id}/genres"), "weg=Jazz").await;
    at_musicbrainz(&app, who[0], "punk").await;
    let later = Utc::now() + Duration::days(180);
    let words = crate::taste::last_words;
    app.store.retire(later, words).await.unwrap();
    let heard = crate::taste::heard_at(&app, "halle", later).await.unwrap();
    let of = |title: &str| heard.iter().find(|h| h.title == title).unwrap();
    assert!(
        of("Nacht").genres.is_empty(),
        "somebody said that none fits"
    );
    assert_eq!(of("Noch eine").genres, ["Punk"]);
}

#[tokio::test]
async fn a_genre_can_be_taken_from_a_venue() {
    let app = app(|_| {}).await;
    started(&app).await;
    for n in 0..4 {
        let text = if n < 3 { "Techno" } else { "Jazz" };
        evening(&app, &format!("Abend {n}"), text, &[], 3 + n).await;
    }
    let hall = || async { open(&app, "/ort/halle").await.body };
    assert!(hall().await.contains(">Techno <small>"));
    post(&app, "/ort/halle/genres", "weg=Techno").await;
    let page = hall().await;
    assert!(!page.contains(">Techno <small>") && page.contains("Techno wieder zählen"));
    post(&app, "/ort/halle/genres", "dazu=Techno").await;
    assert!(hall().await.contains(">Techno <small>"));
}

#[tokio::test]
async fn only_curators_correct_genres() {
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let bo = app.store.create_profile("Bo", false).await.unwrap();
    let (id, who) = evening(&app, "Nacht", "", &["Ada"], 3).await;
    let door = open(&app, &format!("/p/{}", bo.secret)).await;
    let cookie = door.cookie.split(';').next().unwrap().to_owned();
    for path in [
        format!("/event/{id}/genres"),
        format!("/kuenstler/{}/genres", who[0]),
        "/ort/halle/genres".into(),
    ] {
        let r = Request::post(&path)
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from("weg=Techno"))
            .unwrap();
        assert_eq!(call(&app, r).await.status, StatusCode::FORBIDDEN, "{path}");
    }
}
