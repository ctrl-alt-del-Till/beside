//! Copies of the library database for emergencies.
//!
//! Automatic copies go to `db-backups/` in the app data folder: one before every schema upgrade
//! (the only way back to an older version), one every 7 days. Two of each kind are kept.
//! A manual copy can be saved anywhere. Restoring puts the chosen file next to the database as
//! `library.db.restore`; it replaces the database at the next start, before anything opens it,
//! and the database it replaces is copied first.
//!
//! Copies are made with `VACUUM INTO`: consistent while the app runs (WAL), and compact.

use crate::errors::{err, err0};
use crate::library::Library;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State};

const DIR: &str = "db-backups";
const PREFIX: &str = "library-";
const KEEP: usize = 2;
const EVERY: Duration = Duration::from_secs(7 * 24 * 3600);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// Every 7 days.
    Auto,
    /// Before a schema upgrade.
    Update,
    /// The database a restore replaced.
    Restore,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Auto => "auto",
            Kind::Update => "update",
            Kind::Restore => "restore",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        [Kind::Auto, Kind::Update, Kind::Restore].into_iter().find(|k| k.name() == s)
    }
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub path: String,
    pub kind: Kind,
    /// Schema version of the copy.
    pub version: i64,
    /// Unix time in milliseconds.
    pub created: i64,
    pub bytes: u64,
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn backup_dir(db_path: &Path) -> PathBuf {
    db_path.parent().unwrap_or(Path::new(".")).join(DIR)
}

fn restore_path(db_path: &Path) -> PathBuf {
    db_path.with_extension("db.restore")
}

/// `library-<kind>-v<version>-<unix seconds>.db`
fn file_name(kind: Kind, version: i64, secs: i64) -> String {
    format!("{PREFIX}{}-v{version}-{secs}.db", kind.name())
}

fn parse_name(name: &str) -> Option<(Kind, i64, i64)> {
    let mut parts = name.strip_prefix(PREFIX)?.strip_suffix(".db")?.split('-');
    let kind = Kind::parse(parts.next()?)?;
    let version = parts.next()?.strip_prefix('v')?.parse().ok()?;
    let secs = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((kind, version, secs))
}

fn schema_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
}

/// Writes a compact copy of the open database to `target` (which must not exist yet).
fn vacuum_into(conn: &Connection, target: &Path) -> Result<(), String> {
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| err("dbbackup.write", e))?;
    }
    conn.execute("VACUUM INTO ?1", [target.to_string_lossy()]).map_err(|e| err("dbbackup.write", e))?;
    Ok(())
}

/// Copies the database at `db_path` into the backup folder; returns the copy's path.
fn copy_db(conn: &Connection, db_path: &Path, kind: Kind) -> Result<PathBuf, String> {
    let version = schema_version(conn).map_err(|e| err("dbbackup.write", e))?;
    let dir = backup_dir(db_path);
    let mut secs = now_secs();
    // Two copies in the same second (restore right after an update copy): keep both.
    while dir.join(file_name(kind, version, secs)).exists() {
        secs += 1;
    }
    let target = dir.join(file_name(kind, version, secs));
    vacuum_into(conn, &target)?;
    prune(&dir, kind);
    Ok(target)
}

/// All copies in the backup folder, newest first.
fn list_dir(dir: &Path) -> Vec<BackupInfo> {
    let mut out: Vec<BackupInfo> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let (kind, version, secs) = parse_name(&name)?;
            let bytes = e.metadata().ok()?.len();
            Some(BackupInfo { path: e.path().to_string_lossy().into_owned(), kind, version, created: secs * 1000, bytes })
        })
        .collect();
    out.sort_by_key(|b| std::cmp::Reverse(b.created));
    out
}

/// Keeps the newest `KEEP` copies of one kind.
fn prune(dir: &Path, kind: Kind) {
    for old in list_dir(dir).into_iter().filter(|b| b.kind == kind).skip(KEEP) {
        if let Err(e) = std::fs::remove_file(&old.path) {
            eprintln!("could not remove old database copy {}: {e}", old.path);
        }
    }
}

/// Removes the database file with its WAL and shared-memory files.
fn remove_db_files(db_path: &Path) -> std::io::Result<()> {
    for ext in ["db-wal", "db-shm"] {
        let p = db_path.with_extension(ext);
        if p.exists() {
            std::fs::remove_file(p)?;
        }
    }
    std::fs::remove_file(db_path)
}

