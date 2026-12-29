//! Notifications on phones (ADR 0060): what is worth one, who hears it, and who does not.

use super::friends::two;
use super::*;
use crate::push::{self, Notice};
use axum::extract::Path;
use axum::http::HeaderMap;
use axum::routing::post as route;
use chrono::{DateTime, TimeZone};
use happenings_core::{EventCandidate, EventStatus, Sale};
use happenings_store::Venue;

/// The browser of the example in RFC 8291.
const KEYS: &str = r#"{"p256dh":"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4","auth":"BTBZMqHH6r4Tts7J_aSIgg"}"#;

type Post = Arc<Mutex<Vec<(String, HeaderMap, usize)>>>;

/// A push service. What goes to `/gone` finds nobody, what goes to `/busy` is refused.
async fn service() -> (String, Post) {
    let got = Post::default();
    let kept = got.clone();
    let take = move |Path(who): Path<String>, h: HeaderMap, body: axum::body::Bytes| {
        let kept = kept.clone();
        async move {
            match who.as_str() {
                "gone" => return StatusCode::GONE,
                "busy" => return StatusCode::TOO_MANY_REQUESTS,
                _ => {}
            }
            kept.lock().unwrap().push((who, h, body.len()));
            StatusCode::CREATED
        }
    };
    let router = Router::new().route("/{who}", route(take));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, got)
}

async fn sign_up(who: &mut Browser<'_>, endpoint: &str) -> Answered {
    let body = format!(r#"{{"endpoint":"{endpoint}","keys":{KEYS}}}"#);
    let r = Request::post("/mitteilungen/geraet").header(header::CONTENT_TYPE, "application/json");
    who.send(r, body.into_bytes()).await
}

/// Noon two days from now, so that no test depends on the hour.
fn noon(app: &App) -> DateTime<Utc> {
    let day = (Utc::now() + Duration::days(2)).with_timezone(&app.config.tz);
    let noon = day.date_naive().and_hms_opt(12, 0, 0).unwrap();
    let noon = app.config.tz.from_local_datetime(&noon);
    noon.earliest().unwrap().to_utc()
}

/// A concert ten days ahead. The same title and a new date later move it.
async fn concert(app: &App, change: impl FnOnce(&mut EventCandidate)) -> i64 {
    let venue = Venue {
        id: "hof".into(),
        name: "Hof".into(),
        ..Venue::default()
    };
    app.store.save_venue(&venue).await.unwrap();
    let url = "https://hof.example";
    let c = app.store.add_channel("hof", url, "web", 72).await.unwrap();
    let mut e = EventCandidate::new("Hinterhof-Session", noon(app) + Duration::days(8));
    e.source_uid = Some("one".into());
    change(&mut e);
    app.store.observe(c, "hof", &e).await.unwrap();
    app.store.upcoming(Utc::now()).await.unwrap()[0].id
}

async fn due(app: &App, who: i64, now: DateTime<Utc>) -> Vec<Notice> {
    let all = app.store.profiles().await.unwrap();
    let p = all.into_iter().find(|p| p.id == who).unwrap();
    push::due(app, &p, now).await.unwrap().notices
}

#[tokio::test]
async fn a_browser_signs_up_and_gets_a_first_one() {
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let (mut anna, mut ben, a, b) = two(&app).await;
    let (url, got) = service().await;
    assert!(anna.open("/mitteilungen").await.body.contains("data-push="));
    let phone = format!("{url}/anna");
    assert_eq!(sign_up(&mut anna, &phone).await.status, StatusCode::OK);
    {
        let got = got.lock().unwrap();
        let (who, head, size) = &got[0];
        let head = |n: &str| head[n].to_str().unwrap();
        assert_eq!(
            (who.as_str(), head("content-encoding")),
            ("anna", "aes128gcm")
        );
        assert!(head("authorization").starts_with("vapid t=") && *size <= 4096);
        assert!(head("ttl").parse::<u32>().unwrap() > 0);
    }
    let page = anna.open("/mitteilungen").await.body;
    assert!(page.contains("Probe schicken") && !page.contains(&phone));
    assert!(anna
        .open("/einstellungen")
        .await
        .body
        .contains("Auf 1 Gerät"));

    // Nobody can take it from her by its number.
    let id = app.store.push_devices(Some(a)).await.unwrap()[0].id;
    ben.post("/mitteilungen/geraet/entfernen", &format!("id={id}"))
        .await;
    assert_eq!(app.store.push_devices(Some(a)).await.unwrap().len(), 1);

    // Ben signs in where she was signed in.
    let code = app.store.create_profile("Cem", false).await.unwrap();
    let headers = {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, anna.cookie.parse().unwrap());
        h
    };
    assert!(crate::auth::sign_in(&app, code.id, &headers).await.is_ok());
    assert!(app.store.push_devices(None).await.unwrap().is_empty());

    // Signing out ends it, also with a personal link.
    sign_up(&mut ben, &format!("{url}/ben")).await;
    assert_eq!(app.store.push_devices(Some(b)).await.unwrap().len(), 1);
    ben.post("/konto/abmelden", "").await;
    assert!(app.store.push_devices(None).await.unwrap().is_empty());
}

