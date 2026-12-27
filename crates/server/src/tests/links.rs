//! One field for every link (ADR 0039).

use super::*;

async fn web() -> String {
    let day = (Utc::now() + Duration::days(9)).format("%Y-%m-%d");
    let ld = |json: String| {
        format!(r#"<script type="application/ld+json">{json}</script><h1>Willkommen</h1>"#)
    };
    let page = |html: String| get(move || async move { Html(html) });
    let gig = |city: &str| {
        format!(
            r#"{{"@type":"MusicEvent","name":"Tour {city}","startDate":"{day}T20:00:00+01:00","location":{{"@type":"MusicVenue","name":"Halle","address":{{"addressLocality":"{city}"}}}}}}"#
        )
    };
    let tour = ["Köln", "Berlin", "Hamburg"].map(gig).join(",");
    let site = Router::new()
        .route("/museum", page(ld(r#"{"@type":"Museum","name":"Museum am Fluss"}"#.into()) + "<title>Programm</title><a href=/besuch>Besuch</a>"))
        .route("/besuch", page("<h2>H1</h2><p>Marktplatz 5<br>40213 Düsseldorf</p><h2>H2</h2><p>Uferstraße 1<br>40217 Düsseldorf</p>".into()))
        .route("/band", page(ld(r#"{"@type":"MusicGroup","name":"Die Probe"}"#.into())))
        .route("/tour", page(ld(format!("[{tour}]"))))
        .route("/still", page("<h1>Hallo</h1>".into()))
        .route(
            "/v1/chat/completions",
            axum::routing::post(|body: String| async move {
                let content = match body.contains("say what the website belongs to") {
                    true => r#"{"kind":"organiser","name":"Hallo"}"#,
                    false => r#"{"events":[],"open":[]}"#,
                };
                axum::Json(serde_json::json!({"choices": [{"message": {"content": content}}]}))
            }),
        )
        .fallback(|| async { StatusCode::NOT_FOUND });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    address
}

/// Which kind is chosen in the form.
fn chosen(page: &str) -> Vec<&str> {
    let kinds = ["ort", "haeuser", "unterwegs", "person"];
    let on = |k: &&str| page.contains(&format!(r#"value="{k}" required checked"#));
    kinds.into_iter().filter(on).collect()
}

#[tokio::test]
async fn a_link_says_what_it_is() {
    let site = web().await;
    let app = app(|_| {}).await;
    started(&app).await;
    let look = |path: &'static str| {
        let (app, site) = (app.clone(), site.clone());
        async move {
            open(&app, &format!("/orte/neu?url={site}{path}"))
                .await
                .body
        }
    };
    let (museum, band, tour, still, gone) = tokio::join!(
        look("/museum"),
        look("/band"),
        look("/tour"),
        look("/still"),
        look("/fehlt")
    );
    assert_eq!(chosen(&museum), ["haeuser"]);
    assert!(museum.contains("Ein Museum mit 2 Häusern. Stimmt das?"));
    assert!(museum.contains("H2, Uferstraße 1, Düsseldorf"));
    assert_eq!(chosen(&band), ["person"]);
    assert!(band.contains(r#"value="Die Probe""#));
    // Nothing is chosen for the person if nobody knows.
    assert!(chosen(&tour).is_empty() && chosen(&still).is_empty());
    assert!(still.contains("Die Website sagt es nicht eindeutig"));
    assert!(gone.contains("Status 404") && !gone.contains("Hinzufügen und folgen"));
}

#[tokio::test]
async fn a_model_helps_where_the_website_is_silent() {
    let site = web().await;
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(format!("{site}/v1")), Some("test-8b".into()));
    })
    .await;
    started(&app).await;
    let page = open(&app, &format!("/orte/neu?url={site}/still"))
        .await
        .body;
    assert_eq!(chosen(&page), ["unterwegs"]);
    // What the website declares needs no model.
    let page = open(&app, &format!("/orte/neu?url={site}/band")).await.body;
    assert_eq!(chosen(&page), ["person"]);
}

#[tokio::test]
async fn one_form_adds_them_all() {
    let site = web().await;
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let houses = "H1,+Marktplatz+5,+D%C3%BCsseldorf%0AH2,+Uferstra%C3%9Fe+1,+D%C3%BCsseldorf";
    let form = format!("url={site}/museum&art=haeuser&name=Fluss&haeuser={houses}");
    assert_eq!(add(&app, &form).await.location, "/ort/fluss");
    assert_eq!(app.store.houses("fluss").await.unwrap().len(), 2);

    let form = format!("url={site}/tour&art=unterwegs&name=Reihe");
    add(&app, &form).await;
    let channels = app.store.channels().await.unwrap();
    assert!(channels
        .iter()
        .any(|c| c.venue_id == "reihe" && c.rules.roams));

    let to = add(&app, &format!("url={site}/band&art=person&name=Die+Probe"))
        .await
        .location;
    let id: i64 = to.strip_prefix("/kuenstler/").unwrap().parse().unwrap();
    let band = app.store.artist(id).await.unwrap().unwrap();
    assert_eq!(band.url.unwrap(), format!("{site}/band"));
    assert!(app.store.follows(me).await.unwrap().artists.contains(&id));

    // A profile is a link, nothing to read.
    let form = "url=https://moire.bandcamp.com/&art=person&name=Die+Probe";
    assert_eq!(add(&app, form).await.location, to);
    let band = app.store.artist(id).await.unwrap().unwrap();
    assert!(band.url.is_some() && band.links.contains("moire.bandcamp.com"));

    // Known already: there it is.
    let again = open(&app, &format!("/orte/neu?url={site}/museum")).await;
    assert_eq!(again.location, "/ort/fluss");
    // Several houses, but nobody said which.
    let form = format!("url={site}/still&art=haeuser&name=Still");
    assert_eq!(
        add(&app, &form).await.location,
        "/ort/still/haeuser?suchen=1"
    );
}

#[tokio::test]
async fn the_scene_has_a_page_for_each_kind() {
    let site = web().await;
    let app = app(|_| {}).await;
    started(&app).await;
    let houses = "H1,+Marktplatz+5,+Haan%0AH2,+Uferstra%C3%9Fe+1,+Haan";
    let form = format!("url={site}/museum&art=haeuser&name=Fluss&haeuser={houses}");
    add(&app, &form).await;
    let form = format!("url={site}/tour&art=unterwegs&name=Reihe");
    add(&app, &form).await;
    let form = format!("url={site}/band&art=person&name=Die+Probe");
    add(&app, &form).await;

    let places = open(&app, "/orte").await.body;
    assert!(places.contains("/ort/h1") && !places.contains(r#"href="/ort/reihe""#));
    // Two houses, one artist, one series, three links. The main menu comes before the list.
    let list = &places[places.find(r#"<nav class="sections""#).unwrap()..];
    for (href, n) in [
        ("/orte", 2),
        ("/kuenstler", 1),
        ("/reihen", 1),
        ("/links", 3),
    ] {
        let entry = &list[list.find(&format!(r#"href="{href}""#)).unwrap()..];
        let entry = &entry[..entry.find("</a>").unwrap()];
        assert!(
            entry.contains(&format!("<sup>{n}</sup>")),
            "{href}: {entry}"
        );
    }
    assert!(open(&app, "/reihen")
        .await
        .body
        .contains(r#"href="/ort/reihe""#));
    assert!(open(&app, "/kuenstler").await.body.contains("Die Probe"));
    let links = open(&app, "/links").await.body;
    for part in [
        "/museum</b>",
        ">H1</a>",
        ">H2</a>",
        "an wechselnden Orten",
        ">Die Probe</a>",
    ] {
        assert!(links.contains(part), "{part}: {links}");
    }
}
