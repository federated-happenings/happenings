//! A copy of the database before an update changes it.
//!
//! Migrations cannot be taken back, and updates may come at night without anybody watching.
//! Without a copy nothing is migrated.
//!
//! And a copy for somewhere else, whenever somebody asks for one ([`hand_out`]).

use crate::{Result, Store, StoreError};
use chrono::{DateTime, NaiveDateTime, Utc};
use sqlx::migrate::Migrator;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{ConnectOptions, Connection, SqlitePool};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Few, because deleted accounts live on in them.
const KEPT: usize = 3;
const FOLDER: &str = "backups";
const UNFINISHED: &str = "unfinished.part";
/// Begins the name of a copy that is only passing through.
const PASSING: &str = "passing-";
const LEFT_BEHIND: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// Runs what is pending, after copying a database that already has something in it.
pub(crate) async fn migrate(db: &SqlitePool, path: &Path, migrator: &Migrator) -> Result<()> {
    let applied = applied(db).await?;
    let pending = migrator.iter().any(|m| !applied.contains(&m.version));
    let schema = applied.iter().max().copied();
    let copy = match schema {
        Some(schema) if pending => {
            let copy = copy(db, path, schema).await.map_err(StoreError::Backup)?;
            tracing::info!(
                "copied the database to {} before updating it",
                copy.display()
            );
            Some(copy)
        }
        _ => None,
    };
    migrator.run(db).await?;
    if let Some(copy) = copy {
        tidy(&copy);
    }
    Ok(())
}

async fn applied(db: &SqlitePool) -> Result<Vec<i64>> {
    let known: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(db)
    .await?;
    if !known {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_scalar("SELECT version FROM _sqlx_migrations")
        .fetch_all(db)
        .await?)
}

/// `backups/happenings-20261227T145239Z-schema-26.db` beside the database.
async fn copy(db: &SqlitePool, path: &Path, schema: i64) -> io::Result<PathBuf> {
    let folder = path.with_file_name(FOLDER);
    fs::create_dir_all(&folder)?;
    let unfinished = folder.join(UNFINISHED);
    let written = write(db, path, &unfinished).await;
    if written.is_err() {
        // It may have filled the disk.
        let _ = fs::remove_file(&unfinished);
    }
    written?;

    let now = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
    let done = folder.join(format!("happenings-{now}-schema-{schema}.db"));
    fs::rename(&unfinished, &done)?;
    #[cfg(unix)]
    fs::File::open(&folder)?.sync_all()?;

    // One per schema: a container that restarts after every failed update must not fill the disk.
    for (other, of) in copies(&folder) {
        if of == schema && other != done {
            remove(&other);
        }
    }
    Ok(done)
}

async fn write(db: &SqlitePool, path: &Path, target: &Path) -> io::Result<()> {
    // SQLite takes an existing file if it is empty. So nobody but the readers of the
    // database can read the copy, not even while it is written.
    let file = fs::File::create(target)?;
    file.set_permissions(fs::metadata(path)?.permissions())?;
    fill(db, &file, target).await
}

/// Writes the database into the empty `file` at `target` and looks whether it is sound.
async fn fill(db: &SqlitePool, file: &fs::File, target: &Path) -> io::Result<()> {
    let name = target
        .to_str()
        .ok_or_else(|| io::Error::other("the path of the data folder is not UTF-8"))?;
    let written = sqlx::query("VACUUM INTO ?").bind(name).execute(db).await;
    written.map_err(|e| match &e {
        // SQLITE_FULL
        sqlx::Error::Database(d) if d.code().as_deref() == Some("13") => {
            io::Error::new(io::ErrorKind::StorageFull, e)
        }
        _ => io::Error::other(e),
    })?;
    file.sync_all()?;

    // An empty file is a sound database to SQLite.
    if file.metadata()?.len() == 0 {
        return Err(io::Error::other("the copy is empty"));
    }
    let mut copy = SqliteConnectOptions::new()
        .filename(target)
        .read_only(true)
        .connect()
        .await
        .map_err(io::Error::other)?;
    let state: String = sqlx::query_scalar("PRAGMA quick_check(1)")
        .fetch_one(&mut copy)
        .await
        .map_err(io::Error::other)?;
    copy.close().await.map_err(io::Error::other)?;
    match state.as_str() {
        "ok" => Ok(()),
        _ => Err(io::Error::other(format!("the copy is damaged: {state}"))),
    }
}

/// Writes a whole and checked copy of the database at `path` to `out`, while the program may be
/// running. Nothing stays behind, and nothing is written if the copy is not sound.
pub async fn hand_out(path: &Path, out: &mut impl io::Write) -> io::Result<u64> {
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .busy_timeout(std::time::Duration::from_secs(30)),
        )
        .await
        .map_err(io::Error::other)?;
    let folder = path.with_file_name(FOLDER);
    fs::create_dir_all(&folder)?;
    sweep(&folder);
    let passing = folder.join(format!("{PASSING}{}.part", std::process::id()));
    let written = write(&db, path, &passing).await;
    db.close().await;
    let sent = written.and_then(|()| {
        let sent = io::copy(&mut fs::File::open(&passing)?, out)?;
        out.flush()?;
        Ok(sent)
    });
    let _ = fs::remove_file(&passing);
    sent
}

