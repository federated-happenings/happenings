//! Copies of the database that leave the house: to a cloud, to another computer, as a download
//! (ADR 0058).
//!
//! All of them are encrypted with age for a key that only the admin has. The instance knows
//! its public half, so neither a cloud nor whoever finds a link can read a copy.

use crate::backups::due;
use crate::reader::{is_private_url, parse_address, PublicOnly};
use crate::{auth, App};
use age::secrecy::ExposeSecret;
use age::x25519::{Identity, Recipient};
use axum::body::Bytes;
use chrono::{DateTime, Utc};
use futures::Stream;
use reqwest::{header, Client, Method, RequestBuilder, StatusCode};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::OwnedMutexGuard;
use url::Url;

/// The public half of the key.
const KEY: &str = "backup_key";
/// When it was made.
const KEY_SINCE: &str = "backup_key_since";
const URL: &str = "backup_cloud_url";
const USER: &str = "backup_cloud_user";
const PASSWORD: &str = "backup_cloud_password";
/// What we put there, the oldest first. Nothing else there is ever deleted.
const NAMES: &str = "backup_cloud_names";
const LAST: &str = "backup_cloud_last";
const TRIED: &str = "backup_cloud_tried";
const TROUBLE: &str = "backup_cloud_trouble";
/// Digest of what is in the link for another computer.
const LINK: &str = "backup_link";
const FETCHED: &str = "backup_link_last";
/// So many stay in the cloud.
pub const KEPT: usize = 14;
/// After a failure the cloud has its peace for a while.
const PAUSE: chrono::Duration = chrono::Duration::hours(1);
const PIECE: usize = 64 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ElsewhereError {
    #[error("Dafür braucht es zuerst einen Schlüssel")]
    NoKey,
    #[error("Das ist keine Adresse, mit der ich etwas anfangen kann")]
    Address,
    #[error(
        "Die Adresse muss mit https:// anfangen, sonst liest unterwegs jemand das Passwort mit"
    )]
    Open,
    #[error("Diese Adresse liegt im Heimnetz. Das muss erst erlaubt werden, wer den Server betreut, weiß wie")]
    Private,
    #[error("Die Cloud ist nicht erreichbar")]
    Unreachable,
    #[error("Die Cloud nimmt Name und Passwort nicht an")]
    Login,
    #[error("Den Ordner gibt es in der Cloud nicht")]
    Folder,
    #[error("Unter dieser Adresse antwortet kein WebDAV")]
    NoWebDav,
    #[error("Die Cloud ist voll")]
    CloudFull,
    #[error("Die Cloud hat das Hochladen abgebrochen. Vielleicht ist sie voll")]
    Broken,
    #[error("In der Cloud kam nur ein Teil der Kopie an")]
    Partial,
    #[error("Die Cloud antwortet mit einem Fehler ({0})")]
    Refused(u16),
    #[error("Für die Kopie ist auf dem Server kein Platz")]
    Full,
    #[error("Die Kopie hat nicht geklappt: {0}")]
    Failed(io::Error),
    #[error(transparent)]
    Store(#[from] happenings_store::StoreError),
}

type Result<T, E = ElsewhereError> = std::result::Result<T, E>;

/// Empty is none.
async fn read(app: &App, key: &str) -> Result<Option<String>> {
    Ok(app.store.instance(key).await?.filter(|v| !v.is_empty()))
}

async fn time(app: &App, key: &str) -> Result<Option<DateTime<Utc>>> {
    Ok(read(app, key).await?.and_then(|t| t.parse().ok()))
}

async fn write(app: &App, all: &[(&str, &str)]) -> Result<()> {
    for (key, value) in all {
        app.store.set_instance(key, value).await?;
    }
    Ok(())
}

/// For the page about it.
pub struct Status {
    pub key: bool,
    pub key_since: Option<DateTime<Utc>>,
    pub cloud: Option<Cloud>,
    /// Whether another computer may fetch copies.
    pub link: bool,
    pub fetched: Option<DateTime<Utc>>,
}

pub struct Cloud {
    /// "cloud.example.org"
    pub host: String,
    pub last: Option<DateTime<Utc>>,
    pub trouble: Option<String>,
    /// One is on its way.
    pub busy: bool,
}

