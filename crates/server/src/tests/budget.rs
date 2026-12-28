//! How many questions the model may be asked, and what happens when they have run out.

use super::*;
use crate::agent;

/// Sets the limits in the app, and keeps the model that is there.
async fn limits(app: &App, day: u32, week: &str) -> Answered {
    let model = app.model().unwrap();
    let form = format!(
        "url={}&name={}&limit={day}&week={week}",
        model.address, model.name
    );
    post(app, "/agenten/modell", &form).await
}

#[tokio::test]
async fn a_week_has_its_budget_and_every_source_its_number() {
    let lines = Arc::new(Mutex::new("Plattenabend".to_owned()));
    let (site, model, asked) = handmade(lines.clone()).await;
    let app = app(|c| {
        (c.llm_url, c.llm_model) = (Some(model), Some("test-8b".into()));
        c.llm_weekly = Some(3);
    })
    .await;
    started(&app).await;
    add(&app, &format!("url={site}/&name=Laden")).await;
    let run = || async {
        let c = app.store.channels().await.unwrap().remove(0);
        schedule::run(&app, &c).await.unwrap()
    };
    *lines.lock().unwrap() = "Quizabend".into();
    run().await.unwrap();
    *lines.lock().unwrap() = "Plattenabend und Tee".into();
    let e = run().await.unwrap_err().to_string();
    assert!(e.contains("Wochenbudget"), "{e}");
    assert_eq!(*asked.lock().unwrap(), 3);

    // Without questions there is no use in opening the page again and again.
    let later = Utc::now() + Duration::days(4);
    assert!(schedule::due(&app, later).await.unwrap().is_empty());

    let page = open(&app, "/agenten").await.body;
    assert!(page.contains("Diese Woche, höchstens 3"), "{page}");
    assert!(page.contains("<b>Laden</b>") && page.contains("Programm 3"));
    let jobs = open(&app, "/jobs").await.body;
    assert!(jobs.contains("diese Woche 3 von 3"), "{jobs}");

    // A slip is not "no budget".
    let slip = limits(&app, 100, "viel").await;
    assert!(slip.body.contains("Trag beim Wochenbudget eine Zahl ein"));
    assert_eq!(app.model().unwrap().week, Some(3));

    // More of them, and it goes on at once.
    limits(&app, 100, "10").await;
    let due = schedule::due(&app, Utc::now()).await.unwrap();
    assert_eq!(due.len(), 1);
    run().await.unwrap();
    assert_eq!(*asked.lock().unwrap(), 4);

    // Empty: only the day counts.
    limits(&app, 100, "").await;
    assert_eq!(app.model().unwrap().week, None);
}

#[tokio::test]
async fn events_do_not_wait_for_midnight_once_the_limit_is_raised() {
    let (address, _) = posters::gallery(r#"{"poster":false}"#, true).await;
    let (app, id) = posters::lotte(&address).await;
    // Three quarters of one question are one, of a week with one, too.
    for (day, week, until) in [(1, "", "Tageslimit"), (100, "1", "Wochenbudget")] {
        limits(&app, day, week).await;
        let model = app.model().unwrap();
        if agent::asked(&app).await.unwrap().today == 0 {
            agent::check(&app, &model).await.unwrap();
        }
        crate::research::next(&app).await.unwrap();
        let r = app.store.research(id).await.unwrap().unwrap();
        assert!(r.note.contains(until), "{}", r.note);
        assert!(r.next_at > Utc::now());
        assert!(app.store.due_research(Utc::now()).await.unwrap().is_empty());
        // Saved without more questions: it still waits.
        limits(&app, day, week).await;
        assert!(app.store.due_research(Utc::now()).await.unwrap().is_empty());

        limits(&app, 100, "").await;
        assert_eq!(app.store.due_research(Utc::now()).await.unwrap(), [id]);
        let r = app.store.research(id).await.unwrap().unwrap();
        assert_eq!(r.note, "");
    }
    crate::research::next(&app).await.unwrap();
    let r = app.store.research(id).await.unwrap().unwrap();
    assert_eq!(r.state, "done");
    let usage = agent::usage(&app).await.unwrap();
    let hall = usage.iter().find(|u| u.what == "event").unwrap();
    assert_eq!((hall.name.as_str(), hall.week), ("Halle", 1));
}

#[tokio::test]
async fn a_model_that_is_away_costs_nothing() {
    // Nobody listens there any more.
    let gone = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let nowhere = format!("http://{}/v1", gone.local_addr().unwrap());
    drop(gone);
    let away = app(|c| (c.llm_url, c.llm_model) = (Some(nowhere), Some("m".into()))).await;
    let e = agent::check(&away, &away.model().unwrap())
        .await
        .unwrap_err();
    assert!(e.to_string().contains("keine Verbindung"), "{e}");
    assert_eq!(agent::asked(&away).await.unwrap().week, 0);
    assert!(agent::usage(&away).await.unwrap().is_empty());

    // The server is there, the computer behind it is not. Or the model has tried and failed.
    for (error, cost) in [("no worker", 0), ("structured_output_failed", 1)] {
        let app = moody_model(move |_, _| (StatusCode::SERVICE_UNAVAILABLE, error)).await;
        crate::research::next(&app).await.unwrap();
        assert_eq!(agent::asked(&app).await.unwrap().today, cost, "{error}");
        // The outage is still one: it is tried again later, not at once.
        let jobs = app.store.jobs(Utc::now()).await.unwrap();
        assert!(jobs[0].note.contains("Status 503"), "{}", jobs[0].note);
    }
}
