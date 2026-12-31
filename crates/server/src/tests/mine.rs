//! The wall hangs what somebody follows, and nothing else.

use super::*;
use happenings_core::{Answer, EventCandidate};
use happenings_store::{Rules, Venue};

const TITLES: [&str; 3] = ["Kellerkonzert", "Lesekreis", "Fakten live"];

/// Two venues nearby, and an organiser on the road who does not say the city.
async fn town(app: &App) {
    let days = |d| Utc::now() + Duration::days(d);
    for (n, id) in ["club", "buch", "fakten"].into_iter().enumerate() {
        let venue = Venue {
            id: id.into(),
            name: id.to_uppercase(),
            // Where the office of the organiser is, too.
            lat: Some(51.25),
            lon: Some(7.1),
            ..Default::default()
        };
        app.store.save_venue(&venue).await.unwrap();
        let url = format!("https://{id}.example");
        let c = app.store.add_channel(id, &url, "web", 72).await.unwrap();
        let e = EventCandidate::new(TITLES[n], days(n as i64 + 1));
        app.store.observe(c, id, &e).await.unwrap();
        if id == "fakten" {
            let on_the_road = Rules {
                roams: true,
                ..Rules::default()
            };
            app.store.set_rules(c, &on_the_road).await.unwrap();
        }
    }
}

async fn at_home(app: &App) -> i64 {
    let me = started(app).await;
    let mut p = app.store.owner().await.unwrap().unwrap();
    (p.settings.lat, p.settings.lon) = (Some(51.25), Some(7.1));
    app.store.save_settings(me, &p.settings).await.unwrap();
    me
}

#[tokio::test]
async fn somebody_new_sees_venues_and_not_what_others_follow() {
    let app = app(|_| {}).await;
    at_home(&app).await;
    town(&app).await;
    for path in ["/", "/?ansicht=liste", "/?ansicht=kalender"] {
        let page = open(&app, path).await.body;
        assert!(!TITLES.iter().any(|t| page.contains(t)), "{path}");
        assert!(page.contains("Hier hängt, was du folgst"), "{path}");
        assert!(page.contains("/ort/club/folgen") && page.contains("/ort/buch/folgen"));
        assert!(!page.contains("/ort/fakten/folgen"), "nobody knows where");
    }
    // "Entdecken" keeps to it, too.
    let page = open(&app, "/entdecken").await.body;
    assert!(!TITLES.iter().any(|t| page.contains(t)));
    assert!(page.contains("/ort/club/folgen") && !page.contains("Alles gesehen"));

    post(&app, "/ort/club/folgen", "on=1").await;
    let page = open(&app, "/").await.body;
    assert!(page.contains("Kellerkonzert"));
    assert!(!page.contains("Lesekreis") && !page.contains("Fakten live"));
}

#[tokio::test]
async fn an_event_without_a_city_is_for_those_who_follow_its_organiser() {
    let app = app(|_| {}).await;
    at_home(&app).await;
    town(&app).await;
    post(&app, "/ort/fakten/folgen", "on=1").await;
    let page = open(&app, "/").await.body;
    assert!(page.contains("Fakten live") && !page.contains("Kellerkonzert"));
}

#[tokio::test]
async fn an_answer_keeps_it_in_the_calendar() {
    let app = app(|_| {}).await;
    at_home(&app).await;
    town(&app).await;
    post(&app, "/event/1/antwort", "answer=yes").await;
    let page = open(&app, "/?ansicht=kalender").await.body;
    assert!(page.contains("Kellerkonzert") && !page.contains("Lesekreis"));
}