/// A copy on another disk.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptCopy {
    pub path: PathBuf,
    pub at: DateTime<Utc>,
    pub bytes: u64,
}

const STAMP: &str = "%Y%m%dT%H%M%SZ";

/// The copies [`Store::keep_copy`] made in this folder, the newest first.
pub fn kept(folder: &Path) -> Vec<KeptCopy> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<KeptCopy> = all
        .filter_map(|f| {
            let name = f.file_name();
            let stamp = name.to_str()?.strip_prefix("happenings-")?;
            let at = NaiveDateTime::parse_from_str(stamp.strip_suffix(".db")?, STAMP).ok()?;
            Some(KeptCopy {
                path: f.path(),
                at: at.and_utc(),
                bytes: f.metadata().ok()?.len(),
            })
        })
        .collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.at));
    all
}

impl Store {
    /// A whole and checked copy in this folder, and only then all but the newest `keep` go.
    pub async fn keep_copy(&self, folder: &Path, keep: usize) -> io::Result<PathBuf> {
        sweep(folder);
        let part = folder.join(format!("{PASSING}{}.part", std::process::id()));
        let written = async {
            let file = fs::File::create(&part)?;
            // Disks for all kinds of computers know no permissions.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
            }
            fill(&self.db, &file, &part).await
        }
        .await;
        if written.is_err() {
            let _ = fs::remove_file(&part);
        }
        written?;
        let now = Utc::now().format(STAMP);
        let done = folder.join(format!("happenings-{now}.db"));
        fs::rename(&part, &done)?;
        // Not every file system can do this for a folder.
        #[cfg(unix)]
        let _ = fs::File::open(folder).and_then(|f| f.sync_all());
        let old = kept(folder).into_iter().filter(|c| c.path != done);
        for c in old.skip(keep.saturating_sub(1)) {
            remove(&c.path);
        }
        Ok(done)
    }
}

/// Copies that were interrupted, by a power cut or an impatient person.
fn sweep(folder: &Path) {
    let old = |f: &fs::DirEntry| {
        let name = f.file_name();
        let age = f.metadata().and_then(|m| m.modified()).ok()?.elapsed().ok();
        Some(name.to_str()?.starts_with(PASSING) && age? > LEFT_BEHIND)
    };
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    for f in all.filter(|f| old(f) == Some(true)) {
        remove(&f.path());
    }
}

/// Only what this module wrote; copies an admin puts here under other names stay.
fn copies(folder: &Path) -> Vec<(PathBuf, i64)> {
    let schema = |name: &str| {
        let name = name.strip_prefix("happenings-")?.strip_suffix(".db")?;
        name.split_once("-schema-")?.1.parse().ok()
    };
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| Some((f.path(), schema(f.file_name().to_str()?)?)))
        .collect()
}

/// Called after the migrations went well. The clock may be wrong, the schema only grows.
fn tidy(newest: &Path) {
    let Some(folder) = newest.parent() else {
        return;
    };
    let mut others = copies(folder);
    others.retain(|(path, _)| path != newest);
    others.sort_by_key(|(_, schema)| std::cmp::Reverse(*schema));
    for (path, _) in others.iter().skip(KEPT - 1) {
        remove(path);
    }
}

