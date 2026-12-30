//! Following what comes again and again (ADR 0054).

use super::*;
use happenings_core::{EventCandidate, Visibility};

/// A hall with four evenings of one series and two others, and who looks at it.
async fn hall(app: &App) -> (i64, i64) {
    let me = started(app).await;
    let hall = happenings_store::Venue {
        id: "halle".into(),
        name: "Halle".into(),
        ..Default::default()
    };
    app.store.save_venue(&hall).await.unwrap();
    let url = "https://halle.example/";
    let channel = app.store.add_channel("halle", url, "web", 72);
    let channel = channel.await.unwrap();
    for (title, day) in [
        ("Übergang Nord: Ada", 7),
        ("Übergang Nord: Bo", 14),
        ("Übergang Nord #9", 21),
        ("Übergang Nord: Cem", 28),
        ("Lesekreis", 3),
        ("Flohmarkt", 4),
    ] {
        announce(app, channel, title, day).await;
    }
    crate::series::round(app).await.unwrap();
    (me, channel)
}

async fn announce(app: &App, channel: i64, title: &str, day: i64) {
    let who = title.split_once(": ").map(|t| t.1.to_owned());
    let c = EventCandidate {
        source_uid: Some(title.into()),
        performers: who.into_iter().collect(),
        ..EventCandidate::new(title, Utc::now() + Duration::days(day))
    };
    app.store.observe(channel, "halle", &c).await.unwrap();
}

const PAGE: &str = "/ort/halle/reihe/%C3%BCbergang-nord";

#[tokio::test]
async fn a_series_has_a_page_and_can_be_followed() {
    let app = app(|_| {}).await;
    let (me, _) = hall(&app).await;
    let venue = open(&app, "/ort/halle").await.body;
    assert!(venue.contains(&format!("href=\"{PAGE}\"")), "{venue}");
    let page = open(&app, PAGE).await.body;
    assert!(page.contains("<h1>Übergang Nord</h1>") && page.contains("Jeden "));
    assert!(page.contains(">Cem</a>") && !page.contains("Flohmarkt"));
    assert!(open(&app, "/reihen").await.body.contains("Bald in deiner"));

    let to = post(&app, &format!("{PAGE}/folgen"), "on=1").await;
    assert_eq!(to.location, PAGE);
    let series = app.store.follows(me).await.unwrap().series;
    assert_eq!((series.len(), &*series[0].words), (1, "Übergang Nord"));
    let list = open(&app, "/reihen").await.body;
    assert!(list.contains("Du folgst 1") && !list.contains("Bald in deiner"));
    // The large sheet in Discover says why.
    let wall = open(&app, "/entdecken").await.body;
    assert!(wall.contains("Du folgst Übergang Nord."), "{wall}");
    let id = series[0].id;
    let events = app.store.upcoming(Utc::now()).await.unwrap();
    let ada = events.iter().find(|e| e.title.ends_with("Ada")).unwrap();
    let event = open(&app, &format!("/event/{}", ada.id)).await.body;
    assert!(event.contains(&format!("series:{id}")) && event.contains("Reihe, 4 Termine"));
    assert!(open(&app, "/suche?q=übergang").await.body.contains(PAGE));

    let feed = event_feed(&page);
    let feed = open(&app, &feed).await.body;
    assert_eq!(feed.matches("BEGIN:VEVENT").count(), 4, "{feed}");

    post(&app, &format!("{PAGE}/folgen"), "on=0").await;
    assert!(app.store.follows(me).await.unwrap().series.is_empty());
}

/// The path of the calendar on a page.
fn event_feed(page: &str) -> String {
    let from = page.find("/feeds/").unwrap();
    let rest = &page[from..];
    rest[..rest.find('"').unwrap()].to_owned()
}

#[tokio::test]
async fn words_between_names_do_not_hang_out_a_sign() {
    let app = app(|_| {}).await;
    let (_, channel) = hall(&app).await;
    for (day, title) in (8..).zip([
        "Dora feat. Eli",
        "Fee feat. Gil",
        "Hana feat. Ida",
        "Konzert Jo",
        "Konzert Kim",
        "Konzert Lou",
    ]) {
        announce(&app, channel, title, day).await;
    }
    crate::series::round(&app).await.unwrap();
    let list = open(&app, "/reihen").await.body;
    assert!(list.contains(PAGE));
    for none in ["feat", "konzert"] {
        assert!(!list.contains(&format!("/ort/halle/reihe/{none}")));
    }
}

