//! Friends and who sees where somebody goes (issue 48).

use super::*;
use happenings_core::EventCandidate;
use happenings_store::Venue;

/// Anna runs the instance, Ben is a member. Both have finished the first start.
pub(super) async fn two(app: &App) -> (Browser<'_>, Browser<'_>, i64, i64) {
    let mut anna = Browser::new(app);
    anna.post("/login", "token=geheim").await;
    anna.post("/start", "section=kalender").await;
    let made = app.store.create_profile("Ben", false).await.unwrap();
    let mut ben = Browser::new(app);
    ben.open(&format!("/p/{}", made.secret)).await;
    ben.post("/start", "section=kalender").await;
    let owner = app.store.owner().await.unwrap().unwrap().id;
    app.store.rename_profile(owner, "Anna").await.unwrap();
    (anna, ben, owner, made.id)
}

/// The link of somebody, as it stands on their page.
pub(super) async fn link(who: &mut Browser<'_>) -> String {
    let page = who.open("/freunde").await.body;
    let start = page.find("/freunde/").unwrap();
    let mut links = page[start..].split('"').filter(|p| p.contains("/freunde/"));
    let own = links.find(|p| !p.contains("findbar")).unwrap();
    own[own.find("/freunde/").unwrap()..].to_owned()
}