/// Whoever plays there, so many days from now.
async fn play(app: &App, venue: &str, title: &str, days: i64, who: &str) -> i64 {
    let c = app.store.channels().await.unwrap();
    let c = c.iter().find(|c| c.venue_id == venue).unwrap().id;
    let mut e = EventCandidate::new(title, Utc::now() + Duration::days(days));
    if !who.is_empty() {
        e.performers.push(who.into());
    }
    app.store.observe(c, venue, &e).await.unwrap();
    let known = app.store.evenings(None).await.unwrap();
    let it = known.iter().find(|e| e.title == title).unwrap();
    it.event_id.unwrap()
}

#[tokio::test]
async fn one_sheet_in_ten_is_like_something_they_went_to() {
    let app = app(|_| {}).await;
    let me = at_home(&app).await;
    town(&app).await;
    post(&app, "/ort/club/folgen", "on=1").await;
    for i in 0..30 {
        play(
            &app,
            "club",
            &format!("Abend {i}"),
            3 + i % 9,
            &format!("Wer {i}"),
        )
        .await;
    }
    play(&app, "buch", "Lesung mit Ada", 5, "Ada").await;
    play(&app, "buch", "Ganz was anderes", 5, "Unbekannt").await;

    // Answers through the pile, sheet by sheet, and says which ones were suggestions.
    async fn top(app: &App) -> (i64, bool, String) {
        let page = open(app, "/entdecken").await.body;
        let sheet = page.split("disc-about").next().unwrap().to_owned();
        let id = sheet.split_once("data-id=\"").unwrap().1;
        let id = id.split('"').next().unwrap().parse().unwrap();
        (id, sheet.contains("Vorschlag"), page)
    }
    // They were nowhere yet: no suggestions at all.
    let mut told = 0;
    for _ in 0..10 {
        let (id, tip, page) = top(&app).await;
        told += usize::from(tip || page.contains("Vorschlag"));
        post(&app, &format!("/event/{id}/antwort"), "answer=no").await;
    }
    assert_eq!(told, 0);

    // An evening with Ada, last week, somewhere they do not follow.
    let was = play(&app, "buch", "Adas Abend", -7, "Ada").await;
    app.store.answer(me, was, Answer::Yes, "web").await.unwrap();
    let mut tips = Vec::new();
    for n in 0..12 {
        let (id, tip, page) = top(&app).await;
        if tip {
            assert!(page.contains("Weil du bei Ada warst (BUCH)."), "{page}");
            tips.push((n, id));
        }
        post(&app, &format!("/event/{id}/antwort"), "answer=no").await;
    }
    assert_eq!(tips.len(), 1, "{tips:?}");
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let title = |id: i64| &all.iter().find(|e| e.id == id).unwrap().title;
    assert_eq!(title(tips[0].1), "Lesung mit Ada");
}

#[tokio::test]
async fn an_evening_that_was_no_good_suggests_nothing() {
    let app = app(|_| {}).await;
    let me = at_home(&app).await;
    town(&app).await;
    post(&app, "/ort/club/folgen", "on=1").await;
    for i in 0..30 {
        play(&app, "club", &format!("Abend {i}"), 3, &format!("Wer {i}")).await;
    }
    play(&app, "buch", "Lesung mit Ada", 5, "Ada").await;
    let was = play(&app, "buch", "Adas Abend", -7, "Ada").await;
    app.store.answer(me, was, Answer::Yes, "web").await.unwrap();
    let suggests = || async {
        let p = app.store.owner().await.unwrap().unwrap();
        let world = crate::present::World::load(&app, Some(me)).await.unwrap();
        let person = crate::present::Person::load(&app, p).await.unwrap();
        let been = crate::suggest::Been::load(&app, &world, &person)
            .await
            .unwrap();
        let all = been.suggest(&world, &person).into_iter();
        all.map(|(e, _)| e.title.clone()).collect::<Vec<_>>()
    };
    // Whoever is on stage comes before the same place.
    assert_eq!(suggests().await, ["Lesung mit Ada", "Lesekreis"]);
    post(&app, &format!("/event/{was}/gesehen"), "value=nicht").await;
    assert!(suggests().await.is_empty());
}
