//! Choosing events by what plugins say about them.

use super::*;
use happenings_core::EventCandidate;

#[tokio::test]
async fn the_wall_can_be_narrowed_to_what_a_plugin_says() {
    let app = app(|_| {}).await;
    started(&app).await;
    let venue = happenings_store::Venue {
        id: "hof".into(),
        name: "Hof".into(),
        ..Default::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let c = app
        .store
        .add_channel("hof", "https://hof.example", "web", 72);
    let c = c.await.unwrap();
    for (i, title) in ["Reparaturcafe", "Lesekreis", "Tanztee", "Chorprobe"]
        .into_iter()
        .enumerate()
    {
        let start = Utc::now() + Duration::days(i as i64 + 1);
        let e = EventCandidate::new(title, start);
        app.store.observe(c, "hof", &e).await.unwrap();
    }
    assert!(!open(&app, "/").await.body.contains("Test sdg"));

    for name in ["sdg", "rad"] {
        let module = a_plugin(name, "1.0.0", "NOTE");
        let saved = app
            .store
            .save_plugin(name, "1.0.0", &module, name, false)
            .await;
        saved.unwrap();
    }
    let says = |event: i64, plugin: &'static str, body: &'static str| {
        let app = app.clone();
        async move {
            let who = (plugin, "1.0.0", plugin);
            app.store.annotate(event, who, "", body).await.unwrap()
        }
    };
    let twelve = r#"{"text":"Spart Müll","tags":[{"id":"sdg:12","label":"12 <Konsum>"},{"id":"sdg:a,b","label":"Komma"}]}"#;
    says(1, "sdg", twelve).await;
    says(
        2,
        "sdg",
        r#"{"text":"Bildet","tags":[{"id":"sdg:4","label":"4 Bildung"}]}"#,
    )
    .await;
    says(3, "sdg", "null").await;
    says(1, "rad", r#"{"text":"Mit dem Rad gut zu erreichen"}"#).await;
    says(4, "rad", r#"{"text":"Mit dem Rad gut zu erreichen"}"#).await;

    let shown = |path: &'static str| {
        let app = app.clone();
        async move {
            let page = open(&app, path).await.body;
            let there = ["Reparaturcafe", "Lesekreis", "Tanztee", "Chorprobe"].map(|t| {
                // The stack and the menus name no titles.
                page.contains(t)
            });
            (there, page)
        }
    };
    for view in ["/?", "/?ansicht=liste&", "/?ansicht=kalender&"] {
        for (hint, meant) in [
            ("", [true, true, true, true]),
            ("sdg", [true, true, false, false]),
            ("sdg:12", [true, false, false, false]),
            ("sdg:4,sdg:12", [true, true, false, false]),
            ("sdg,rad", [true, false, false, false]),
            ("rad", [true, false, false, true]),
            ("fort:1", [false; 4]),
        ] {
            let path: &'static str = format!("{view}hinweis={hint}").leak();
            assert_eq!(shown(path).await.0, meant, "{path}");
        }
    }

    // The menu: in order, with numbers that say what a choice would show.
    let page = shown("/?hinweis=rad").await.1;
    let four = page.find("4 Bildung, 0 Events").expect("still offered");
    let twelve = page.find("12 &#60;Konsum&#62;, 1 Event\"").expect("one");
    assert!(four < twelve && !page.contains("Komma"));
    assert!(page.contains("/?hinweis=rad,sdg:12"), "{page}");

    // From the event to everything like it.
    let event = open(&app, "/event/1").await.body;
    assert!(event.contains(r#"href="/?hinweis=sdg:12">12 &#60;Konsum"#));

    // Switched off, it neither offers nor narrows by its notes.
    app.store
        .set_plugin_state("sdg", false, None)
        .await
        .unwrap();
    let (there, page) = shown("/").await;
    assert_eq!(there, [true; 4]);
    assert!(!page.contains("Test sdg") && page.contains("Test rad"));
}