pub async fn status(app: &App) -> Result<Status> {
    let cloud = match read(app, URL).await? {
        Some(url) => Some(Cloud {
            host: Url::parse(&url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or(url),
            last: last(app).await?,
            trouble: read(app, TROUBLE).await?,
            busy: app.uploading.try_lock().is_err(),
        }),
        None => None,
    };
    Ok(Status {
        key: read(app, KEY).await?.is_some(),
        key_since: time(app, KEY_SINCE).await?,
        cloud,
        link: read(app, LINK).await?.is_some(),
        fetched: time(app, FETCHED).await?,
    })
}

pub async fn connected(app: &App) -> Result<bool, happenings_store::StoreError> {
    let url = app.store.instance(URL).await?;
    Ok(url.is_some_and(|u| !u.is_empty()))
}

pub async fn last(app: &App) -> Result<Option<DateTime<Utc>>, happenings_store::StoreError> {
    let last = app.store.instance(LAST).await?;
    Ok(last.and_then(|l| l.parse().ok()))
}

/// Makes a key and returns the half that opens copies. It is not kept, so nobody sees it again.
/// The link of the time before ends with the old key.
pub async fn new_key(app: &App) -> Result<String> {
    let key = Identity::generate();
    let (public, now) = (key.to_public().to_string(), Utc::now().to_rfc3339());
    no_link(app).await?;
    write(app, &[(KEY, &public), (KEY_SINCE, &now)]).await?;
    tracing::info!("copies of the database are encrypted for a new key from now on");
    Ok(key.to_string().expose_secret().to_owned())
}

/// An encrypted copy. Its file has no name any more and goes with it.
pub struct Sealed {
    file: File,
    pub bytes: u64,
    /// "happenings-20270101T030000123Z.db.age". Two in one second must not share a name: a
    /// failed one is deleted.
    pub name: String,
}

impl Sealed {
    /// Piece by piece. `done` runs once the last one is handed over.
    pub fn stream(
        self,
        done: impl FnOnce() + Send + 'static,
    ) -> impl Stream<Item = io::Result<Bytes>> + Send + 'static {
        let state = (self.file, self.bytes, Some(done));
        futures::stream::try_unfold(state, |(mut file, left, mut done)| async move {
            if left == 0 {
                return Ok(None);
            }
            let read = tokio::task::spawn_blocking(move || {
                let mut piece = vec![0; PIECE];
                let n = file.read(&mut piece)?;
                piece.truncate(n);
                Ok::<_, io::Error>((file, piece))
            });
            let (file, piece) = read.await.map_err(io::Error::other)??;
            if piece.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let left = left.saturating_sub(piece.len() as u64);
            if let (0, Some(done)) = (left, done.take_if(|_| left == 0)) {
                done();
            }
            Ok(Some((Bytes::from(piece), (file, left, done))))
        })
    }
}

/// A whole, checked and encrypted copy of now.
pub async fn seal(app: &App) -> Result<Sealed> {
    let key = read(app, KEY).await?.ok_or(ElsewhereError::NoKey)?;
    let key: Recipient = key.parse().map_err(|_| ElsewhereError::NoKey)?;
    let _one = app.backing_up.lock().await;
    let data = app.config.data_dir.clone();
    let here = tokio::runtime::Handle::current();
    // Encrypting takes the processor for a while.
    let work = tokio::task::spawn_blocking(move || {
        let folder = data.join("backups");
        fs::create_dir_all(&folder)?;
        // The store sweeps away what begins like this after a power cut.
        let part = folder.join(format!("passing-{}-sealed.part", std::process::id()));
        let done = encrypt(&here, &data.join("happenings.db"), &part, &key)
            .and_then(|()| File::open(&part));
        let gone = fs::remove_file(&part);
        let file = done?;
        gone?;
        Ok((file.metadata()?.len(), file))
    });
    let sealed: io::Result<_> = work.await.unwrap_or_else(|e| Err(io::Error::other(e)));
    let (bytes, file) = sealed.map_err(|e| match e.kind() {
        io::ErrorKind::StorageFull => ElsewhereError::Full,
        _ => ElsewhereError::Failed(e),
    })?;
    let name = format!(
        "happenings-{}.db.age",
        Utc::now().format("%Y%m%dT%H%M%S%3fZ")
    );
    Ok(Sealed { file, bytes, name })
}

fn encrypt(
    here: &tokio::runtime::Handle,
    database: &Path,
    target: &Path,
    key: &Recipient,
) -> io::Result<()> {
    let file = File::create(target)?;
    let to = std::iter::once(key as &dyn age::Recipient);
    let sealer = age::Encryptor::with_recipients(to).map_err(io::Error::other)?;
    let mut out = sealer.wrap_output(file)?;
    here.block_on(happenings_store::hand_out(database, &mut out))?;
    // Without this the end is missing, and nobody can tell a whole copy from a part.
    out.finish()?.sync_all()
}

/// A folder in a cloud and how to get in.
struct Folder {
    http: Client,
    url: Url,
    user: String,
    password: String,
}