/// At startup, before the database is opened: carries out a pending restore, then copies the
/// database if this version is about to upgrade its schema. Errors are logged, never fatal.
pub fn before_open(db_path: &Path) {
    if let Err(e) = apply_restore(db_path) {
        eprintln!("database restore failed: {e}");
    }
    if let Err(e) = before_upgrade(db_path) {
        eprintln!("database copy before upgrade failed: {e}");
    }
}

fn apply_restore(db_path: &Path) -> Result<(), String> {
    let pending = restore_path(db_path);
    if !pending.exists() {
        return Ok(());
    }
    if db_path.exists() {
        let conn = Connection::open(db_path).map_err(|e| err("dbbackup.write", e))?;
        copy_db(&conn, db_path, Kind::Restore)?;
        drop(conn);
        remove_db_files(db_path).map_err(|e| err("dbbackup.write", e))?;
    }
    std::fs::rename(&pending, db_path).map_err(|e| err("dbbackup.write", e))
}

fn before_upgrade(db_path: &Path) -> Result<(), String> {
    if !db_path.exists() {
        return Ok(());
    }
    let conn = Connection::open(db_path).map_err(|e| err("dbbackup.write", e))?;
    let version = schema_version(&conn).map_err(|e| err("dbbackup.write", e))?;
    if version > 0 && (version as usize) < crate::db::schema_target() {
        copy_db(&conn, db_path, Kind::Update)?;
    }
    Ok(())
}

/// Own read connection: a copy takes seconds and must not hold up the UI's connection.
fn open_live(db_path: &Path) -> Result<Connection, String> {
    Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| err("dbbackup.write", e))
}

/// Every 7 days (counted from the newest automatic copy, update copies included).
pub fn weekly(lib: &Library) {
    let db_path = lib.db_path_for_threads();
    let dir = backup_dir(&db_path);
    let newest = list_dir(&dir).into_iter().filter(|b| b.kind != Kind::Restore).map(|b| b.created).max();
    let due = newest.is_none_or(|ms| now_secs() * 1000 - ms >= EVERY.as_millis() as i64);
    if !due {
        return;
    }
    if let Err(e) = open_live(&db_path).and_then(|conn| copy_db(&conn, &db_path, Kind::Auto)) {
        eprintln!("weekly database copy failed: {e}");
    }
}

/// Checks that `path` is a BeSide database this version can open; returns its schema version.
fn check_copy(path: &Path) -> Result<i64, String> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| err0("dbbackup.not_beside"))?;
    let ok: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0)).map_err(|_| err0("dbbackup.not_beside"))?;
    if ok != "ok" {
        return Err(err0("dbbackup.damaged"));
    }
    let tables: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('tracks', 'albums', 'settings', 'playlists')",
            [],
            |r| r.get(0),
        )
        .map_err(|_| err0("dbbackup.not_beside"))?;
    let version = schema_version(&conn).map_err(|_| err0("dbbackup.not_beside"))?;
    if tables != 4 || version < 1 {
        return Err(err0("dbbackup.not_beside"));
    }
    if version as usize > crate::db::schema_target() {
        return Err(err0("dbbackup.too_new"));
    }
    Ok(version)
}

#[tauri::command]
pub fn db_backups(lib: State<'_, Library>) -> Vec<BackupInfo> {
    list_dir(&backup_dir(&lib.db_path_for_threads()))
}

