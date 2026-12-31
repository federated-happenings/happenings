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

/// A server for one test.
pub(super) async fn serve(site: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    address
}

#[tokio::test]
async fn houses_in_capitals_a_closed_one_and_the_offices() {
    let page = |html: &'static str| get(move || async move { Html(html) });
    let contact = "<title>Kontakt</title><p><b>BILDUNG &amp; VERMITTLUNG | INFORMATION &amp;amp; SERVICE</b><br>Ringstr. 1<br>80333 München</p>
        <p><b>ALTE GALERIE</b><br>Barer Straße 7<br>Eingang Theresienstraße<br>80333 München</p>
        <p><b>NEUE GALERIE (derzeit in Sanierung)</b><br>Derzeit geschlossen.</p>
        <p><b>GALERIE DER MODERNE</b><br>Barer Straße 4<br>80333 München</p>
        <p><b>STAATLICHE SAMMLUNGEN</b><br>(Sitz der Verwaltung)<br>Ringstr. 1<br>80333 München</p>";
    let site = Router::new()
        .route("/", page("<title>Staatliche Sammlungen</title><a href=/kontakt>Kontakt</a><footer>© Staatliche <br>Sammlungen</footer>"))
        .route("/programm", page("<title>Programm</title><h1>Programm</h1>"))
        .route("/kontakt", page(contact))
        .route("/karte", get(|uri: axum::http::Uri| async move {
            assert!(uri.query().unwrap().contains("Neue+Galerie"), "only what is missing");
            axum::Json(serde_json::json!([{"lat": "48.15", "lon": "11.57", "name": "Neue Galerie",
                "address": {"road": "Barer Straße", "house_number": "9", "city": "München"}}]))
        }))
        .fallback(|| async { StatusCode::NOT_FOUND });
    let site = serve(site).await;
    let app = app(|c| c.geocoder_url = format!("{site}/karte")).await;
    started(&app).await;
    let page = open(&app, &format!("/orte/neu?url={site}/programm"))
        .await
        .body;
    assert_eq!(chosen(&page), ["haeuser"]);
    assert!(page.contains("<h2>Staatliche Sammlungen</h2>"));
    let list = "Alte Galerie, Barer Straße 7, München\nGalerie der Moderne, Barer Straße 4, München\nNeue Galerie, Barer Straße 9, München</textarea>";
    assert!(page.contains(list), "{page}");
}

#[tokio::test]
async fn nobody_waits_twice_for_a_model_that_is_away() {
    let site = web().await;
    let calls = Arc::new(Mutex::new(0));
    let counted = calls.clone();
    let model = Router::new().route(
        "/v1/chat/completions",
        axum::routing::post(move || async move {
            *counted.lock().unwrap() += 1;
            StatusCode::SERVICE_UNAVAILABLE
        }),
    );
    let model = serve(model).await;
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(format!("{model}/v1")), Some("test-8b".into()));
    })
    .await;
    started(&app).await;
    for _ in 0..2 {
        let page = open(&app, &format!("/orte/neu?url={site}/still"))
            .await
            .body;
        assert!(chosen(&page).is_empty());
    }
    assert_eq!(*calls.lock().unwrap(), 1);
}