fn failed(e: reqwest::Error) -> ElsewhereError {
    // Without the address: it may hold the name of the account.
    tracing::warn!(
        "cloud for copies: {:#}",
        anyhow::Error::from(e.without_url())
    );
    ElsewhereError::Unreachable
}

fn refused(status: StatusCode) -> ElsewhereError {
    match status.as_u16() {
        401 | 403 => ElsewhereError::Login,
        404 | 409 => ElsewhereError::Folder,
        405 | 501 => ElsewhereError::NoWebDav,
        507 => ElsewhereError::CloudFull,
        other => ElsewhereError::Refused(other),
    }
}

impl Folder {
    fn new(app: &App, address: &str, user: &str, password: &str) -> Result<Folder> {
        let mut url = parse_address(address).map_err(|_| ElsewhereError::Address)?;
        let private = app.config.allow_private;
        if !private && is_private_url(&url) {
            return Err(ElsewhereError::Private);
        }
        if !private && url.scheme() != "https" {
            return Err(ElsewhereError::Open);
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(ElsewhereError::Address);
        }
        url.set_query(None);
        url.set_fragment(None);
        if !url.path().ends_with('/') {
            url.set_path(&format!("{}/", url.path()));
        }
        // Nobody passes the password on to somewhere else. A large copy may take its time, but
        // something has to move.
        let mut http = Client::builder()
            .user_agent("Happenings")
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(6 * 3600))
            .no_gzip();
        if !private {
            http = http.dns_resolver(Arc::new(PublicOnly));
        }
        Ok(Folder {
            http: http.build().map_err(failed)?,
            url,
            user: user.to_owned(),
            password: password.to_owned(),
        })
    }

    async fn saved(app: &App) -> Result<Option<Folder>> {
        let Some(url) = read(app, URL).await? else {
            return Ok(None);
        };
        let user = read(app, USER).await?.unwrap_or_default();
        let password = read(app, PASSWORD).await?.unwrap_or_default();
        Folder::new(app, &url, &user, &password).map(Some)
    }

    fn ask(&self, method: &str, url: Url) -> RequestBuilder {
        let method = Method::from_bytes(method.as_bytes()).unwrap_or_default();
        let ask = self.http.request(method, url);
        ask.basic_auth(&self.user, Some(&self.password))
    }

    fn file(&self, name: &str) -> Result<Url> {
        self.url.join(name).map_err(|_| ElsewhereError::Address)
    }

    async fn send(&self, ask: RequestBuilder) -> Result<reqwest::Response> {
        ask.send().await.map_err(failed)
    }

    /// Whether it is there and lets us in. Makes the folder if only that is missing.
    async fn check(&self) -> Result<()> {
        let short = Duration::from_secs(30);
        let look = self.ask("PROPFIND", self.url.clone());
        let look = look.header("Depth", "0").timeout(short);
        match self.send(look).await?.status() {
            StatusCode::MULTI_STATUS => Ok(()),
            StatusCode::NOT_FOUND => {
                let make = self.ask("MKCOL", self.url.clone()).timeout(short);
                match self.send(make).await?.status() {
                    s if s.is_success() => Ok(()),
                    StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED => {
                        Err(ElsewhereError::Folder)
                    }
                    s => Err(refused(s)),
                }
            }
            // A page for people.
            s if s.is_success() || s.is_redirection() => Err(ElsewhereError::NoWebDav),
            s => Err(refused(s)),
        }
    }

    async fn put(&self, copy: Sealed) -> Result<()> {
        let (url, bytes) = (self.file(&copy.name)?, copy.bytes);
        let put = self
            .ask("PUT", url.clone())
            .header(header::CONTENT_LENGTH, bytes)
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .body(reqwest::Body::wrap_stream(copy.stream(|| ())));
        let sent = match self.send(put).await {
            Ok(r) if r.status().is_success() => self.whole(url.clone(), bytes).await,
            Ok(r) => Err(refused(r.status())),
            // Some hang up in the middle instead of saying why.
            Err(_) if self.check().await.is_ok() => Err(ElsewhereError::Broken),
            Err(e) => Err(e),
        };
        if sent.is_err() {
            let _ = self.send(self.ask("DELETE", url)).await;
        }
        sent
    }

    /// Not every server says how large a file is. One that says something else has lost a part.
    async fn whole(&self, url: Url, bytes: u64) -> Result<()> {
        let there = self.send(self.ask("HEAD", url)).await?;
        let size = there.headers().get(header::CONTENT_LENGTH);
        let size: Option<u64> = size.and_then(|s| s.to_str().ok()?.parse().ok());
        match size {
            Some(size) if there.status().is_success() && size != bytes => {
                Err(ElsewhereError::Partial)
            }
            _ => Ok(()),
        }
    }

    /// True if it is not there any more.
    async fn delete(&self, name: &str) -> Result<bool> {
        let s = self.send(self.ask("DELETE", self.file(name)?)).await?;
        Ok(s.status().is_success() || s.status() == StatusCode::NOT_FOUND)
    }
}