/// Saves a copy where the user chose (the save dialog already asked about overwriting).
#[tauri::command]
pub async fn db_backup_save(path: String, app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let lib = app.state::<Library>();
        let target = PathBuf::from(&path);
        if target.exists() {
            std::fs::remove_file(&target).map_err(|e| err("dbbackup.write", e))?;
        }
        vacuum_into(&open_live(&lib.db_path_for_threads())?, &target)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Makes a copy in the backup folder now (kind "auto"; resets the 7 days).
#[tauri::command]
pub async fn db_backup_now(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let lib = app.state::<Library>();
        let db_path = lib.db_path_for_threads();
        copy_db(&open_live(&db_path)?, &db_path, Kind::Auto).map(|_| ())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Checks the chosen copy and puts it in place for the next start. The app restarts afterwards.
#[tauri::command]
pub async fn db_backup_restore(path: String, app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let lib = app.state::<Library>();
        let source = PathBuf::from(&path);
        check_copy(&source)?;
        let pending = restore_path(&lib.db_path_for_threads());
        if pending.exists() {
            std::fs::remove_file(&pending).map_err(|e| err("dbbackup.write", e))?;
        }
        // Through SQLite rather than a file copy: picks up a WAL file next to the source too.
        let src = Connection::open_with_flags(&source, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| err0("dbbackup.not_beside"))?;
        vacuum_into(&src, &pending)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn db_backups_reveal(lib: State<'_, Library>) -> Result<(), String> {
    let dir = backup_dir(&lib.db_path_for_threads());
    std::fs::create_dir_all(&dir).map_err(|e| err("files.reveal", e))?;
    tauri_plugin_opener::open_path(&dir, None::<&str>).map_err(|e| err("files.reveal", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_db(path: &Path) {
        let conn = crate::db::open(path).unwrap();
        conn.execute("INSERT INTO settings (key, value) VALUES ('marker', 'a')", []).unwrap();
    }

    fn marker(path: &Path) -> String {
        let conn = Connection::open(path).unwrap();
        conn.query_row("SELECT value FROM settings WHERE key = 'marker'", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn names_round_trip() {
        let n = file_name(Kind::Update, 24, 1_766_500_000);
        assert_eq!(n, "library-update-v24-1766500000.db");
        assert_eq!(parse_name(&n), Some((Kind::Update, 24, 1_766_500_000)));
        assert_eq!(parse_name("library-other-v1-1.db"), None);
        assert_eq!(parse_name("library-auto-v1-1-2.db"), None);
        assert_eq!(parse_name("notes.txt"), None);
    }

    #[test]
    fn keeps_two_of_each_kind() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("library.db");
        make_db(&db);
        let conn = Connection::open(&db).unwrap();
        for _ in 0..4 {
            copy_db(&conn, &db, Kind::Auto).unwrap();
        }
        copy_db(&conn, &db, Kind::Update).unwrap();
        let list = list_dir(&backup_dir(&db));
        assert_eq!(list.iter().filter(|b| b.kind == Kind::Auto).count(), 2);
        assert_eq!(list.iter().filter(|b| b.kind == Kind::Update).count(), 1);
        assert!(list.windows(2).all(|w| w[0].created >= w[1].created));
    }

    #[test]
    fn upgrade_copy_only_for_older_schema() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("library.db");
        make_db(&db);
        before_open(&db);
        assert!(list_dir(&backup_dir(&db)).is_empty(), "current schema: no copy");
        Connection::open(&db).unwrap().pragma_update(None, "user_version", 3).unwrap();
        before_open(&db);
        let list = list_dir(&backup_dir(&db));
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].kind, list[0].version), (Kind::Update, 3));
    }

    #[test]
    fn restore_replaces_and_keeps_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("library.db");
        make_db(&db);
        let saved = dir.path().join("saved.db");
        vacuum_into(&Connection::open(&db).unwrap(), &saved).unwrap();
        Connection::open(&db).unwrap().execute("UPDATE settings SET value = 'b' WHERE key = 'marker'", []).unwrap();

        assert_eq!(check_copy(&saved).unwrap() as usize, crate::db::schema_target());
        vacuum_into(&Connection::open(&saved).unwrap(), &restore_path(&db)).unwrap();
        before_open(&db);

        assert_eq!(marker(&db), "a");
        assert!(!restore_path(&db).exists());
        let list = list_dir(&backup_dir(&db));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind, Kind::Restore);
        assert_eq!(marker(Path::new(&list[0].path)), "b");
    }

    #[test]
    fn rejects_foreign_and_newer_files() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other.db");
        Connection::open(&other).unwrap().execute_batch("CREATE TABLE x (a); PRAGMA user_version = 5;").unwrap();
        assert_eq!(check_copy(&other).unwrap_err(), "err:dbbackup.not_beside");
        let text = dir.path().join("notes.db");
        std::fs::write(&text, "hello, not a database at all, just some text").unwrap();
        assert_eq!(check_copy(&text).unwrap_err(), "err:dbbackup.not_beside");

        // An older copy is fine: the migrations bring it up at the next start.
        let db = dir.path().join("library.db");
        make_db(&db);
        Connection::open(&db).unwrap().pragma_update(None, "user_version", 22).unwrap();
        assert_eq!(check_copy(&db).unwrap(), 22);

        Connection::open(&db).unwrap().pragma_update(None, "user_version", 9999).unwrap();
        assert_eq!(check_copy(&db).unwrap_err(), "err:dbbackup.too_new");
    }
}
