//! Copies of the database on another disk, once a day (ADR 0058).
//!
//! The other ways out of the house are in [`elsewhere`]. Where that disk is says whoever installs the program. The app says whether and how many.

use crate::{elsewhere, App};
use chrono::{DateTime, NaiveTime, Utc};
use happenings_store::KeptCopy;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How many copies stay; missing or empty: off.
const KEEP: &str = "backup_keep";
const LAST: &str = "backup_last";
const TROUBLE: &str = "backup_trouble";
/// Proves that the disk is there. Without it its folder is an empty one beside the database.
const MARK: &str = ".happenings-backup";
/// Not before this hour, so that a new day begins with a copy while nobody is around.
const HOUR: u32 = 3;
/// Without a good copy for so long an admin should know.
const LATE: chrono::Duration = chrono::Duration::hours(50);
pub const CHOICES: [usize; 3] = [7, 14, 30];

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("Diese Instanz kennt noch keine zweite Platte")]
    NoPlace,
    #[error("Die Platte ist nicht da. Ist sie angesteckt und eingehängt?")]
    Gone,
    #[error("Der Ordner liegt auf derselben Platte wie die Datenbank. Ist die andere angesteckt und eingehängt?")]
    SameDisk,
    #[error("Happenings darf auf der Platte nicht schreiben")]
    Forbidden,
    #[error("Die Platte ist voll")]
    Full,
    #[error("Die Kopie hat nicht geklappt: {0}")]
    Failed(std::io::Error),
    #[error(transparent)]
    Store(#[from] happenings_store::StoreError),
}

type Result<T, E = BackupError> = std::result::Result<T, E>;

fn because(e: std::io::Error) -> BackupError {
    use std::io::ErrorKind::*;
    match e.kind() {
        PermissionDenied | ReadOnlyFilesystem => BackupError::Forbidden,
        StorageFull | QuotaExceeded => BackupError::Full,
        NotFound => BackupError::Gone,
        _ => BackupError::Failed(e),
    }
}

/// For the page about it.
pub struct Status {
    /// How many copies stay. `None`: off.
    pub keep: Option<usize>,
    /// Whether whoever installed it named a place.
    pub place: bool,
    /// Why there is no copy now.
    pub trouble: Option<String>,
    /// The newest first.
    pub copies: Vec<KeptCopy>,
}

impl Status {
    pub fn keeps(&self, number: &usize) -> bool {
        self.keep.as_ref() == Some(number)
    }
}

async fn keep(app: &App) -> Result<Option<usize>> {
    let keep = app.store.instance(KEEP).await?;
    Ok(keep.and_then(|k| k.parse().ok()).filter(|k| *k > 0))
}

async fn last(app: &App) -> Result<Option<DateTime<Utc>>> {
    let last = app.store.instance(LAST).await?;
    Ok(last.and_then(|l| l.parse().ok()))
}

pub async fn status(app: &App) -> Result<Status> {
    let keep = keep(app).await?;
    let place = app.config.backup_dir.as_deref();
    let trouble = match (keep, place) {
        (Some(_), Some(folder)) => match marked(folder) {
            Err(e) => Some(e.to_string()),
            Ok(()) => app.store.instance(TROUBLE).await?.filter(|t| !t.is_empty()),
        },
        (Some(_), None) => Some(BackupError::NoPlace.to_string()),
        (None, _) => None,
    };
    Ok(Status {
        keep,
        place: place.is_some(),
        trouble,
        copies: place.map(happenings_store::kept).unwrap_or_default(),
    })
}

/// A disk or a cloud is on, and there has been no good copy there for days.
pub async fn late(app: &App, now: DateTime<Utc>) -> Result<bool> {
    let old = |last: Option<DateTime<Utc>>| last.is_none_or(|l| now - l > LATE);
    let disk = keep(app).await?.is_some() && old(last(app).await?);
    Ok(disk || elsewhere::connected(app).await? && old(elsewhere::last(app).await?))
}

