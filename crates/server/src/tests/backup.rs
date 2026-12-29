//! Daily copies on another disk, seen from the settings (ADR 0058).

use super::*;
use std::fs;
use std::path::PathBuf;

/// The other disk.
struct Disk(PathBuf);

impl Disk {
    fn new(name: &str) -> Disk {
        let name = format!("happenings-disk-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Disk(path)
    }

    fn copies(&self) -> usize {
        happenings_store::kept(&self.0).len()
    }
}

/// With a database in a file: one in memory cannot be copied.
async fn app(disk: Option<PathBuf>, own: &Disk) -> App {
    let mut config = Config::for_tests();
    config.backup_dir = disk;
    config.data_dir.clone_from(&own.0);
    let store = Store::open(&own.0.join("happenings.db")).await.unwrap();
    let app = App::new(config, store).unwrap();
    started(&app).await;
    app
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn switched_on_it_copies_at_once_and_says_when_the_disk_is_gone() {
    let disk = Disk::new("on");
    let own = Disk::new("own");
    let app = app(Some(disk.0.clone()), &own).await;
    assert_eq!(disk.copies(), 0);

    let answered = post(&app, "/sicherung", "behalten=7").await;
    assert_eq!(answered.location, "/sicherung?gespeichert=1");
    assert_eq!(disk.copies(), 1);
    let page = open(&app, "/sicherung").await.body;
    assert!(page.contains("Jetzt sichern") && page.contains(" MB"));
    assert!(open(&app, "/betreiben").await.body.contains("Sicherung"));
    // There is one of today.
    crate::backups::next(&app).await.unwrap();
    assert_eq!(disk.copies(), 1);

    // Unplugged: its folder is there and empty.
    fs::remove_dir_all(&disk.0).unwrap();
    fs::create_dir_all(&disk.0).unwrap();
    post(&app, "/sicherung/jetzt", "").await;
    assert_eq!(fs::read_dir(&disk.0).unwrap().count(), 0);
    assert!(open(&app, "/sicherung")
        .await
        .body
        .contains("Die Platte ist nicht da"));
    assert!(!open(&app, "/")
        .await
        .body
        .contains("keine Kopie der Datenbank"));

    let long_ago = (Utc::now() - Duration::days(3)).to_rfc3339();
    app.store
        .set_instance("backup_last", &long_ago)
        .await
        .unwrap();
    assert!(open(&app, "/")
        .await
        .body
        .contains("keine Kopie der Datenbank"));

    post(&app, "/sicherung", "behalten=0").await;
    assert!(!open(&app, "/")
        .await
        .body
        .contains("keine Kopie der Datenbank"));
}

#[tokio::test]
async fn what_cannot_work_stays_off() {
    let own = [Disk::new("nowhere"), Disk::new("gone")];
    let nowhere = app(None, &own[0]).await;
    assert!(open(&nowhere, "/sicherung")
        .await
        .body
        .contains("eine zweite Platte"));
    let answered = post(&nowhere, "/sicherung", "behalten=7").await;
    assert_eq!(answered.status, StatusCode::UNPROCESSABLE_ENTITY);

    let gone = app(Some("/nonexistent/disk".into()), &own[1]).await;
    let answered = post(&gone, "/sicherung", "behalten=7").await;
    assert!(answered.body.contains("Die Platte ist nicht da"));
    assert_eq!(gone.store.instance("backup_keep").await.unwrap(), None);
}

#[tokio::test]
async fn only_admins_see_it() {
    let app = super::app(|c| c.admin_token = Some("geheim".into())).await;
    let (_, mut ben, _, _) = friends::two(&app).await;
    assert_ne!(ben.open("/sicherung").await.status, StatusCode::OK);
    let answered = ben.post("/sicherung", "behalten=7").await;
    assert!(!answered.location.contains("gespeichert"));
}