fn remove(copy: &Path) {
    if let Err(e) = fs::remove_file(copy) {
        tracing::warn!("cannot delete the old copy {}: {e}", copy.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::migrate::{Migration, MigrationType};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("happenings-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        fn database(&self) -> PathBuf {
            self.0.join("happenings.db")
        }

        fn backups(&self) -> PathBuf {
            self.0.join(FOLDER)
        }

        fn schemas(&self) -> Vec<i64> {
            let mut all: Vec<i64> = copies(&self.backups()).iter().map(|c| c.1).collect();
            all.sort();
            all
        }

        /// What a start of a version with these migrations does.
        async fn start(&self, migrations: &[&'static str]) -> Result<()> {
            let db = open(&self.database()).await;
            let done = migrate(&db, &self.database(), &migrator(migrations)).await;
            db.close().await;
            done
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const NOTE: &str = "CREATE TABLE note (text TEXT); INSERT INTO note VALUES ('kept');";
    const EMPTIED: &str = "DELETE FROM note;";
    const BROKEN: &str = "DELETE FROM nothing;";

    fn migrator(sql: &[&'static str]) -> Migrator {
        let all: Vec<Migration> = sql
            .iter()
            .zip(1..)
            .map(|(sql, version)| {
                let kind = MigrationType::Simple;
                Migration::new(version, "test".into(), kind, (*sql).into(), false)
            })
            .collect();
        Migrator {
            migrations: all.into(),
            ..Migrator::DEFAULT
        }
    }

    async fn open(path: &Path) -> SqlitePool {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
        SqlitePoolOptions::new()
            .connect_with(options)
            .await
            .unwrap()
    }

    async fn notes(path: &Path) -> i64 {
        let db = open(path).await;
        let n = sqlx::query_scalar("SELECT count(*) FROM note")
            .fetch_one(&db)
            .await
            .unwrap();
        db.close().await;
        n
    }

    #[tokio::test]
    async fn a_copy_only_when_an_update_changes_something() {
        let folder = Folder::new("only-when");
        folder.start(&[NOTE]).await.unwrap();
        folder.start(&[NOTE]).await.unwrap();
        assert!(!folder.backups().exists(), "new or unchanged: no copy");

        folder.start(&[NOTE, EMPTIED]).await.unwrap();
        assert_eq!(folder.schemas(), [1]);
        assert_eq!(notes(&folder.database()).await, 0);

        // Back to before the update, as docs/deployment.md says.
        let copy = &copies(&folder.backups())[0].0;
        fs::copy(copy, folder.database()).unwrap();
        folder.start(&[NOTE]).await.unwrap();
        assert_eq!(notes(&folder.database()).await, 1);
    }

    #[tokio::test]
    async fn without_a_copy_nothing_is_migrated() {
        let folder = Folder::new("no-copy");
        folder.start(&[NOTE]).await.unwrap();
        fs::write(folder.backups(), "in the way").unwrap();
        let error = folder.start(&[NOTE, EMPTIED]).await.unwrap_err();
        assert!(matches!(error, StoreError::Backup(_)), "{error}");
        assert_eq!(notes(&folder.database()).await, 1);
    }

    #[tokio::test]
    async fn failed_updates_do_not_pile_up() {
        let folder = Folder::new("failed");
        folder.start(&[NOTE]).await.unwrap();
        fs::create_dir_all(folder.backups()).unwrap();
        fs::write(folder.backups().join(UNFINISHED), "power cut").unwrap();
        let earlier = folder
            .backups()
            .join("happenings-20200101T000000Z-schema-1.db");
        fs::write(&earlier, "").unwrap();
        for _ in 0..3 {
            let failed = folder.start(&[NOTE, BROKEN]).await;
            assert!(matches!(failed, Err(StoreError::Migration(_))));
        }
        assert!(!earlier.exists());
        assert_eq!(folder.schemas(), [1]);
        assert_eq!(fs::read_dir(folder.backups()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn the_last_few_stay() {
        let folder = Folder::new("few");
        let all = [NOTE, "SELECT 1;", "SELECT 1;", "SELECT 1;", "SELECT 1;"];
        folder.start(&all[..1]).await.unwrap();
        fs::create_dir_all(folder.backups()).unwrap();
        fs::write(folder.backups().join("mine.db"), "").unwrap();
        for n in 2..=all.len() {
            folder.start(&all[..n]).await.unwrap();
        }
        assert_eq!(folder.schemas(), [2, 3, 4]);
        assert!(folder.backups().join("mine.db").exists());
    }

    #[tokio::test]
    async fn a_copy_is_handed_out_while_the_database_is_open() {
        let folder = Folder::new("hand-out");
        folder.start(&[NOTE]).await.unwrap();
        let open = open(&folder.database()).await;
        let mut out = Vec::new();
        let sent = hand_out(&folder.database(), &mut out).await.unwrap();
        assert_eq!(sent, out.len() as u64);
        let elsewhere = folder.0.join("elsewhere.db");
        fs::write(&elsewhere, out).unwrap();
        assert_eq!(notes(&elsewhere).await, 1);
        open.close().await;
        let left = fs::read_dir(folder.backups()).unwrap().count();
        assert_eq!(left, 0, "nothing stays behind");
    }

    #[tokio::test]
    async fn copies_on_another_disk_come_and_go() {
        let disk = Folder::new("disk");
        let own = Folder::new("own");
        let store = Store::open(&own.database()).await.unwrap();
        for day in 1..=4 {
            fs::write(
                disk.0.join(format!("happenings-2020010{day}T030000Z.db")),
                "",
            )
            .unwrap();
        }
        fs::write(disk.0.join("mine.db"), "").unwrap();
        let done = store.keep_copy(&disk.0, 3).await.unwrap();
        let there = kept(&disk.0);
        assert_eq!(there.len(), 3);
        assert_eq!(there[0].path, done);
        assert!(there[0].bytes > 0 && there[2].path.ends_with("happenings-20200103T030000Z.db"));
        assert!(disk.0.join("mine.db").exists());

        // The disk is gone: nothing else is touched.
        assert!(store.keep_copy(&disk.0.join("gone"), 1).await.is_err());
        assert_eq!(kept(&disk.0).len(), 3);
    }

    #[tokio::test]
    async fn no_database_no_copy() {
        let folder = Folder::new("nothing");
        let mut out = Vec::new();
        assert!(hand_out(&folder.database(), &mut out).await.is_err());
        assert!(out.is_empty() && !folder.database().exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_copy_is_as_private_as_the_database() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new("private");
        folder.start(&[NOTE]).await.unwrap();
        fs::set_permissions(folder.database(), fs::Permissions::from_mode(0o600)).unwrap();
        folder.start(&[NOTE, EMPTIED]).await.unwrap();
        let copy = &copies(&folder.backups())[0].0;
        let mode = fs::metadata(copy).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