#[tokio::test]
async fn a_part_of_a_longer_name_needs_dates_of_its_own() {
    let app = app(|_| {}).await;
    let (me, channel) = hall(&app).await;
    let choir = "\"Singen statt Zanken & Schweigen\" - Kellerchor für alle";
    for (day, title) in (8..).zip([
        choir,
        choir,
        choir,
        "Singen statt Zanken und Schweigen - Kellerchor für alle",
        "Kellerchor im Park",
        "Lange Klubnacht",
        "Lange Klubnacht",
        "Lange Klubnacht",
        "Klubnacht",
        "Klubnacht",
        "Klubnacht",
    ]) {
        let c = EventCandidate {
            source_uid: Some(format!("{title} {day}")),
            ..EventCandidate::new(title, Utc::now() + Duration::days(day))
        };
        app.store.observe(channel, "halle", &c).await.unwrap();
    }
    crate::series::round(&app).await.unwrap();
    let list = open(&app, "/reihen").await.body;
    let hangs = |words: &str| list.contains(&format!("/ort/halle/reihe/{words}\""));
    let name = "singen-statt-zanken-schweigen-kellerchor";
    assert!(hangs(name) && !hangs("kellerchor"), "{list}");
    assert!(hangs("lange-klubnacht") && hangs("klubnacht"), "{list}");
    assert!(!list.contains("zanken-und"), "one series, not two");
    let new = format!("/ort/halle/reihe/{name}");
    let page = open(&app, &new).await;
    assert!(
        page.body.contains("Schweigen&#34; - Kellerchor</h1>"),
        "{}",
        page.body
    );
    assert!(page.body.contains("Zanken &#38; Schweigen"));
    assert!(
        page.body.contains("Singen statt Zanken und Schweigen"),
        "all four dates"
    );
    // An address from before, with the "und", leads there, too. Followed once, not twice.
    let old = "/ort/halle/reihe/singen-statt-zanken-und-schweigen-kellerchor";
    for path in [old, &new] {
        post(&app, &format!("{path}/folgen"), "on=1").await;
        assert_eq!(app.store.follows(me).await.unwrap().series.len(), 1);
    }
    post(&app, &format!("{old}/folgen"), "on=0").await;
    assert!(app.store.follows(me).await.unwrap().series.is_empty());
}

#[tokio::test]
async fn following_and_hiding_exclude_each_other() {
    let app = app(|_| {}).await;
    let (me, _) = hall(&app).await;
    let hide = "venue=halle&words=%C3%9Cbergang+Nord";
    post(&app, "/ausblenden", hide).await;
    post(&app, &format!("{PAGE}/folgen"), "on=1").await;
    assert!(app.store.mutes(me).await.unwrap().is_empty());
    post(&app, "/ausblenden", hide).await;
    assert!(app.store.follows(me).await.unwrap().series.is_empty());
}

#[tokio::test]
async fn only_what_is_announced_there_is_a_series() {
    let app = app(|_| {}).await;
    let (me, _) = hall(&app).await;
    for gone in ["/ort/halle/reihe/disko", "/ort/nirgends/reihe/disko"] {
        assert_eq!(open(&app, gone).await.status, StatusCode::NOT_FOUND);
        let to = post(&app, &format!("{gone}/folgen"), "on=1").await;
        assert_eq!(to.status, StatusCode::NOT_FOUND);
    }
    // A private evening has no page for others.
    let secret = EventCandidate {
        visibility: Visibility::Private,
        ..EventCandidate::new("Geheimbund", Utc::now() + Duration::days(2))
    };
    app.store.enter(me, "halle", &secret).await.unwrap();
    let bo = app.store.create_profile("Bo", false).await.unwrap();
    let name = |who| pages::series::name(&app, who, "halle", "geheimbund");
    assert!(name(me).await.is_ok());
    assert!(name(bo.id).await.is_err());
}

#[tokio::test]
async fn a_new_date_is_told_once() {
    let app = app(|_| {}).await;
    let (me, channel) = hall(&app).await;
    post(&app, &format!("{PAGE}/folgen"), "on=1").await;
    let me = || async {
        let all = app.store.profiles().await.unwrap();
        all.into_iter().find(|p| p.id == me).unwrap()
    };
    let noon = Utc::now().date_naive().and_hms_opt(11, 0, 0).unwrap();
    let noon = noon.and_utc();
    let due = crate::reminders::due(&app, &me().await, noon)
        .await
        .unwrap();
    let told: Vec<&str> = due.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(due.len(), 1, "{told:?}");
    assert!(told[0].starts_with("Neuer Termin von Übergang Nord"));
    for r in &due {
        let p = me().await.id;
        app.store.remind(p, r.event, &r.what, noon).await.unwrap();
    }
    announce(&app, channel, "Übergang Nord: Dora", 35).await;
    let later = noon + Duration::days(1);
    let due = crate::reminders::due(&app, &me().await, later).await;
    assert!(due.unwrap().is_empty());
}