async fn concert(app: &App) -> i64 {
    let venue = Venue {
        id: "hof".into(),
        name: "Hof".into(),
        ..Venue::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let url = "https://hof.example";
    let c = app.store.add_channel("hof", url, "web", 72).await.unwrap();
    let e = EventCandidate::new("Hinterhof-Session", Utc::now() + Duration::days(3));
    app.store.observe(c, "hof", &e).await.unwrap();
    app.store.upcoming(Utc::now()).await.unwrap()[0].id
}

#[tokio::test]
async fn a_friend_sees_a_yes_only_after_a_yes() {
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let (mut anna, mut ben, a, b) = two(&app).await;
    let id = concert(&app).await;
    let event = format!("/event/{id}");
    anna.post(&format!("{event}/antwort"), "answer=yes").await;
    let hers = "Anna geht hin";

    let to = link(&mut anna).await;
    assert!(ben.open(&to).await.body.contains("Anfragen"));
    ben.post(&to, "").await;
    assert!(ben.open("/freunde").await.body.contains("Angefragt"));
    for path in ["/", "/dabei", &event, "/?ansicht=liste"] {
        assert!(!ben.open(path).await.body.contains(hers), "{path}");
    }

    // Nobody can answer for her.
    ben.post("/freunde", &format!("id={a}&was=teilen")).await;
    assert!(!ben.open(&event).await.body.contains(hers));

    let wall = anna.open("/").await.body;
    assert!(wall.contains("Ben möchte Zusagen mit dir teilen"));
    // Neither does Anna see him before she agrees.
    ben.post(&format!("{event}/antwort"), "answer=yes").await;
    assert!(!anna.open(&event).await.body.contains("Ben geht hin"));
    ben.post(&format!("{event}/antwort"), "answer=open").await;
    anna.post("/freunde", &format!("id={b}&was=teilen")).await;
    for path in ["/", "/dabei", &event, "/?ansicht=liste"] {
        assert!(ben.open(path).await.body.contains(hers), "{path}");
    }
    // It goes both ways.
    ben.post(&format!("{event}/antwort"), "answer=yes").await;
    assert!(ben.open("/dabei").await.body.contains("mit Anna"));
    assert!(anna.open(&event).await.body.contains("Ben geht hin"));

    // One event stays with her.
    let page = anna.open(&event).await.body;
    assert!(page.contains("sehen das: Ben") && page.contains("Für mich behalten"));
    anna.post(&format!("{event}/fuer-mich"), "on=1").await;
    assert!(anna.open(&event).await.body.contains("bleibt unter dir"));
    assert!(!ben.open(&event).await.body.contains(hers));
    anna.post(&format!("{event}/fuer-mich"), "on=0").await;
    assert!(ben.open(&event).await.body.contains(hers));

    // Ended for both, and Ben is not told.
    anna.post("/freunde", &format!("id={b}&was=nein")).await;
    assert!(!anna.open(&event).await.body.contains("Ben geht hin"));
    assert!(!ben.open(&event).await.body.contains(hers));
    assert!(ben.open("/freunde").await.body.contains("Angefragt"));
    assert!(!anna.open("/").await.body.contains("möchte Zusagen"));
}

#[tokio::test]
async fn the_wall_begins_with_where_friends_go() {
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let (mut anna, mut ben, a, b) = two(&app).await;
    concert(&app).await;
    let titles = ["Amsel", "Drossel", "Fink", "Star", "Meise"];
    let c = app.store.channels().await.unwrap()[0].id;
    for (i, title) in titles.iter().enumerate() {
        let e = EventCandidate::new(*title, Utc::now() + Duration::days(4 + i as i64));
        app.store.observe(c, "hof", &e).await.unwrap();
    }
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    let id = |title: &str| all.iter().find(|e| e.title == title).unwrap().id;
    let head = "Da gehen deine Leute hin";
    for title in ["Star", "Amsel"] {
        let yes = format!("/event/{}/antwort", id(title));
        anna.post(&yes, "answer=yes").await;
    }
    assert!(!ben.open("/").await.body.contains(head));
    app.store.befriend(b, a).await.unwrap();
    assert!(!ben.open("/").await.body.contains(head), "only both ways");
    app.store.befriend(a, b).await.unwrap();

    let page = ben.open("/").await.body;
    let (theirs, wall) = page
        .split_once(head)
        .unwrap()
        .1
        .split_once("</section>")
        .unwrap();
    let at = |title| theirs.find(title).unwrap();
    assert!(at("Amsel") < at("Star") && theirs.contains("Anna geht hin"));
    assert!(!theirs.contains("Fink") && wall.contains("Fink"));
    assert!(!wall.contains("Amsel"), "each event has one place");
    assert!(!theirs.contains("Alle ansehen"));
    // Whoever looks for something finds it where it always was.
    for path in ["/?wann=naechstes", "/?ansicht=liste", "/?ansicht=kalender"] {
        assert!(!ben.open(path).await.body.contains(head), "{path}");
    }

    // Three are enough, and what Ben has answered is no news.
    for title in ["Drossel", "Meise"] {
        let yes = format!("/event/{}/antwort", id(title));
        anna.post(&yes, "answer=yes").await;
    }
    let page = ben.open("/").await.body;
    let (theirs, wall) = page
        .split_once(head)
        .unwrap()
        .1
        .split_once("</section>")
        .unwrap();
    assert!(theirs.contains("Alle ansehen") && !theirs.contains("Meise"));
    assert!(wall.contains("Meise"));
    ben.post(&format!("/event/{}/antwort", id("Amsel")), "answer=no")
        .await;
    let page = ben.open("/").await.body;
    let theirs = page
        .split_once(head)
        .unwrap()
        .1
        .split_once("</section>")
        .unwrap()
        .0;
    assert!(!theirs.contains("Amsel") && theirs.contains("Meise"));
}

#[tokio::test]
async fn nobody_is_found_who_does_not_want_to() {
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let (mut anna, mut ben, a, b) = two(&app).await;
    assert!(!ben.open("/freunde").await.body.contains("Anna"));
    let ask = format!("id={a}&was=teilen");
    let answer = ben.post("/freunde", &ask).await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    let wrong = ben.open("/freunde/0123456789ab").await;
    assert_eq!(wrong.status, StatusCode::NOT_FOUND);

    let hidden = ben.post("/freunde/suchen", "wen=Anna").await;
    assert_eq!(hidden.status, StatusCode::UNPROCESSABLE_ENTITY);
    anna.post("/freunde/findbar", "findbar=1").await;
    // No list and no numbers, only the whole name.
    assert!(!ben.open("/freunde").await.body.contains("Anna"));
    let answer = ben.post("/freunde", &ask).await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    let part = ben.post("/freunde/suchen", "wen=Ann").await;
    assert_eq!(part.status, StatusCode::UNPROCESSABLE_ENTITY);
    let to = ben.post("/freunde/suchen", "wen=+anna").await.location;
    assert!(ben.open(&to).await.body.contains("Anfragen"));
    ben.post(&to, "").await;
    assert!(app.store.friends(a).await.unwrap()[0].asks());

    // Asking somebody who has asked is a yes.
    let to = link(&mut ben).await;
    anna.post(&to, "").await;
    assert!(app.store.friends(b).await.unwrap()[0].together());
    // Her own link leads home.
    let to = link(&mut anna).await;
    assert_eq!(anna.open(&to).await.location, "/freunde");
}

#[tokio::test]
async fn a_number_without_names() {
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let (mut anna, mut ben, a, b) = two(&app).await;
    let id = concert(&app).await;
    let event = format!("/event/{id}");
    let hint = "Dein Ja zählt ohne Namen mit";
    assert!(anna.open("/").await.body.contains(hint));
    anna.post("/freunde/mitzaehlen", "wand=1&zaehlen=1").await;
    assert!(!anna.open("/").await.body.contains(hint));

    let mut others = Vec::new();
    for i in 0..6 {
        let made = app.store.create_profile(&format!("Gast{i}"), false).await;
        others.push(made.unwrap().id);
    }
    let answer = |who: i64, a: Answer| app.store.answer(who, id, a, "web");
    for (i, who) in others.iter().enumerate() {
        let said = if i < 3 { Answer::Yes } else { Answer::No };
        answer(*who, said).await.unwrap();
    }
    answer(b, Answer::Yes).await.unwrap();
    let day = |d| chrono::NaiveDate::from_ymd_opt(2027, 1, d).unwrap();
    assert!(!anna.open(&event).await.body.contains("gehen hin"));
    app.store.count_heads(day(1)).await.unwrap();
    for path in ["/", &event, "/?ansicht=liste"] {
        let page = anna.open(path).await.body;
        assert!(page.contains("4 gehen hin"), "{path}");
        assert!(!page.contains("Gast") && !page.contains("Ben"), "{path}");
    }
    // Ben is one of them and reads about the others.
    let page = ben.open(&event).await.body;
    assert!(page.contains("3 gehen hin") && page.contains("ohne Namen mit"));

    app.store.befriend(b, a).await.unwrap();
    app.store.befriend(a, b).await.unwrap();
    let page = anna.open(&event).await.body;
    assert!(page.contains("4 gehen hin") && page.contains("Jemand von deinen Leuten geht hin"));
    assert!(!page.contains("Ben geht hin") && !page.contains("weitere"));
    let page = anna.open("/dabei").await.body;
    assert!(page.contains("Ben geht hin"), "here friends have names");

    ben.post("/freunde/mitzaehlen", "").await;
    assert!(!ben.open("/").await.body.contains(hint));
    app.store.show_to(b, a, false).await.unwrap();
    assert!(anna.open(&event).await.body.contains("3 gehen hin"));
    // The switch is about the number. Keeping an event to oneself needs nobody who would see it.
    assert!(!ben.open(&event).await.body.contains("Für mich behalten"));
    assert!(anna.open(&event).await.body.contains("Für mich behalten"));
}