#[tokio::test]
async fn it_only_talks_to_push_services() {
    let app = app(|c| c.allow_private = false).await;
    let fine = [
        "https://fcm.googleapis.com/fcm/send/x",
        "https://web.push.apple.com/x",
        "https://updates.push.services.mozilla.com/wpush/v2/x",
    ];
    for url in fine {
        assert!(push::service(&app, url).is_some(), "{url}");
    }
    let not = [
        "http://fcm.googleapis.com/x",
        "https://evilpush.apple.com.example/x",
        "https://notpush.apple.com/x",
        "https://fcm.googleapis.com:8443/x",
        "https://fcm.googleapis.com@192.168.1.1/x",
        "https://192.168.178.55/x",
    ];
    for url in not {
        assert!(push::service(&app, url).is_none(), "{url}");
    }
    let mut me = Browser::new(&app);
    let answer = sign_up(&mut me, not[5]).await;
    assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(app.store.push_devices(None).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_friend_goes_and_only_friends_hear_it() {
    let app = app(|c| c.admin_token = Some("geheim".into())).await;
    let (mut anna, _, a, b) = two(&app).await;
    let id = concert(&app, |_| {}).await;
    anna.post(&format!("/event/{id}/antwort"), "answer=yes")
        .await;
    // Between ten minutes and a day later, by day.
    let hour = |h: i64| Utc::now() + Duration::hours(h);
    let tz = app.config.tz;
    let awake =
        |t: &DateTime<Utc>| (10..20).contains(&chrono::Timelike::hour(&t.with_timezone(&tz)));
    let later = (1..23).map(hour).find(awake).unwrap();
    assert!(due(&app, b, later).await.is_empty(), "not friends");
    app.store.want(b, a, true).await.unwrap();
    assert!(due(&app, b, later).await.is_empty(), "only asked");
    app.store.show_to(a, b, true).await.unwrap();
    let all = due(&app, b, later).await;
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].title, "Anna geht hin");
    assert!(all[0].body.starts_with("Hinterhof-Session, Hof, "));
    assert_eq!(all[0].path, format!("/event/{id}"));
    assert!(due(&app, a, later).await.is_empty(), "not about herself");

    assert!(due(&app, b, Utc::now()).await.is_empty(), "second thoughts");
    assert!(
        due(&app, b, later + Duration::days(1)).await.is_empty(),
        "old"
    );
    app.store.set_discreet(a, id, true).await.unwrap();
    assert!(due(&app, b, later).await.is_empty(), "kept to herself");
    app.store.set_discreet(a, id, false).await.unwrap();
    app.store.answer(b, id, Answer::No, "web").await.unwrap();
    assert!(due(&app, b, later).await.is_empty(), "does not care");
    app.store.answer(b, id, Answer::Open, "web").await.unwrap();

    // Said once.
    let told = format!("goes:{a}");
    app.store.remind_by_push(b, id, &told, later).await.unwrap();
    assert!(due(&app, b, later).await.is_empty());
}