#[tokio::test]
async fn a_profile_is_named_without_opening_it() {
    let api = Router::new().route(
        "/url",
        get(|uri: axum::http::Uri| async move {
            let asked = uri.query().unwrap_or_default().to_owned();
            let one = r#"{"relations":[{"type":"bandcamp","artist":{"id":"a","name":"Moiré"}}]}"#;
            let known = asked.contains("moire.bandcamp.com%2F&") && !asked.contains("album");
            let urls = if known { one } else { "" };
            format!(r#"{{"urls":[{urls}]}}"#)
        }),
    );
    let api = serve(api).await;
    let app = app(|c| c.musicbrainz_url = Some(api)).await;
    started(&app).await;
    let page = open(
        &app,
        "/orte/neu?url=https://moire.bandcamp.com/album/eins?from=x",
    )
    .await
    .body;
    // A profile is nothing else, so there is nothing to choose.
    assert!(page.contains(r#"<input type="hidden" name="art" value="person">"#));
    assert!(chosen(&page).is_empty() && page.contains(r#"value="Moiré""#));
    // Nobody knows: a person types the name.
    let page = open(&app, "/orte/neu?url=https://niemand.bandcamp.com/")
        .await
        .body;
    assert!(page.contains(r#"<input name="name" maxlength="120" required>"#));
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

#[tokio::test]
async fn a_venue_gets_more_links_and_loses_them() {
    let site = web().await;
    let app = app(|_| {}).await;
    started(&app).await;
    let form = format!("url={site}/museum&art=ort&name=Fluss");
    add(&app, &form).await;
    let more = post(&app, "/ort/fluss/link", &format!("url={site}/still")).await;
    assert_eq!(more.location, "/ort/fluss#links");
    post(&app, "/ort/fluss/link", "url=instagram.com/fluss").await;
    settled(&app).await;
    assert_eq!(app.store.venues().await.unwrap().len(), 1);
    let page = open(&app, "/ort/fluss").await.body;
    assert!(page.contains("Nur verlinkt") && page.contains("/still entfernen"));
    // A slip, a calendar of many places, and nothing at all.
    for wrong in [
        &*format!("{site}/fehlt"),
        "eventim.de/x",
        "javascript:alert(1)",
    ] {
        let answer = post(&app, "/ort/fluss/link", &format!("url={wrong}")).await;
        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}");
    }

    // It asks before, and only the last one may take the venue along.
    let still = format!("url={site}/still");
    let ask = |url: String| {
        let q = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("weg", &url)
            .finish();
        format!("/ort/fluss?{q}")
    };
    let page = open(&app, &ask(format!("{site}/still"))).await.body;
    assert!(page.contains("Link entfernen</button>") && !page.contains("Link und Ort"));
    post(&app, "/ort/fluss/link/entfernen", &still).await;
    let insta = "url=https://instagram.com/fluss";
    post(&app, "/ort/fluss/link/entfernen", insta).await;
    let page = open(&app, "/ort/fluss").await.body;
    assert!(!page.contains("Nur verlinkt") && !page.contains("/still"));
    assert!(!open(&app, "/links").await.body.contains("/still"));
    let page = open(&app, &ask(format!("{site}/museum"))).await.body;
    assert!(page.contains("Link und Ort"));
    let form = format!("url={site}/museum&ganz=1");
    let gone = post(&app, "/ort/fluss/link/entfernen", &form).await;
    assert_eq!(gone.location, "/links");
    assert!(app.store.venues().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_artist_is_read_from_several_pages() {
    let site = web().await;
    let app = app(|_| {}).await;
    started(&app).await;
    let form = format!("name=Die+Probe&links={site}/still%0Ainstagram.com/probe");
    let path = post(&app, "/kuenstler/neu", &form).await.location;
    let id: i64 = path.rsplit('/').next().unwrap().parse().unwrap();
    post(&app, &format!("{path}/link"), &format!("url={site}/tour")).await;
    crate::tour::round(&app).await.unwrap();
    let read = app.store.tour(id, &format!("{site}/tour")).await.unwrap();
    assert!(!read.dates().is_empty());
    let page = open(&app, &path).await.body;
    assert!(page.contains("Nur verlinkt") && page.contains("Anderswo"));
    assert_eq!(
        open(&app, "/links")
            .await
            .body
            .matches("class=\"away\"")
            .count(),
        2
    );

    // The next page is their website then.
    let form = format!("url={site}/still");
    post(&app, &format!("{path}/link/entfernen"), &form).await;
    let a = app.store.artist(id).await.unwrap().unwrap();
    assert_eq!(a.url, Some(format!("{site}/tour")));
    assert_eq!(a.links, "https://instagram.com/probe");
    let form = format!("url={site}/tour&ganz=1");
    post(&app, &format!("{path}/link/entfernen"), &form).await;
    assert!(app.store.artist(id).await.unwrap().is_none());
}