/// Remembers a cloud that lets us in and sends the first copy on its way.
pub async fn connect(app: &App, address: &str, user: &str, password: &str) -> Result<()> {
    if read(app, KEY).await?.is_none() {
        return Err(ElsewhereError::NoKey);
    }
    let folder = Folder::new(app, address, user, password)?;
    folder.check().await?;
    // What is on its way to another cloud ends first.
    let turn = app.uploading.clone().lock_owned().await;
    if read(app, URL).await?.as_deref() != Some(folder.url.as_str()) {
        write(app, &[(NAMES, ""), (LAST, "")]).await?;
    }
    write(
        app,
        &[
            (USER, user),
            (PASSWORD, password),
            (TROUBLE, ""),
            (URL, folder.url.as_str()),
        ],
    )
    .await?;
    set_off(app, turn);
    Ok(())
}

/// What is there stays there.
pub async fn disconnect(app: &App) -> Result<()> {
    let all = [URL, USER, PASSWORD, NAMES, LAST, TRIED, TROUBLE];
    write(app, &all.map(|key| (key, ""))).await
}

/// A copy now, unless one is on its way. Nobody has to wait for it.
pub fn upload_now(app: &App) {
    if let Ok(turn) = app.uploading.clone().try_lock_owned() {
        set_off(app, turn);
    }
}

fn set_off(app: &App, turn: OwnedMutexGuard<()>) {
    let app = app.clone();
    tokio::spawn(async move {
        if let Err(e) = upload(&app, turn).await {
            tracing::warn!("copy for the cloud: {e}");
        }
    });
}

async fn upload(app: &App, _turn: OwnedMutexGuard<()>) -> Result<()> {
    let Some(folder) = Folder::saved(app).await? else {
        return Ok(());
    };
    write(app, &[(TRIED, &Utc::now().to_rfc3339())]).await?;
    let sent = async {
        let copy = seal(app).await?;
        let name = copy.name.clone();
        folder.put(copy).await?;
        Ok(name)
    }
    .await;
    // Disconnected or changed while it was on its way: nothing here is about it any more.
    if read(app, URL).await?.as_deref() != Some(folder.url.as_str()) {
        return sent.map(|_| ());
    }
    let name = match sent {
        Ok(name) => name,
        Err(e) => {
            write(app, &[(TROUBLE, &e.to_string())]).await?;
            return Err(e);
        }
    };
    let names = read(app, NAMES).await?.unwrap_or_default();
    let mut names: Vec<String> = names.lines().map(str::to_owned).collect();
    names.push(name);
    let now = Utc::now().to_rfc3339();
    write(
        app,
        &[(NAMES, &names.join("\n")), (LAST, &now), (TROUBLE, "")],
    )
    .await?;
    while names.len() > KEPT && folder.delete(&names[0]).await? {
        names.remove(0);
        write(app, &[(NAMES, &names.join("\n"))]).await?;
    }
    Ok(())
}

/// One look whether it is time for the cloud.
pub async fn next(app: &App) -> Result<(), happenings_store::StoreError> {
    let now = Utc::now();
    let tried = app.store.instance(TRIED).await?;
    let tried: Option<DateTime<Utc>> = tried.and_then(|t| t.parse().ok());
    let rests = tried.is_some_and(|t| t <= now && now - t < PAUSE);
    if connected(app).await? && !rests && due(last(app).await?, now, app.config.tz) {
        upload_now(app);
    }
    Ok(())
}

/// A new address for another computer. The one before stops working.
pub async fn new_link(app: &App) -> Result<String> {
    if read(app, KEY).await?.is_none() {
        return Err(ElsewhereError::NoKey);
    }
    let token = auth::token().map_err(|e| ElsewhereError::Failed(io::Error::other(e)))?;
    write(app, &[(LINK, &auth::digest(&token)), (FETCHED, "")]).await?;
    Ok(format!(
        "{}/sicherung/abholen/{token}",
        app.config.public_url
    ))
}

pub async fn no_link(app: &App) -> Result<()> {
    write(app, &[(LINK, ""), (FETCHED, "")]).await
}

pub async fn opens(app: &App, token: &str) -> Result<bool> {
    let link = read(app, LINK).await?;
    Ok(link.is_some_and(|l| auth::same_token(&l, &auth::digest(token))))
}

pub async fn fetched(app: &App) -> Result<()> {
    write(app, &[(FETCHED, &Utc::now().to_rfc3339())]).await
}
