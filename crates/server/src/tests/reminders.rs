//! Nothing missed (issues 37 and 38): exhibitions that close, sales, new dates of artists.

use super::*;
use crate::reminders::{self, Reminder};
use chrono::Timelike;
use happenings_core::{EventCandidate, Sale, SchemaType};

/// Ten in the morning here, so that nobody is asleep.
fn morning(app: &App) -> chrono::DateTime<Utc> {
    let now = Utc::now();
    now + Duration::hours(10 - i64::from(now.with_timezone(&app.config.tz).hour()))
}

/// A museum with one exhibition that closes in ten days and one that stays, and a club.
async fn town(app: &App) -> i64 {
    let me = started(app).await;
    let venue = happenings_store::Venue {
        id: "haus".into(),
        name: "Haus".into(),
        city: "Wuppertal".into(),
        ..Default::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let url = "https://haus.example";
    let c = app.store.add_channel("haus", url, "web", 72).await.unwrap();
    for (title, days) in [("Alte Farben", 10), ("Neue Farben", 90)] {
        let mut e = EventCandidate::new(title, Utc::now() - Duration::days(40));
        // Midnight, as other instances may still say it.
        let last = Utc::now().with_timezone(&app.config.tz).date_naive() + Duration::days(days);
        let last = last.and_hms_opt(0, 0, 0).unwrap();
        e.end_date = last
            .and_local_timezone(app.config.tz)
            .earliest()
            .map(|t| t.to_utc());
        e.schema_type = SchemaType::ExhibitionEvent;
        app.store.observe(c, "haus", &e).await.unwrap();
    }
    let mut night = EventCandidate::new("Lange Nacht", Utc::now() + Duration::days(60));
    night.performers = vec!["Ada Umspann".into()];
    night.sales = vec![Sale {
        start: morning(app) + Duration::hours(30),
        ..Sale::default()
    }];
    app.store.observe(c, "haus", &night).await.unwrap();
    me
}

async fn due(app: &App, now: chrono::DateTime<Utc>) -> Vec<Reminder> {
    let me = app.store.owner().await.unwrap().unwrap();
    reminders::due(app, &me, now).await.unwrap()
}

#[tokio::test]
async fn an_exhibition_somebody_wants_to_see_closes() {
    let app = app(|_| {}).await;
    let me = town(&app).await;
    let now = morning(&app);
    assert!(due(&app, now).await.is_empty(), "nobody asked for it");
    for id in [1, 2] {
        post(&app, &format!("/event/{id}/antwort"), "answer=yes").await;
    }
    let all = due(&app, now).await;
    assert_eq!((all.len(), all[0].event), (1, 1));
    assert!(all[0].text.starts_with("Alte Farben, Haus: Noch bis"));
    assert!(
        due(&app, now + Duration::hours(14)).await.is_empty(),
        "night"
    );
    let wall = open(&app, "/").await.body;
    assert!(wall.contains("Alte Farben: Noch bis") && !wall.contains("Neue Farben: Noch"));

    let page = open(&app, "/dabei").await.body;
    let feed = &page[page.find("/feeds/").unwrap()..];
    let calendar = open(&app, &feed[..feed.find(".ics").unwrap() + 4])
        .await
        .body
        .replace("\r\n ", "");
    assert!(calendar.contains("UID:closing-1@") && calendar.contains("UID:closing-2@"));

    // The last day is the same everywhere, and the first after it ends the entry.
    let tz = app.config.tz;
    let last = app.store.event(1).await.unwrap().unwrap();
    let last = reminders::last_day(&last, tz);
    let after = (last + Duration::days(1)).format("%Y%m%d");
    assert!(calendar.contains(&format!("DTEND;VALUE=DATE:{after}")));

    // Without mail there is the same switch, and it is for the wall and the calendar.
    let settings = open(&app, "/einstellungen/kalender").await.body;
    assert!(settings.contains(r#"name="remind" checked"#) && !settings.contains("invite_to"));
    post(&app, "/einstellungen/kalender", "").await;
    assert!(!open(&app, "/").await.body.contains("Alte Farben: Noch"));
    let path = &feed[..feed.find(".ics").unwrap() + 4];
    let quiet = open(&app, path).await.body;
    assert!(quiet.contains("UID:event-1@") && !quiet.contains("UID:closing-"));
    post(&app, "/einstellungen/kalender", "remind=on").await;
    assert!(open(&app, "/").await.body.contains("Alte Farben: Noch"));

    app.store.remind(me, 1, &all[0].what, now).await.unwrap();
    assert!(due(&app, now + Duration::days(1)).await.is_empty(), "once");
    post(&app, "/event/1/gesehen", "value=ja").await;
    assert!(!open(&app, "/").await.body.contains("Alte Farben: Noch"));
}

#[tokio::test]
async fn an_artist_they_follow_has_a_new_date_and_tickets() {
    let app = app(|_| {}).await;
    let me = town(&app).await;
    let now = morning(&app);
    let ada = app.store.event(3).await.unwrap().unwrap().artists[0]
        .id
        .to_string();
    let follow = app.store.set_follow(me, "artist", &ada, true);
    follow.await.unwrap();
    let all = due(&app, now).await;
    let what: Vec<_> = all
        .iter()
        .map(|r| r.what.split(':').next().unwrap())
        .collect();
    assert_eq!(what, ["sale", "artist"]);
    assert!(all[1].text.starts_with("Neuer Termin von Ada Umspann: "));
    assert!(all[1].text.ends_with("Haus, Wuppertal."));

    // One mail a day, and nothing after a no.
    app.store.remind(me, 3, &all[1].what, now).await.unwrap();
    assert!(due(&app, now + Duration::hours(3)).await.is_empty());
    assert_eq!(due(&app, now + Duration::hours(24)).await.len(), 1);
    post(&app, "/event/3/antwort", "answer=no").await;
    assert!(due(&app, now + Duration::hours(24)).await.is_empty());
}

#[tokio::test]
async fn one_mail_says_it_and_can_be_switched_off() {
    let (smtp, mails) = post_office().await;
    let app = app(|c| {
        c.smtp_url = Some(smtp);
        c.mail_from = Some("happenings@instanz.example".into());
    })
    .await;
    let me = town(&app).await;
    let mut settings = app.store.owner().await.unwrap().unwrap().settings;
    settings.invite_to = "ich@kalender.example".into();
    app.store.save_settings(me, &settings).await.unwrap();
    post(&app, "/event/1/antwort", "answer=yes").await;
    let now = morning(&app);
    reminders::round(&app, now).await.unwrap();
    reminders::round(&app, now + Duration::days(1))
        .await
        .unwrap();
    let sent = mails.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("Alte Farben") && sent[0].contains("/event/1"));

    let form = "invite_to=ich@kalender.example&weekly_cap=5";
    post(&app, "/einstellungen/kalender", form).await;
    post(&app, "/event/3/antwort", "answer=yes").await;
    assert!(due(&app, now + Duration::days(1)).await.is_empty());
}
