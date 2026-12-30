//! What hangs on the wall: what is new and what is still open.

use super::*;
use happenings_core::EventCandidate;

async fn venue(app: &App, id: &str, titles: &[(&str, i64)]) {
    let venue = happenings_store::Venue {
        id: id.into(),
        name: id.to_uppercase(),
        ..Default::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let url = format!("https://{id}.example");
    let c = app.store.add_channel(id, &url, "web", 72).await.unwrap();
    for (title, days) in titles {
        let start = Utc::now() + Duration::days(*days);
        let e = EventCandidate::new(*title, start);
        app.store.observe(c, id, &e).await.unwrap();
    }
}

#[tokio::test]
async fn what_is_decided_leaves_the_wall() {
    let app = app(|_| {}).await;
    started(&app).await;
    venue(
        &app,
        "hof",
        &[("Chorprobe", 1), ("Lesekreis", 2), ("Tanztee", 3)],
    )
    .await;
    post(&app, "/event/1/antwort", "answer=yes").await;
    post(&app, "/event/2/antwort", "answer=maybe").await;
    for path in ["/", "/?ansicht=liste"] {
        let page = open(&app, path).await.body;
        assert!(page.contains("Tanztee"), "{path}");
        assert!(!page.contains("Chorprobe"), "{path}");
        assert!(!page.contains("Lesekreis"), "{path}");
    }
    for path in ["/?ansicht=kalender", "/dabei"] {
        let page = open(&app, path).await.body;
        assert!(
            page.contains("Chorprobe") && page.contains("Lesekreis"),
            "{path}"
        );
    }
}

#[tokio::test]
async fn the_wall_goes_by_days_and_no_day_papers_over_the_others() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let club = [
        "Amsel", "Drossel", "Fink", "Star", "Meise", "Specht", "Eule",
    ];
    let nights: Vec<(&str, i64)> = club.iter().map(|t| (*t, 2)).collect();
    venue(&app, "club", &nights).await;
    venue(&app, "buch", &[("Lesung", 3), ("Gespräch", 4)]).await;
    venue(&app, "kino", &[("Kurzfilme", 5), ("Matinee", 60)]).await;
    app.store
        .set_follow(me, "venue", "club", true)
        .await
        .unwrap();
    app.store
        .set_follow(me, "venue", "kino", true)
        .await
        .unwrap();
    let page = open(&app, "/").await.body;
    let (wall, rest) = page.split_once("Außerdem").unwrap();
    for title in ["Lesung", "Gespräch", "Kurzfilme"] {
        assert!(wall.contains(title), "{title}");
    }
    assert!(!wall.contains("Matinee") && rest.contains("Matinee"));
    // Seven on one evening: four hang, the others are one tap away.
    let hang = |page: &str| {
        club.iter()
            .filter(|t| page.contains(&format!("Ja: {t}\"")))
            .count()
    };
    assert!(hang(wall) == 4 && wall.contains("noch 3") && hang(rest) == 3);
    let at = |title: &str| wall.find(&format!("Ja: {title}")).unwrap();
    assert!(at("Lesung") < at("Gespräch") && at("Gespräch") < at("Kurzfilme"));
    assert!(
        !wall.contains(r#"data-size="a4""#),
        "all have the same size"
    );
    let tag = (Utc::now() + Duration::days(2)).with_timezone(&app.config.tz);
    let day = open(&app, &format!("/?tag={}", tag.format("%Y-%m-%d"))).await;
    assert_eq!(hang(day.body.split("Außerdem").next().unwrap()), 7);
    assert!(!wall.contains("hp-new"), "at first everything is new");
}

#[tokio::test]
async fn a_row_takes_every_answer_and_says_where_and_why() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    venue(&app, "hof", &[("Chorprobe", 1), ("Tanztee", 3)]).await;
    app.store
        .set_follow(me, "venue", "hof", true)
        .await
        .unwrap();
    let list = open(&app, "/?ansicht=liste").await.body;
    for answer in ["yes", "maybe", "no"] {
        assert!(list.contains(&format!(r#"name="answer" value="{answer}""#)));
    }
    assert!(list.contains("<strong>HOF</strong>") && list.contains("Du folgst HOF"));
    // On its own page both would be said in every row.
    let own = open(&app, "/ort/hof").await.body;
    assert!(own.contains("Tanztee"));
    assert!(!own.contains("<strong>HOF</strong>") && !own.contains("Du folgst HOF"));
}

#[tokio::test]
async fn the_back_of_a_poster_helps_to_decide() {
    let app = app(|_| {}).await;
    started(&app).await;
    venue(&app, "hof", &[("Chorprobe", 2), ("Tanztee", 9)]).await;
    venue(&app, "kino", &[("Kurzfilme", 2)]).await;
    let path = "/entdecken?rueckseite=1";
    let back = |page: String| page.split_once("disc-about").unwrap().1.to_owned();
    let before = back(open(&app, path).await.body);
    assert!(before.contains("In 2 Tagen") && before.contains("Quelle: "));
    let there = before.split_once("Dort kommt auch").unwrap().1;
    assert!(there.contains("Tanztee"));
    assert!(!before.contains("hast du schon was"));
    // Something else on that day counts once they said yes to it.
    post(&app, "/event/3/antwort", "answer=yes").await;
    let after = back(open(&app, path).await.body);
    let (_, day) = after.split_once("hast du schon was").unwrap();
    assert!(day.contains("Kurzfilme") && day.contains("Dabei"));
}

#[tokio::test]
async fn an_event_says_what_kind_of_art_it_is_in_its_own_colours() {
    let app = app(|_| {}).await;
    started(&app).await;
    venue(&app, "hof", &[("Tanztee", 2)]).await;
    let c = app.store.channels().await.unwrap()[0].id;
    let mut e = EventCandidate::new("Farbe bekennen", Utc::now() + Duration::days(3));
    e.schema_type = happenings_core::SchemaType::ExhibitionEvent;
    e.description = Some("Gemälde und Holzschnitte aus der Sammlung.".into());
    app.store.observe(c, "hof", &e).await.unwrap();
    let look = ("#0b3d91", Some("#ffffff"), Some("serif"));
    app.store.dress_event(2, Some(look), None).await.unwrap();
    for path in ["/event/2", "/entdecken?rueckseite=2"] {
        let page = open(&app, path).await.body;
        assert!(
            page.contains("<li>Malerei</li><li>Holzschnitt</li>"),
            "{path}"
        );
    }
    let page = open(&app, "/event/2").await.body;
    assert!(page.contains("--wall:#0b3d91"));
    assert!(!open(&app, "/event/1").await.body.contains("<li>Malerei"));
}