/// Turns it on, off or to another number. Turning it on makes the first copy, so that whoever
/// does it sees at once whether it works.
pub async fn choose(app: &App, number: Option<usize>) -> Result<()> {
    let _one = app.backing_up.lock().await;
    let Some(number) = number else {
        return Ok(app.store.set_instance(KEEP, "").await?);
    };
    if keep(app).await?.is_none() {
        let folder = folder(app)?;
        separate(folder, &app.config.data_dir)?;
        std::fs::write(folder.join(MARK), "").map_err(because)?;
        copy(app, folder, number).await?;
    }
    Ok(app.store.set_instance(KEEP, &number.to_string()).await?)
}

/// A copy now, and what came of it is remembered.
pub async fn run(app: &App) -> Result<()> {
    let _one = app.backing_up.lock().await;
    let Some(number) = keep(app).await? else {
        return Ok(());
    };
    let done = async {
        let folder = folder(app)?;
        marked(folder)?;
        copy(app, folder, number).await
    }
    .await;
    if let Err(e) = &done {
        app.store.set_instance(TROUBLE, &e.to_string()).await?;
    }
    done
}

async fn copy(app: &App, folder: &Path, number: usize) -> Result<()> {
    let copy: PathBuf = app.store.keep_copy(folder, number).await.map_err(because)?;
    tracing::info!("copied the database to {}", copy.display());
    let now = Utc::now().to_rfc3339();
    app.store.set_instance(LAST, &now).await?;
    Ok(app.store.set_instance(TROUBLE, "").await?)
}

fn folder(app: &App) -> Result<&Path> {
    app.config.backup_dir.as_deref().ok_or(BackupError::NoPlace)
}

fn marked(folder: &Path) -> Result<()> {
    match folder.join(MARK).exists() {
        true => Ok(()),
        false => Err(BackupError::Gone),
    }
}

/// Copies beside the database do not help when its disk breaks.
fn separate(folder: &Path, data: &Path) -> Result<()> {
    let there = std::fs::metadata(folder).map_err(because)?;
    let own = std::fs::metadata(data).map_err(because)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // Tests have one disk only.
        if there.dev() == own.dev() && !cfg!(test) {
            return Err(BackupError::SameDisk);
        }
    }
    let _ = own;
    match there.is_dir() {
        true => Ok(()),
        false => Err(BackupError::Gone),
    }
}

/// Is there no copy of today yet?
pub fn due(last: Option<DateTime<Utc>>, now: DateTime<Utc>, tz: chrono_tz::Tz) -> bool {
    let local = now.with_timezone(&tz);
    let morning = NaiveTime::from_hms_opt(HOUR, 0, 0).unwrap_or_default();
    let day = |t: DateTime<Utc>| t.with_timezone(&tz).date_naive();
    match last {
        // A clock that was wrong must not stop copies for years.
        Some(l) if l <= now => {
            let overdue = (now - l).num_hours() >= 24;
            overdue || day(l) < day(now) && local.time() >= morning
        }
        _ => true,
    }
}

/// One look whether it is time.
pub async fn next(app: &App) -> Result<Duration> {
    let rest = Duration::from_secs(600);
    let mut disk = Ok(());
    if keep(app).await?.is_some() && due(last(app).await?, Utc::now(), app.config.tz) {
        disk = run(app).await;
    }
    // A missing disk must not keep a copy from the cloud.
    elsewhere::next(app).await?;
    disk.map(|()| rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn once_a_day_and_later_if_it_slept() {
        let tz = chrono_tz::Europe::Berlin;
        let at = |d, h| tz.with_ymd_and_hms(2027, 1, d, h, 0, 0).unwrap().to_utc();
        assert!(due(None, at(1, 12), tz));
        assert!(!due(Some(at(1, 3)), at(1, 23), tz));
        assert!(!due(Some(at(1, 12)), at(2, 2), tz));
        assert!(due(Some(at(1, 12)), at(2, 3), tz));
        // Was off over night.
        assert!(due(Some(at(1, 3)), at(5, 1), tz));
        // The clock was wrong.
        assert!(due(Some(at(9, 3)), at(5, 1), tz));
    }
}
