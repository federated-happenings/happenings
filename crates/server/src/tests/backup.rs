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
        .contains("eine neue Kopie der Datenbank"));

    let long_ago = (Utc::now() - Duration::days(3)).to_rfc3339();
    app.store
        .set_instance("backup_last", &long_ago)
        .await
        .unwrap();
    assert!(open(&app, "/")
        .await
        .body
        .contains("eine neue Kopie der Datenbank"));

    post(&app, "/sicherung", "behalten=0").await;
    assert!(!open(&app, "/")
        .await
        .body
        .contains("eine neue Kopie der Datenbank"));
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
    let answered = ben.post("/sicherung/schluessel", "").await;
    assert!(!answered.body.contains("AGE-SECRET"));
    assert_ne!(ben.open("/sicherung/laden").await.status, StatusCode::OK);
}

/// A cloud that keeps what it gets.
#[derive(Clone, Default)]
struct Cloud {
    files: Arc<Mutex<std::collections::BTreeMap<String, Vec<u8>>>>,
    /// Answers to PUT with this instead.
    full: Arc<std::sync::atomic::AtomicBool>,
}

impl Cloud {
    async fn open(&self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cloud = self.clone();
        let router = axum::Router::new().fallback(move |r: Request<Body>| {
            let cloud = cloud.clone();
            async move { cloud.answer(r).await }
        });
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{address}/dav/copies")
    }

    async fn answer(&self, r: Request<Body>) -> StatusCode {
        // ada:geheim
        if r.headers()[header::AUTHORIZATION] != "Basic YWRhOmdlaGVpbQ==" {
            return StatusCode::UNAUTHORIZED;
        }
        let (method, path) = (r.method().to_string(), r.uri().path().to_owned());
        let Some(name) = path.strip_prefix("/dav/copies/") else {
            return StatusCode::OK;
        };
        match method.as_str() {
            "PROPFIND" => StatusCode::MULTI_STATUS,
            "PUT" if self.full.load(std::sync::atomic::Ordering::Relaxed) => {
                StatusCode::INSUFFICIENT_STORAGE
            }
            "PUT" => {
                let body = axum::body::to_bytes(r.into_body(), usize::MAX).await;
                let mut files = self.files.lock().unwrap();
                files.insert(name.to_owned(), body.unwrap().to_vec());
                StatusCode::CREATED
            }
            "DELETE" => match self.files.lock().unwrap().remove(name) {
                Some(_) => StatusCode::NO_CONTENT,
                None => StatusCode::NOT_FOUND,
            },
            _ => StatusCode::METHOD_NOT_ALLOWED,
        }
    }

    fn names(&self) -> Vec<String> {
        self.files.lock().unwrap().keys().cloned().collect()
    }
}

/// Waits until nothing is on its way.
async fn arrived(app: &App) {
    let wait = app.uploading.lock();
    let wait = tokio::time::timeout(std::time::Duration::from_secs(20), wait);
    drop(wait.await.expect("the copy never arrives"));
}

/// Makes a key and reads it off the page.
async fn key(app: &App, form: &str) -> age::x25519::Identity {
    let page = post(app, "/sicherung/schluessel", form).await.body;
    let from = page.find("AGE-SECRET-KEY-").expect("no key");
    let key: String = page[from..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    key.parse().unwrap()
}

fn opened(copy: &[u8], key: &age::x25519::Identity) -> Option<Vec<u8>> {
    use std::io::Read;
    let copy = age::Decryptor::new(copy).unwrap();
    let mut copy = copy
        .decrypt(std::iter::once(key as &dyn age::Identity))
        .ok()?;
    let mut all = Vec::new();
    copy.read_to_end(&mut all).unwrap();
    Some(all)
}

async fn bytes(app: &App, path: &str) -> (StatusCode, Vec<u8>) {
    let r = Request::get(path).body(Body::empty()).unwrap();
    let r = pages::router(app.clone()).oneshot(r).await.unwrap();
    let status = r.status();
    let body = axum::body::to_bytes(r.into_body(), usize::MAX).await;
    (status, body.unwrap().to_vec())
}

#[tokio::test]
async fn a_download_opens_with_the_key_only() {
    let own = Disk::new("download");
    let app = app(None, &own).await;
    let (status, _) = bytes(&app, "/sicherung/laden").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "no key yet");

    let first = key(&app, "").await;
    let again = post(&app, "/sicherung/schluessel", "").await;
    assert_eq!(
        again.location, "/sicherung",
        "loading again replaces nothing"
    );
    let (_, copy) = bytes(&app, "/sicherung/laden").await;
    assert!(copy.starts_with(b"age-encryption.org/v1"));
    let database = opened(&copy, &first).unwrap();
    assert!(database.starts_with(b"SQLite format 3"));

    let second = key(&app, "neu=1").await;
    let (_, copy) = bytes(&app, "/sicherung/laden").await;
    assert!(opened(&copy, &first).is_none());
    assert_eq!(opened(&copy, &second).unwrap().len(), database.len());
    assert!(!open(&app, "/sicherung").await.body.contains("AGE-SECRET"));
    let left = fs::read_dir(own.0.join("backups")).unwrap().count();
    assert_eq!(left, 0, "nothing stays behind");
}

