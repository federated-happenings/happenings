//! The wall hangs what somebody follows, and nothing else.

use super::*;
use happenings_core::EventCandidate;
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
    // What is on nearby is one step away.
    let page = open(&app, "/entdecken").await.body;
    assert!(page.contains("Kellerkonzert") && page.contains("Lesekreis"));
    assert!(!page.contains("Fakten live"));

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
