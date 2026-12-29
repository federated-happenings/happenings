//! "Dein Wochenende": what fits around what somebody said yes to.

use super::*;
use chrono::{Days, NaiveDate};
use happenings_core::{weekend, EventCandidate, SchemaType};
use happenings_store::Venue;

const NEXT: &str = "/wochenende?wann=naechstes";

/// Friday of the next weekend but one, so that no day of it is over.
fn friday(app: &App) -> NaiveDate {
    weekend::friday(Utc::now().with_timezone(&app.config.tz).date_naive()) + Days::new(7)
}

async fn hall(app: &App) -> i64 {
    let venue = Venue {
        id: "hof".into(),
        name: "Hof".into(),
        ..Venue::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let hours = Some("Sa 11:00-18:00");
    app.store.set_hours("hof", hours).await.unwrap();
    let url = "https://hof.example";
    app.store.add_channel("hof", url, "web", 72).await.unwrap()
}

/// `day` 0 is Friday, local time.
async fn event(app: &App, channel: i64, title: &str, day: u64, hour: u32, hours: i64) -> i64 {
    let at = (friday(app) + Days::new(day)).and_hms_opt(hour, 0, 0);
    let at = at.unwrap().and_local_timezone(app.config.tz).unwrap();
    let start = at.with_timezone(&Utc);
    let c = EventCandidate {
        end_date: Some(start + Duration::hours(hours)),
        schema_type: match hours > 36 {
            true => SchemaType::ExhibitionEvent,
            false => SchemaType::MusicEvent,
        },
        ..EventCandidate::new(title, start)
    };
    app.store.observe(channel, "hof", &c).await.unwrap();
    let all = app.store.upcoming(Utc::now()).await.unwrap();
    all.iter().find(|e| e.title == title).unwrap().id
}

async fn answer(app: &App, id: i64, answer: &str) {
    let form = format!("answer={answer}");
    post(app, &format!("/event/{id}/antwort"), &form).await;
}

#[tokio::test]
async fn suggestions_fit_around_what_is_settled() {
    let app = app(|_| {}).await;
    started(&app).await;
    let c = hall(&app).await;
    let mine = event(&app, c, "Mein Konzert", 1, 20, 3).await;
    answer(&app, mine, "yes").await;
    event(&app, c, "Gleichzeitig", 1, 21, 2).await;
    event(&app, c, "Reicht hinein", 1, 15, 6).await;
    event(&app, c, "Nachmittags", 1, 14, 2).await;
    event(&app, c, "Freitagabend", 0, 20, 3).await;
    event(&app, c, "Montag", 3, 20, 3).await;

    let page = open(&app, NEXT).await.body;
    for there in ["Mein Konzert", "Nachmittags", "Freitagabend", "Sonntag"] {
        assert!(page.contains(there), "{there}");
    }
    for not in ["Gleichzeitig", "Reicht hinein", "Montag"] {
        assert!(!page.contains(not), "{not}");
    }
    assert!(page.contains("Hier passt gerade nichts"));
}

#[tokio::test]
async fn something_else_comes_after_passing_over_or_saying_no() {
    let app = app(|_| {}).await;
    started(&app).await;
    let c = hall(&app).await;
    let a = event(&app, c, "Erster Abend", 0, 20, 3).await;
    let b = event(&app, c, "Zweiter Abend", 0, 21, 3).await;
    assert!(open(&app, NEXT).await.body.contains("Erster Abend"));

    let page = open(&app, &format!("{NEXT}&ohne={a}")).await.body;
    assert!(!page.contains("Erster Abend") && page.contains("Zweiter Abend"));
    assert!(page.contains(&format!("ohne={a},{b}")) && page.contains("Von vorn"));
    // Nonsense in the address does no harm.
    let page = open(&app, &format!("{NEXT}&ohne=x,,-1")).await;
    assert_eq!(page.status, StatusCode::OK);

    answer(&app, a, "no").await;
    let page = open(&app, NEXT).await.body;
    assert!(!page.contains("Erster Abend") && page.contains("Zweiter Abend"));
}

#[tokio::test]
async fn a_free_afternoon_gets_an_exhibition_that_is_open() {
    let app = app(|_| {}).await;
    started(&app).await;
    let c = hall(&app).await;
    event(&app, c, "Bilder", 0, 0, 24 * 20).await;
    let page = open(&app, NEXT).await.body;
    // Closed on Sundays, and once is enough.
    let (saturday, sunday) = page.split_once("Sonntag").unwrap();
    assert!(saturday.contains("Bilder") && saturday.contains("Offen 11 bis 18 Uhr"));
    assert!(!sunday.contains("Bilder"));
}

#[tokio::test]
async fn where_a_friend_goes_comes_first_if_they_let_us_know() {
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let (mut anna, mut ben, _, b) = friends::two(&app).await;
    let c = hall(&app).await;
    event(&app, c, "Früher Abend", 0, 19, 2).await;
    let hers = event(&app, c, "Annas Abend", 0, 20, 3).await;
    let clash = event(&app, c, "Annas Samstag", 1, 20, 3).await;
    let his = event(&app, c, "Bens Samstag", 1, 21, 3).await;
    for id in [hers, clash] {
        anna.post(&format!("/event/{id}/antwort"), "answer=yes")
            .await;
    }
    ben.post(&format!("/event/{his}/antwort"), "answer=yes")
        .await;
    let to = friends::link(&mut anna).await;
    ben.post(&to, "").await;
    let page = ben.open(NEXT).await.body;
    assert!(page.contains("Früher Abend") && !page.contains("Anna"));

    anna.post("/freunde", &format!("id={b}&was=teilen")).await;
    let page = ben.open(NEXT).await.body;
    let (plan, others) = page.split_once("Da gehen deine Leute hin").unwrap();
    assert!(plan.contains("Annas Abend") && !plan.contains("Früher Abend"));
    assert!(plan.contains("Bens Samstag") && !plan.contains("Annas Samstag"));
    // It clashes with his own, but he should know.
    assert!(others.contains("Annas Samstag") && !others.contains("Annas Abend"));
}