#[tokio::test]
async fn cancelled_or_on_another_day() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let (url, got) = service().await;
    let mut browser = Browser::new(&app);
    let id = concert(&app, |_| {}).await;
    app.store.answer(me, id, Answer::Yes, "web").await.unwrap();
    sign_up(&mut browser, &format!("{url}/me")).await;
    let now = noon(&app);
    let count = || got.lock().unwrap().len();
    push::round(&app, now).await.unwrap();
    assert_eq!(count(), 1, "only the first one");

    // The new date takes the answer away, and they hear of it all the same.
    let to = now + Duration::days(9);
    concert(&app, |e| e.start_date = to).await;
    assert!(app.store.answers(me).await.unwrap().is_empty());
    assert!(
        due(&app, me, now + Duration::hours(14)).await.is_empty(),
        "night"
    );
    let all = due(&app, me, now).await;
    assert_eq!((all.len(), all[0].title.as_str()), (1, "Neuer Termin"));
    assert!(all[0].body.contains(" statt "), "{}", all[0].body);
    push::round(&app, now).await.unwrap();
    push::round(&app, now).await.unwrap();
    assert_eq!(count(), 2, "once");

    app.store
        .answer(me, id, Answer::Maybe, "web")
        .await
        .unwrap();
    push::round(&app, now).await.unwrap();
    concert(&app, |e| {
        e.start_date = to;
        e.status = EventStatus::Cancelled;
    })
    .await;
    // At night only if it is soon.
    let night = now + Duration::hours(14);
    assert!(due(&app, me, night).await.is_empty());
    let soon = due(&app, me, to - Duration::hours(2)).await;
    assert_eq!(soon[0].title, "Abgesagt");
    assert!(soon[0].body.ends_with("fällt aus."));

    // Nothing arrives, so it stays due; a browser that is gone is forgotten.
    let device = app.store.push_devices(None).await.unwrap().remove(0);
    app.store.remove_push_device(me, device.id).await.unwrap();
    let mut other = device.clone();
    for end in ["gone", "busy"] {
        other.endpoint = format!("{url}/{end}");
        app.store.add_push_device("x", &other).await.unwrap();
        // Signing up anew forgets what they counted on.
        let known = happenings_store::CountedOn {
            start_date: to,
            all_day: false,
            cancelled: false,
        };
        app.store.count_on(me, id, Some(known)).await.unwrap();
    }
    push::round(&app, now).await.unwrap();
    let left = app.store.push_devices(None).await.unwrap();
    assert_eq!(left.len(), 1);
    assert!(left[0].endpoint.ends_with("busy") && left[0].failing_since.is_some());
    assert_eq!(due(&app, me, now).await.len(), 1);
    app.store.add_push_device("x", &device).await.unwrap();
    push::round(&app, now).await.unwrap();
    assert_eq!(count(), 3);
    assert!(due(&app, me, now).await.is_empty());

    // Said yes to when it was off already: they know.
    app.store.count_on(me, id, None).await.unwrap();
    push::round(&app, now).await.unwrap();
    assert_eq!(count(), 3);
}

#[tokio::test]
async fn a_sale_is_said_before_and_right_before() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    let now = noon(&app);
    let sale = now + Duration::hours(24);
    let id = concert(&app, |e| {
        e.sales = vec![Sale {
            start: sale,
            ..Sale::default()
        }];
    })
    .await;
    assert!(due(&app, me, now).await.is_empty(), "nobody asked for it");
    app.store.answer(me, id, Answer::Yes, "web").await.unwrap();
    let all = due(&app, me, now).await;
    assert_eq!((all.len(), all[0].title.as_str()), (1, "Vorverkauf"));
    let close = due(&app, me, sale - Duration::minutes(10)).await;
    assert_eq!(close.len(), 1, "one, not two");
    assert_eq!(close[0].title, "Gleich gibt es Karten");

    // What a notification said needs no mail, and does not use up the mail of the day.
    let mail = || async {
        let p = app.store.owner().await.unwrap().unwrap();
        crate::reminders::due(&app, &p, now).await.unwrap()
    };
    assert_eq!(mail().await.len(), 1);
    let what = format!("sale:{}", sale.timestamp());
    app.store
        .remind_by_push(me, id, "other", now)
        .await
        .unwrap();
    assert_eq!(mail().await.len(), 1);
    app.store.remind_by_push(me, id, &what, now).await.unwrap();
    assert!(mail().await.is_empty());

    post(&app, "/mitteilungen", "friends=on").await;
    let p = app.store.owner().await.unwrap().unwrap().settings.push;
    assert!(p.friends && !p.sales && !p.changes);
    let close = due(&app, me, sale - Duration::minutes(10)).await;
    assert!(close.is_empty(), "switched off");
}
