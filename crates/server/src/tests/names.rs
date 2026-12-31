//! What artists are called, and by whom (ADR 0073).

use super::links::serve;
use super::*;

#[tokio::test]
async fn a_name_is_corrected_merged_and_removed() {
    let app = app(|_| {}).await;
    let me = started(&app).await;
    concert(&app, "Moire Tickets", "a", None).await;
    let evening = concert(&app, "Moiré", "b", None).await;
    let id = app.store.artist_named("Moire Tickets").await.unwrap();
    let good = app.store.artist_named("Moiré").await.unwrap();
    let path = format!("/kuenstler/{id}");
    post(&app, &format!("{path}/folgen"), "on=1").await;

    // A free name is taken at once, and the old one still leads there.
    post(&app, &format!("{path}/name"), "name=Moir").await;
    let page = open(&app, &path).await.body;
    assert!(page.contains("<h1>Moir</h1>") && page.contains("Auch bekannt als: Moire Tickets"));
    let empty = post(&app, &format!("{path}/name"), "name=+").await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);

    // One that is taken needs a second tap.
    let asked = post(&app, &format!("{path}/name"), "name=moir%C3%A9").await;
    assert_eq!(asked.location, format!("{path}?name=moir%C3%A9#name"));
    let page = open(&app, &format!("{path}?name=moir%C3%A9")).await.body;
    assert!(page.contains("Moiré gibt es schon, mit 1 Termin. Beide zusammenlegen?"));
    let form = "name=Moir%C3%A9&zusammen=1";
    let merged = post(&app, &format!("{path}/name"), form).await;
    assert_eq!(merged.location, format!("/kuenstler/{good}"));
    assert_eq!(open(&app, &path).await.status, StatusCode::NOT_FOUND);
    let follows = app.store.follows(me).await.unwrap().artists;
    assert!(follows.contains(&good) && follows.len() == 1);

    let gone = post(&app, &format!("/kuenstler/{good}/entfernen"), "").await;
    assert_eq!(gone.location, "/kuenstler");
    let page = open(&app, &format!("/event/{evening}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains(&format!("/kuenstler/{good}")));
}

#[tokio::test]
async fn a_better_link_offers_its_name() {
    let api = Router::new().fallback(|| async {
        r#"{"urls":[{"relations":[{"type":"social network","artist":{"id":"a","name":"KETTAMA"}}]}]}"#
    });
    let api = serve(api).await;
    let app = app(|c| c.musicbrainz_url = Some(api)).await;
    started(&app).await;
    let id = app.store.artist_named("kettama tickets").await.unwrap();
    let path = format!("/kuenstler/{id}");
    let form = "url=&links=instagram.com/kettama";
    let added = post(&app, &format!("{path}/links"), form).await;
    assert_eq!(added.location, format!("{path}#name-neu"));
    let said = "Laut Instagram-Link heißt dieser Act KETTAMA";
    assert!(open(&app, &path).await.body.contains(said));
    post(&app, &format!("{path}/name"), "nein=1").await;
    assert!(!open(&app, &path).await.body.contains(said));
}