#[tokio::test]
async fn a_cloud_gets_a_copy_a_day_and_keeps_the_last() {
    let own = Disk::new("cloud");
    let app = app(None, &own).await;
    let cloud = Cloud::default();
    let url = cloud.open().await;
    let form = |password: &str| format!("url={url}&user=ada&password={password}");
    let answered = post(&app, "/sicherung/cloud", &form("geheim")).await;
    assert!(answered.body.contains("zuerst einen Schlüssel"));

    let key = key(&app, "").await;
    let answered = post(&app, "/sicherung/cloud", &form("falsch")).await;
    assert!(answered.body.contains("Name und Passwort nicht"));
    let page = url.replace("/dav/copies", "/seite");
    let answered = post(
        &app,
        "/sicherung/cloud",
        &format!("url={page}&user=ada&password=geheim"),
    )
    .await;
    assert!(answered.body.contains("kein WebDAV"));

    let answered = post(&app, "/sicherung/cloud", &form("geheim")).await;
    assert_eq!(answered.location, "/sicherung#cloud");
    arrived(&app).await;
    let names = cloud.names();
    assert_eq!(names.len(), 1);
    let about = open(&app, "/ueber").await.body;
    assert!(about.contains("liegen bei 127.0.0.1"));
    let copy = cloud.files.lock().unwrap()[&names[0]].clone();
    assert!(opened(&copy, &key).unwrap().starts_with(b"SQLite format 3"));
    crate::backups::next(&app).await.unwrap();
    arrived(&app).await;
    assert_eq!(cloud.names(), names, "there is one of today");

    // Two weeks later. What is not ours stays.
    let old: Vec<String> = (1..=14)
        .map(|d| format!("happenings-202001{d:02}T030000Z.db.age"))
        .collect();
    for name in old.iter().map(String::as_str).chain(["mine.txt"]) {
        let mut files = cloud.files.lock().unwrap();
        files.insert(name.to_owned(), vec![1]);
    }
    cloud.files.lock().unwrap().remove(&names[0]);
    let long_ago = (Utc::now() - Duration::days(3)).to_rfc3339();
    for (key, value) in [
        ("backup_cloud_names", old.join("\n")),
        ("backup_cloud_last", long_ago.clone()),
        ("backup_cloud_tried", long_ago.clone()),
    ] {
        app.store.set_instance(key, &value).await.unwrap();
    }
    assert!(open(&app, "/")
        .await
        .body
        .contains("eine neue Kopie der Datenbank"));
    crate::backups::next(&app).await.unwrap();
    arrived(&app).await;
    let names = cloud.names();
    assert_eq!(names.len(), 15);
    assert!(!names.contains(&old[0]) && names.contains(&"mine.txt".to_owned()));

    // Full: it says so and leaves the cloud alone for a while.
    cloud.full.store(true, std::sync::atomic::Ordering::Relaxed);
    app.store
        .set_instance("backup_cloud_last", &long_ago)
        .await
        .unwrap();
    post(&app, "/sicherung/cloud/jetzt", "").await;
    arrived(&app).await;
    assert!(open(&app, "/sicherung")
        .await
        .body
        .contains("Die Cloud ist voll"));
    cloud
        .full
        .store(false, std::sync::atomic::Ordering::Relaxed);
    crate::backups::next(&app).await.unwrap();
    arrived(&app).await;
    assert_eq!(cloud.names(), names);

    post(&app, "/sicherung/cloud/trennen", "").await;
    let password = app.store.instance("backup_cloud_password").await.unwrap();
    assert_eq!(password.as_deref(), Some(""));
    assert_eq!(cloud.names(), names, "what is there stays");
}

#[tokio::test]
async fn a_password_only_goes_out_encrypted() {
    let own = Disk::new("open");
    let mut config = Config::for_tests();
    config.allow_private = false;
    config.data_dir.clone_from(&own.0);
    let store = Store::open(&own.0.join("happenings.db")).await.unwrap();
    let app = App::new(config, store).unwrap();
    started(&app).await;
    key(&app, "").await;
    for (url, says) in [
        ("http://cloud.example.org/dav", "https://"),
        ("https://192.168.1.2/dav", "Heimnetz"),
        ("https://ada:geheim@cloud.example.org/", "Adresse"),
    ] {
        let form = format!("url={url}&user=ada&password=geheim");
        let answered = post(&app, "/sicherung/cloud", &form).await;
        assert!(answered.body.contains(says), "{url}");
    }
}

#[tokio::test]
async fn another_computer_fetches_with_the_link() {
    let own = Disk::new("link");
    let app = app(None, &own).await;
    let key = key(&app, "").await;
    let link = |page: &str| {
        let from = page.find("/sicherung/abholen/").expect("no link");
        let end = page[from..].find(['"', '<']).unwrap();
        page[from..from + end].to_owned()
    };
    let first = link(&post(&app, "/sicherung/link", "").await.body);
    let (status, copy) = bytes(&app, &first).await;
    assert_eq!(status, StatusCode::OK);
    assert!(opened(&copy, &key).is_some());
    for _ in 0..100 {
        if open(&app, "/sicherung")
            .await
            .body
            .contains("Zuletzt abgeholt")
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let page = open(&app, "/sicherung").await.body;
    assert!(page.contains("Zuletzt abgeholt") && !page.contains("/sicherung/abholen/"));

    let second = link(&post(&app, "/sicherung/link", "").await.body);
    assert_eq!(bytes(&app, &first).await.0, StatusCode::NOT_FOUND);
    assert_eq!(bytes(&app, &second).await.0, StatusCode::OK);
    post(&app, "/sicherung/link/aus", "").await;
    assert_eq!(bytes(&app, &second).await.0, StatusCode::NOT_FOUND);
    let empty = bytes(&app, "/sicherung/abholen/x").await;
    assert_eq!(empty.0, StatusCode::NOT_FOUND);
}
