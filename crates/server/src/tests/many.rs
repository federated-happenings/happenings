//! Many venues, most of which nobody reads (ADR 0052).

use super::*;
use crate::looks;
use happenings_core::EventCandidate;
use happenings_store::{Venue, TOUR};

fn venue(id: &str, name: &str, city: &str) -> Venue {
    Venue {
        id: id.into(),
        name: name.into(),
        city: city.into(),
        ..Venue::default()
    }
}

/// An evening somebody else told us about, such as a tour.
async fn told(app: &App, venue: &str, title: &str, who: &str) {
    let url = "https://tour.example/";
    let c = app.store.add_channel(venue, url, TOUR, 72).await.unwrap();
    let mut e = EventCandidate::new(title, Utc::now() + Duration::days(5));
    e.performers = vec![who.into()];
    app.store.observe(c, venue, &e).await.unwrap();
}

#[tokio::test]
async fn a_venue_nobody_reads_still_gets_its_looks_once() {
    let site = website(Arc::new(Mutex::new(feed(4)))).await;
    let app = app(|_| {}).await;
    started(&app).await;
    let at = |id: &str, url: String| Venue {
        url: Some(url),
        ..venue(id, id, "Wuppertal")
    };
    let save = |v: Venue| {
        let app = app.clone();
        async move { app.store.save_venue(&v).await.unwrap() }
    };
    save(at("hof", format!("{site}/"))).await;
    told(&app, "hof", "Abend", "Yuki Arai").await;
    looks::next(&app).await.unwrap();
    let v = app.store.venue("hof").await.unwrap().unwrap();
    assert!(v.paper.is_some() && v.mark.is_some(), "{v:?}");
    // Only its looks: neither its programme nor a channel of its own.
    assert_eq!(app.store.upcoming(Utc::now()).await.unwrap().len(), 1);
    assert!(app
        .store
        .channels()
        .await
        .unwrap()
        .iter()
        .all(|c| !c.is_own()));
    assert!(app.store.undressed(Utc::now()).await.unwrap().is_none());

    // Whoever takes the look away does not get it back.
    post(&app, "/ort/hof/aussehen", "paper=&ink=&from=reset").await;
    let later = Utc::now() + Duration::days(400);
    assert!(app.store.undressed(later).await.unwrap().is_none());

    // Robots stay out, platforms are not asked, and a logo two venues share is nobody's.
    save(at("geheim", format!("{site}/geheim/programm"))).await;
    save(at("profil", "https://www.instagram.com/hof".into())).await;
    save(at("saal", format!("{site}/"))).await;
    for _ in 0..3 {
        looks::next(&app).await.unwrap();
    }
    assert!(app.store.undressed(later).await.unwrap().is_none());
    for id in ["geheim", "profil"] {
        assert!(app.store.venue(id).await.unwrap().unwrap().paper.is_none());
    }
    let v = app.store.venue("saal").await.unwrap().unwrap();
    assert!(v.paper.is_some() && v.mark.is_none());

    // One that does not answer has another chance later.
    save(at("weg", "http://127.0.0.1:9/".into())).await;
    looks::next(&app).await.unwrap();
    assert!(app.store.undressed(Utc::now()).await.unwrap().is_none());
    let next = app.store.undressed(later).await.unwrap().unwrap();
    assert_eq!(next.id, "weg");
}

#[tokio::test]
async fn venues_with_fitting_events_are_offered_for_reading() {
    let site = website(Arc::new(Mutex::new(feed(4)))).await;
    let app = app(|_| {}).await;
    let me = started(&app).await;
    for (id, url) in [
        ("hof", Some(format!("{site}/"))),
        ("saal", None),
        ("bar", Some(site.clone() + "/leer")),
    ] {
        let v = Venue {
            url,
            ..venue(id, id, "Wuppertal")
        };
        app.store.save_venue(&v).await.unwrap();
    }
    told(&app, "hof", "Abend", "Yuki Arai").await;
    told(&app, "saal", "Morgen", "Yuki Arai").await;
    told(&app, "bar", "Mittag", "Niemand").await;
    assert!(!open(&app, "/orte")
        .await
        .body
        .contains("Ganzes Programm lesen?"));
    let yuki = app.store.artist_named("Yuki Arai").await.unwrap();
    post(&app, &format!("/kuenstler/{yuki}/folgen"), "on=1").await;
    let page = open(&app, "/orte").await.body;
    let (_, offered) = page.split_once("Ganzes Programm lesen?").unwrap();
    let offered = offered.split("<h2").next().unwrap();
    assert!(offered.contains("1 Event passt zu dir.") && offered.contains("/ort/hof"));
    assert!(!offered.contains("/ort/saal"), "without a website");
    assert!(!offered.contains("/ort/bar"), "nothing for me there");

    // Reading it is one press. It stays the same venue, and nobody has to follow it.
    let form = format!("url={site}/&name=hof&city=Wuppertal&mark=1&nur_lesen=1");
    assert_eq!(add(&app, &form).await.location, "/ort/hof");
    assert!(app.store.follows(me).await.unwrap().venues.is_empty());
    let own = app.store.channels().await.unwrap();
    assert_eq!(own.iter().filter(|c| c.is_own()).count(), 1);
    let page = open(&app, "/orte").await.body;
    assert!(!page.contains("Ganzes Programm lesen?"));

    // From its page, too: the form knows its name, not the one of the website.
    let form = open(&app, &format!("/orte/neu?url={site}/leer")).await.body;
    assert!(form.contains(r#"value="bar""#), "{form}");
}

#[tokio::test]
async fn thousands_of_venues_are_searched_and_not_listed() {
    let app = app(|_| {}).await;
    started(&app).await;
    for n in 0..60 {
        let city = ["Köln", "Wuppertal", "Bonn"][n % 3];
        let v = venue(&format!("ort-{n}"), &format!("Laden {n}"), city);
        app.store.save_venue(&v).await.unwrap();
    }
    told(&app, "ort-59", "Abend", "Yuki Arai").await;
    let signs = |body: &str| body.matches(r#"<article class="sign"#).count();
    let page = open(&app, "/orte").await.body;
    assert_eq!(signs(&page), 24);
    assert!(page.contains("Mehr zeigen, noch 36") && page.contains(r#"href="/orte?mehr=48""#));
    assert!(
        page.contains("/ort/ort-59"),
        "where something is on comes first"
    );
    assert_eq!(signs(&open(&app, "/orte?mehr=9999999").await.body), 60);

    let page = open(&app, "/orte?q=koeln").await.body;
    assert!(page.contains("20 Orte") && signs(&page) == 20);
    let page = open(&app, "/orte?q=laden+59&stadt=bonn").await.body;
    assert!(page.contains("1 Ort<") && page.contains("/ort/ort-59"));
    // The filter comes off again and keeps the words.
    assert!(page.contains(r#"href="/orte?q=laden+59""#));
    let page = open(&app, "/orte?q=%3Cscript%3E").await.body;
    assert!(page.contains("Nichts gefunden") && !page.contains("<script>\""));
}
