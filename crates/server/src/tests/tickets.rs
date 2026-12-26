//! Tickets somebody has or still needs (issue 86).

use super::*;
use happenings_core::EventCandidate;

#[tokio::test]
async fn a_bought_ticket_is_a_yes_and_stays() {
    let app = app(|_| {}).await;
    started(&app).await;
    let hof = happenings_store::Venue {
        id: "hof".into(),
        name: "Hof".into(),
        ..Default::default()
    };
    app.store.save_venue(&hof).await.unwrap();
    let url = "https://hof.example";
    let c = app.store.add_channel("hof", url, "web", 72).await.unwrap();
    let mut paid = EventCandidate::new("Konzert", Utc::now() + Duration::days(4));
    paid.source_uid = Some("1".into());
    paid.price = Some("12 €".into());
    let mut free = EventCandidate::new("Lesung", Utc::now() + Duration::days(5));
    free.price = Some("frei".into());
    app.store.observe(c, "hof", &paid).await.unwrap();
    app.store.observe(c, "hof", &free).await.unwrap();

    let ask = "Ticket schon gekauft";
    assert!(open(&app, "/event/1").await.body.contains(ask));
    assert!(!open(&app, "/event/2").await.body.contains(ask));
    post(&app, "/event/1/antwort", "answer=yes").await;
    assert!(open(&app, "/dabei")
        .await
        .body
        .contains("Ticket fehlt noch"));
    post(&app, "/event/1/antwort", "answer=open").await;
    post(&app, "/event/1/ticket", "on=1").await;
    let page = open(&app, "/dabei").await.body;
    assert!(page.contains("Konzert") && page.contains("Ticket da"));

    // Another day is still the same ticket.
    paid.start_date += Duration::days(1);
    app.store.observe(c, "hof", &paid).await.unwrap();
    let page = open(&app, "/event/1").await.body;
    assert!(page.contains("Du hast ein Ticket"));
    post(&app, "/event/1/ticket", "").await;
    assert!(open(&app, "/event/1").await.body.contains(ask));
}
