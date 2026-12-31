//! Choosing events by what plugins say about them.

use super::*;
use happenings_core::EventCandidate;

#[tokio::test]
async fn the_wall_can_be_narrowed_to_what_a_plugin_says() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let venue = happenings_store::Venue {
        id: "hof".into(),
        name: "Hof".into(),
        ..Default::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    follow_all(&app, me).await;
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

#[tokio::test]
async fn a_plugin_sums_up_what_somebody_goes_to_and_a_venue_shows() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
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
    // The first is over.
    for (i, title) in ["Reparaturcafe", "Lesekreis", "Tanztee", "Chorprobe"]
        .into_iter()
        .enumerate()
    {
        let start = Utc::now() + Duration::days(i as i64 * 2 - 1);
        let e = EventCandidate::new(title, start - Duration::hours(12));
        app.store.observe(c, "hof", &e).await.unwrap();
    }
    let panels = "[[panels]]\nabout='person'\ntitle='Dein <Profil>'\n\
                  [[panels]]\nabout='venue'\ntitle='Schwerpunkte'\ntext='Worum es geht.'\n";
    for (name, more) in [("sdg", panels), ("rad", "")] {
        let module = a_plugin_with(name, "1.0.0", "NOTE", more);
        let saved = app.store.save_plugin(name, "1.0.0", &module, name, false);
        saved.await.unwrap();
    }
    let four = r#"{"id":"sdg:4","label":"4 Bildung"}"#;
    let twelve = r#"{"id":"sdg:12","label":"12 Konsum"}"#;
    for (event, tags) in [
        (1, format!("{four},{twelve}")),
        (2, four.into()),
        (3, format!("{twelve},{twelve}")),
        (4, four.into()),
    ] {
        let body = format!(r#"{{"text":"x","tags":[{tags}]}}"#);
        for plugin in ["sdg", "rad"] {
            let who = (plugin, "1.0.0", plugin);
            app.store.annotate(event, who, "", &body).await.unwrap();
        }
    }
    let places = ["/", "/dabei", "/ort/hof"];
    let shown = || async {
        let mut all = Vec::new();
        for path in places {
            let page = open(&app, path).await.body;
            all.push(page.contains("class=\"summary\""));
        }
        all
    };
    // Three are announced there, and nobody has said yes to anything.
    assert_eq!(shown().await, [false, false, true]);
    let page = open(&app, "/ort/hof").await.body;
    assert!(page.contains("Schwerpunkte") && page.contains("Worum es geht."));
    assert!(page.contains("Test sdg, aus 3 angekündigten Events"));

    for (event, answer) in [(1, Answer::Yes), (2, Answer::Yes), (3, Answer::No)] {
        app.store.answer(me, event, answer, "app").await.unwrap();
    }
    assert_eq!(shown().await, [false, false, true], "two are not enough");
    app.store.answer(me, 4, Answer::Yes, "app").await.unwrap();
    assert_eq!(shown().await, [true; 3]);
    let page = open(&app, "/dabei").await.body;
    assert!(page.contains("Dein &#60;Profil&#62;"));
    assert!(page.contains("Test sdg, aus 3 Events mit deinem Ja"));
    let most = page.find("<b>4 Bildung</b><span>3 Events").unwrap();
    let least = page.find("<b>12 Konsum</b><span>1 Event<").unwrap();
    assert!(most < least && page.contains(r#"href="/?hinweis=sdg:4""#));
    assert!(!open(&app, "/?ansicht=liste")
        .await
        .body
        .contains("class=\"summary\""));

    app.store
        .set_plugin_state("sdg", false, None)
        .await
        .unwrap();
    assert_eq!(shown().await, [false; 3]);
}

#[tokio::test]
async fn a_word_with_a_pictogram_hangs_on_the_sheet() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let venue = happenings_store::Venue {
        id: "hof".into(),
        name: "Hof".into(),
        ..Default::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    follow_all(&app, me).await;
    let url = "https://hof.example";
    let c = app.store.add_channel("hof", url, "web", 72).await.unwrap();
    let e = EventCandidate::new("Reparaturcafe", Utc::now() + Duration::days(1));
    app.store.observe(c, "hof", &e).await.unwrap();
    let icons = "[icons]\nrad='M1 2h3v4z'\n";
    for name in ["a", "b", "c"] {
        let module = a_plugin_with(name, "1.0.0", "NOTE", icons);
        let saved = app.store.save_plugin(name, "1.0.0", &module, name, false);
        saved.await.unwrap();
        let body = format!(r#"{{"text":"Satz","badge":{{"icon":"rad","text":"<i>Wort {name}"}}}}"#);
        let who = (name, "1.0.0", name);
        app.store.annotate(1, who, "", &body).await.unwrap();
    }
    for path in ["/", "/?ansicht=liste", "/event/1"] {
        let page = open(&app, path).await.body;
        assert!(
            page.contains(r#"d="M1 2h3v4z"/></svg>&#60;i&#62;Wort a"#),
            "{path}"
        );
        assert!(
            page.contains("Wort b") && !page.contains("Wort c"),
            "{path}"
        );
    }
    app.store.set_plugin_state("a", false, None).await.unwrap();
    let page = open(&app, "/").await.body;
    assert!(!page.contains("Wort a") && page.contains("Wort c"));
}
