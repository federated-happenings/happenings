//! Circles and events only they see (issue 47).

use super::*;

async fn person<'a>(app: &'a App, name: &str) -> (Browser<'a>, i64) {
    let made = app.store.create_profile(name, false).await.unwrap();
    let mut who = Browser::new(app);
    who.open(&format!("/p/{}", made.secret)).await;
    who.post("/start", "section=kalender").await;
    (who, made.id)
}

fn party(who: &str, title: &str, day: i64) -> String {
    let date = (Utc::now() + Duration::days(day)).format("%Y-%m-%d");
    format!("wer={who}&title={title}&date={date}&time=19:00&venue=Bei+Ben&address=Gartenweg+3&city=Haan")
}

#[tokio::test]
async fn an_event_for_a_circle() {
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let mut anna = Browser::new(&app);
    anna.post("/login", "token=geheim").await;
    anna.post("/start", "section=kalender").await;
    let (mut ben, b) = person(&app, "Ben").await;
    let (mut cleo, c) = person(&app, "Cleo").await;

    let circle = ben.post("/kreise", "name=Stammtisch").await.location;
    let id = circle.trim_start_matches("/kreise/").to_owned();
    let page = ben.open(&circle).await.body;
    let start = page.find("/kreise/beitreten/").unwrap();
    let link = page[start..].split('"').next().unwrap().to_owned();

    // Joining is asked first. Members cannot invite or remove.
    assert!(cleo.open(&link).await.body.contains("Ben lädt dich"));
    assert_eq!(cleo.open(&circle).await.status, StatusCode::NOT_FOUND);
    assert_eq!(cleo.post(&link, "").await.location, circle);
    assert!(!cleo.open(&circle).await.body.contains("/kreise/beitreten/"));
    for what in ["aufloesen", "neuer-link", &format!("entfernen&id={b}")] {
        let no = cleo.post(&circle, &format!("was={what}")).await;
        assert_eq!(no.status, StatusCode::UNPROCESSABLE_ENTITY, "{what}");
    }

    // A member who is no curator speaks to the circle, but to no other one.
    let form = party(&format!("kreis-{id}"), "Grillen", 5);
    let event = ben.post("/neu", &form).await.location;
    let elsewhere = anna.post("/neu", &form).await;
    assert_eq!(elsewhere.status, StatusCode::NOT_FOUND);

    let strip = "für „Stammtisch“";
    assert!(cleo.open("/").await.body.contains(strip));
    let page = cleo.open(&event).await.body;
    assert!(page.contains("Nur der Kreis „Stammtisch“ sieht dieses Event"));
    assert!(page.contains("Gartenweg 3") && !page.contains("/bearbeiten"));
    assert!(ben.open(&circle).await.body.contains("Grillen"));

    // Not even whoever runs the instance sees it.
    for path in [&*event, &format!("{event}/bild.png"), &circle] {
        assert_eq!(anna.open(path).await.status, StatusCode::NOT_FOUND);
    }
    for path in ["/", "/orte", "/suche?q=grillen", "/jobs", "/api/v1/events"] {
        let page = anna.open(path).await.body;
        assert!(
            !page.contains("Grillen") && !page.contains("Bei Ben"),
            "{path}"
        );
    }
    assert!(app
        .store
        .shared_events(Utc::now())
        .await
        .unwrap()
        .is_empty());

    cleo.post(&format!("{event}/antwort"), "answer=yes").await;
    assert!(ben.open(&event).await.body.contains("Cleo geht hin"));
    assert!(!cleo.open("/").await.body.contains(strip));

    // Changing something small keeps the answers.
    let form = party(&format!("kreis-{id}"), "Grillen+am+See", 5);
    let edit = format!("{event}/bearbeiten");
    ben.post(&edit, &form).await;
    assert!(ben.open(&event).await.body.contains("Cleo geht hin"));
    assert!(ben
        .open(&edit)
        .await
        .body
        .contains(&format!("value=\"kreis-{id}\" checked")));

    // Kept to themselves after all: it is gone for Cleo, also from her list.
    ben.post(&edit, &party("ich", "Grillen+am+See", 5)).await;
    assert_eq!(cleo.open(&event).await.status, StatusCode::NOT_FOUND);
    assert!(app.store.answers(c).await.unwrap().is_empty());

    // Removed, the old link does not help.
    ben.post(&circle, &format!("was=entfernen&id={c}")).await;
    assert_eq!(cleo.open(&circle).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        cleo.post(&link, "").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}
