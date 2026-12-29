//! The door counts wrong keys, and personal links end (ADR 0059).

use super::*;

const LONG: &str = "4f1d2c3b4a5968778695a4b3c2d1e0f0";

async fn from(app: &App, address: &str, token: &str) -> Answered {
    let mut r = Request::post("/login")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("x-forwarded-for", address)
        .body(Body::from(format!("token={token}")))
        .unwrap();
    // The proxy in front of us.
    let peer: std::net::SocketAddr = ([172, 18, 0, 1], 4000).into();
    r.extensions_mut().insert(axum::extract::ConnectInfo(peer));
    call(app, r).await
}

#[tokio::test]
async fn whoever_shows_wrong_keys_has_to_wait() {
    let app = app(|c| c.admin_token = Some(LONG.into())).await;
    for _ in 0..10 {
        let a = from(&app, "203.0.113.9", "falsch").await;
        assert!(a.status == StatusCode::OK && a.body.contains("nicht der richtige"));
    }
    let a = from(&app, "203.0.113.9", LONG).await;
    assert!(a.status == StatusCode::TOO_MANY_REQUESTS && a.cookie.is_empty());
    assert!(a.body.contains("Viertelstunde"));
    let a = from(&app, "203.0.113.10", LONG).await;
    assert!(a.location == "/" && !a.cookie.is_empty());
}

#[tokio::test]
async fn agents_have_to_wait_too() {
    let app = app(|c| c.agent_key = Some(LONG.into())).await;
    let ask = |key: Option<&str>| {
        let mut r = Request::get("/api/v1/venues");
        if let Some(key) = key {
            r = r.header(header::AUTHORIZATION, format!("Bearer {key}"));
        }
        r.body(Body::empty()).unwrap()
    };
    for _ in 0..20 {
        let a = call(&app, ask(None)).await;
        assert_eq!(a.status, StatusCode::UNAUTHORIZED, "no key is no guess");
    }
    assert_eq!(call(&app, ask(Some(LONG))).await.status, StatusCode::OK);
    for _ in 0..10 {
        let a = call(&app, ask(Some("falsch"))).await;
        assert_eq!(a.status, StatusCode::UNAUTHORIZED);
    }
    let a = call(&app, ask(Some(LONG))).await;
    assert_eq!(a.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn a_short_key_is_mentioned() {
    let short = app(|c| c.admin_token = Some("richtig".into())).await;
    let long = app(|c| c.admin_token = Some(LONG.into())).await;
    for (app, token, says) in [(&short, "richtig", true), (&long, LONG, false)] {
        let mut me = Browser::new(app);
        me.post("/login", &format!("token={token}")).await;
        let page = me.open("/betreiben").await.body;
        assert_eq!(page.contains("HAPPENINGS_ADMIN_TOKEN ist kurz"), says);
    }
}

#[tokio::test]
async fn a_link_is_no_way_in_any_more_but_its_devices_stay() {
    let app = app(|c| c.admin_token = Some(LONG.into())).await;
    let jana = app.store.create_profile("Jana", false).await.unwrap();
    let mut phone = Browser::new(&app);
    phone.open(&format!("/p/{}", jana.secret)).await;
    assert!(!phone.cookie.contains(&jana.secret));
    // Opening it again makes no second device.
    phone.open(&format!("/p/{}", jana.secret)).await;
    assert_eq!(app.store.sessions(jana.id).await.unwrap().len(), 1);

    let mut old = Browser::new(&app);
    old.cookie = format!("happenings={}", jana.secret);
    assert_eq!(old.open("/konto").await.status, StatusCode::OK);
    let start = format!("/app/{}", crate::auth::app_key(&jana.secret));

    app.store
        .set_email(jana.id, Some("jana@mail.example"))
        .await
        .unwrap();
    assert_eq!(phone.open("/konto").await.status, StatusCode::OK);
    assert_eq!(old.open("/konto").await.location, "/login");
    assert_eq!(open(&app, &start).await.location, "/login");
}

#[tokio::test]
async fn confirming_an_address_keeps_an_old_device_signed_in() {
    let app = app(|c| c.admin_token = Some(LONG.into())).await;
    let jana = app.store.create_profile("Jana", false).await.unwrap();
    let mut old = Browser::new(&app);
    old.cookie = format!("happenings={}", jana.secret);
    let ticket = happenings_store::Ticket {
        kind: "email".into(),
        email: "jana@mail.example".into(),
        profile_id: Some(jana.id),
        name: String::new(),
        expires_at: Utc::now() + Duration::minutes(5),
    };
    let digest = crate::auth::digest("brief");
    app.store.add_ticket(&digest, &ticket).await.unwrap();
    assert!(old.post("/mail/brief", "").await.body.contains("bestätigt"));
    assert_eq!(old.open("/konto").await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_session_for_an_old_cookie_is_not_a_fresh_one() {
    let app = app(|c| c.admin_token = Some(LONG.into())).await;
    let mut me = Browser::new(&app);
    me.post("/login", &format!("token={LONG}")).await;
    let owner = app.store.owner().await.unwrap().unwrap();
    let start = format!("/app/{}", crate::auth::app_key(&owner.secret));
    let mut old = Browser::new(&app);
    assert_eq!(old.open(&start).await.location, "/");
    assert_eq!(old.open("/konto").await.status, StatusCode::OK);
    let refused = old.post("/sicherung/schluessel", "").await;
    assert!(!refused.body.contains("AGE-SECRET"));
    let given = me.post("/sicherung/schluessel", "").await;
    assert!(given.body.contains("AGE-SECRET"));
}
