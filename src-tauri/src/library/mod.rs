//! Music library: folders, background scanning and Tauri commands.

pub mod analysis;
pub mod artist_info;
pub mod automix;
pub mod camelot;
pub mod compilations;
pub mod cover_search;
pub mod covers;
pub mod discogs;
pub mod doctor;
pub mod dj;
pub mod duplicates;
pub mod edit;
pub mod loudness;
pub mod lyrics;
pub mod playlist_files;
pub mod playlists;
pub mod quality;
pub mod rating;
pub mod safety;
pub mod recommend;
pub mod release_type;
pub mod scanner;
pub mod search;
pub mod smart;
pub mod stats;
pub mod tag_writer;
pub mod tags;
pub mod views;
pub mod watcher;

use crate::db;
use crate::playback::PlayableTrack;
use crate::playback::convert::ReplayGain;
use rusqlite::{Connection, params};
use scanner::{ScanPhase, ScanProgress, Scope};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};
use watcher::FolderWatcher;

/// "1": ratings and comments are also written into the files.
pub const SETTING_WRITE_BACK: &str = "tags.write_back";
pub const EVENT_SCAN_PROGRESS: &str = "library://scan-progress";
pub const EVENT_SCAN_FINISHED: &str = "library://scan-finished";
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

pub struct Library {
    db_path: PathBuf,
    pub cover_dir: PathBuf,
    /// Connection for UI commands. The scanner uses its own one (WAL mode).
    conn: Mutex<Connection>,
    scanning: Arc<AtomicBool>,
    queue: Arc<Mutex<ScanQueue>>,
    cancel: Arc<AtomicBool>,
    watcher: Mutex<Option<FolderWatcher>>,
    /// Search word list, keyed by the database state it was built from.
    vocab: Mutex<search::VocabCache>,
    analysis: analysis::AnalysisState,
    quality: quality::QualityState,
    loudness: loudness::LoudnessState,
}

/// Scan requests waiting for the scan thread. A full scan supersedes the other folder scans;
/// the Navidrome sync runs after them.
#[derive(Default)]
struct ScanQueue {
    full: bool,
    subtrees: Vec<PathBuf>,
    remote: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Job {
    Local(Scope),
    Remote,
}

impl ScanQueue {
    fn take(&mut self) -> Option<Job> {
        if std::mem::take(&mut self.full) {
            self.subtrees.clear();
            Some(Job::Local(Scope::Full))
        } else if !self.subtrees.is_empty() {
            Some(Job::Local(Scope::Subtrees(watcher::collapse_nested(std::mem::take(&mut self.subtrees)))))
        } else if std::mem::take(&mut self.remote) {
            Some(Job::Remote)
        } else {
            None
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStatus {
    pub folders: Vec<String>,
    pub track_count: i64,
    pub album_count: i64,
    pub scanning: bool,
}

impl Library {
    pub fn open(db_path: PathBuf, cover_dir: PathBuf) -> rusqlite::Result<Self> {
        let conn = db::open(&db_path)?;
        Ok(Self {
            db_path,
            cover_dir,
            conn: Mutex::new(conn),
            scanning: Arc::new(AtomicBool::new(false)),
            queue: Arc::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            watcher: Mutex::new(None),
            vocab: Mutex::new(None),
            analysis: Default::default(),
            quality: Default::default(),
            loudness: Default::default(),
        })
    }

    /// For work on another thread with its own connection.
    pub fn db_path_for_threads(&self) -> PathBuf {
        self.db_path.clone()
    }

    /// App data folder (the database lives there).
    pub fn data_dir(&self) -> PathBuf {
        self.db_path.parent().map(Path::to_path_buf).unwrap_or_default()
    }

    fn status(&self) -> Result<LibraryStatus, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string());
        Ok(LibraryStatus {
            folders: folders(&conn).map_err(|e| e.to_string())?,
            track_count: count("SELECT COUNT(*) FROM tracks")?,
            album_count: count("SELECT COUNT(*) FROM albums")?,
            scanning: self.scanning.load(Ordering::SeqCst),
        })
    }

    /// Queues a scan and starts the scan thread if it is idle.
    /// A full scan cancels a running one, which then starts over; subtree scans just queue up.
    pub fn request_scan(&self, app: AppHandle, scope: Scope) {
        let mut queue = self.queue.lock().expect("scan queue poisoned");
        match scope {
            Scope::Full => {
                queue.full = true;
                // A full scan (app start, folders changed) also brings Navidrome up to date.
                queue.remote = crate::navidrome::current().is_some();
                self.cancel.store(true, Ordering::SeqCst);
            }
            Scope::Subtrees(dirs) => queue.subtrees.extend(dirs),
        }
        self.start_scan_thread(app, queue);
    }

    /// Syncs with Navidrome in the scan thread (after any folder scan that is waiting).
    pub fn request_remote_sync(&self, app: AppHandle) {
        let mut queue = self.queue.lock().expect("scan queue poisoned");
        queue.remote = true;
        self.start_scan_thread(app, queue);
    }

    fn start_scan_thread(&self, app: AppHandle, queue: std::sync::MutexGuard<'_, ScanQueue>) {
        // Checked under the queue lock, so the thread cannot stop between push and check.
        if self.scanning.swap(true, Ordering::SeqCst) {
            return;
        }
        drop(queue);

        let db_path = self.db_path.clone();
        let cover_dir = self.cover_dir.clone();
        let scanning = self.scanning.clone();
        let queue = self.queue.clone();
        let cancel = self.cancel.clone();
        std::thread::Builder::new()
            .name("library-scan".into())
            .spawn(move || {
                loop {
                    let job = {
                        let mut q = queue.lock().expect("scan queue poisoned");
                        match q.take() {
                            Some(job) => job,
                            None => {
                                scanning.store(false, Ordering::SeqCst);
                                break;
                            }
                        }
                    };
                    cancel.store(false, Ordering::SeqCst);
                    let scope = match job {
                        Job::Local(scope) => scope,
                        Job::Remote => {
                            let Some(config) = crate::navidrome::current() else { continue };
                            let mut throttle = ProgressThrottle::default();
                            let result = db::open(&db_path).map_err(|e| e.to_string()).and_then(|mut conn| {
                                crate::navidrome::sync::sync(&mut conn, &config, &cover_dir, &cancel, |p| {
                                    if throttle.should_emit(p) {
                                        let _ = app.emit(EVENT_SCAN_PROGRESS, p);
                                    }
                                })
                            });
                            if let Err(err) = &result {
                                eprintln!("navidrome sync failed: {err}");
                            }
                            crate::navidrome::commands::finished(&app, &result);
                            // Views refresh as after a scan; a failed sync is shown in the settings only.
                            let _ = app.emit(EVENT_SCAN_FINISHED, Ok::<_, String>(result.unwrap_or_default()));
                            continue;
                        }
                    };
                    let result = db::open(&db_path).and_then(|mut conn| {
                        let dirs: Vec<PathBuf> = folders(&conn)?.into_iter().map(PathBuf::from).collect();
                        let mut throttle = ProgressThrottle::default();
                        scanner::scan(&mut conn, &dirs, &scope, &cover_dir, &cancel, |p| {
                            if throttle.should_emit(p) {
                                let _ = app.emit(EVENT_SCAN_PROGRESS, p);
                            }
                        })
                    });
                    // A cancelled scan is followed by the full scan that cancelled it.
                    if matches!(&result, Ok(summary) if summary.cancelled) {
                        continue;
                    }
                    let payload = result.map_err(|e| e.to_string());
                    if let Err(err) = &payload {
                        eprintln!("library scan failed: {err}");
                    }
                    let _ = app.emit(EVENT_SCAN_FINISHED, payload);
                }
            })
            .expect("failed to spawn scan thread");
    }

    /// (Re)starts watching the current music folders.
    pub fn restart_watcher(&self, app: &AppHandle) {
        let dirs: Vec<PathBuf> = match self.conn.lock().map(|c| folders(&c)) {
            Ok(Ok(f)) => f.into_iter().map(PathBuf::from).collect(),
            _ => return,
        };
        let handle = app.clone();
        let watcher = watcher::start(&dirs, move |changed| {
            handle.state::<Library>().request_scan(handle.clone(), Scope::Subtrees(changed));
        });
        match watcher {
            Ok(w) => *self.watcher.lock().expect("watcher poisoned") = Some(w),
            Err(err) => eprintln!("folder watcher failed: {err}"),
        }
    }
}

pub(crate) fn folders(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT path FROM music_folders ORDER BY path COLLATE NOCASE")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// Adds a folder unless it is already covered. Folders inside the new one are replaced by it.
fn add_folder(conn: &Connection, path: &Path) -> Result<(), String> {
    if !path.is_dir() {
        return Err(crate::errors::err("library.folder_not_found", path.display()));
    }
    let existing = folders(conn).map_err(|e| e.to_string())?;
    if let Some(parent) = existing.iter().find(|f| path.starts_with(f)) {
        return Err(crate::errors::err("library.folder_inside", parent));
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    for child in existing.iter().filter(|f| Path::new(f).starts_with(path)) {
        conn.execute("DELETE FROM music_folders WHERE path = ?1", [child]).map_err(|e| e.to_string())?;
    }
    conn.execute(
        "INSERT INTO music_folders (path, added_at) VALUES (?1, ?2)",
        params![path.to_string_lossy(), now],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Emits phase changes immediately and other progress at most every `PROGRESS_INTERVAL`.
#[derive(Default)]
struct ProgressThrottle {
    last: Option<(Instant, ScanPhase)>,
}

impl ProgressThrottle {
    fn should_emit(&mut self, p: &ScanProgress) -> bool {
        let now = Instant::now();
        let emit = match self.last {
            None => true,
            Some((at, phase)) => phase != p.phase || p.done == p.total || now - at >= PROGRESS_INTERVAL,
        };
        if emit {
            self.last = Some((now, p.phase));
        }
        emit
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSummary {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub year: Option<i64>,
    pub track_count: i64,
    /// Cover cache key, `None` if the album has no cover (yet).
    pub cover: Option<String>,
}

fn list_albums_query(conn: &Connection) -> rusqlite::Result<Vec<AlbumSummary>> {
    let mut stmt = conn.prepare_cached(
        "SELECT a.id, a.title, a.artist, a.year, COUNT(t.id), NULLIF(a.cover_path, '')
         FROM albums a JOIN tracks t ON t.album_id = a.id
         GROUP BY a.id
         ORDER BY a.artist_key, a.year, a.title_key",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(AlbumSummary {
            id: r.get(0)?,
            title: r.get(1)?,
            artist: r.get(2)?,
            year: r.get(3)?,
            track_count: r.get(4)?,
            cover: r.get(5)?,
        })
    })?;
    rows.collect()
}

const PLAYABLE_COLUMNS: &str = "t.id, t.path, t.title, t.artist, t.album, t.album_id, t.duration_ms, t.format,
     NULLIF(a.cover_path, ''), t.rg_track_gain, t.rg_track_peak, t.rg_album_gain, t.rg_album_peak, t.explicit, t.sample_rate, t.bit_depth,
     t.remote_id, t.analyzed_rg_track_gain, t.analyzed_rg_track_peak, t.analyzed_rg_album_gain, t.analyzed_rg_album_peak";

fn playable_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PlayableTrack> {
    let path: String = r.get(1)?;
    // The song id is enough for streaming; the file suffix tells the decoders the format.
    let fallback = r.get::<_, Option<String>>(16)?.map(|id| {
        let suffix = Path::new(&path).extension().and_then(|e| e.to_str()).unwrap_or("flac").to_string();
        crate::navidrome::song_path("_", &id, &suffix)
    });
    Ok(PlayableTrack {
        id: r.get(0)?,
        fallback,
        path,
        title: r.get(2)?,
        artist: r.get(3)?,
        album: r.get(4)?,
        album_id: r.get(5)?,
        duration_ms: r.get::<_, i64>(6)?.max(0) as u64,
        format: r.get(7)?,
        cover: r.get(8)?,
        explicit: r.get(13)?,
        automix: false,
        live: false,
        sample_rate: r.get(14)?,
        bit_depth: r.get(15)?,
        replay_gain: ReplayGain {
            track_gain: r.get(9)?,
            track_peak: r.get(10)?,
            album_gain: r.get(11)?,
            album_peak: r.get(12)?,
            measured_track_gain: r.get(17)?,
            measured_track_peak: r.get(18)?,
            measured_album_gain: r.get(19)?,
            measured_album_peak: r.get(20)?,
        },
    })
}

impl Library {
    /// Play count + 1 and "last played" for a track that counts as played.
    pub fn record_play(&self, track_id: i64, at: i64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE tracks SET play_count = play_count + 1, last_played = ?2 WHERE id = ?1",
            rusqlite::params![track_id, at],
        )
        .map_err(|e| e.to_string())?;
        conn.execute("INSERT INTO play_history (track_id, played_at) VALUES (?1, ?2)", rusqlite::params![track_id, at])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Skip count + 1 for a track left with "Next" before it counted as played.
    pub fn record_skip(&self, track_id: i64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("UPDATE tracks SET skip_count = skip_count + 1 WHERE id = ?1", [track_id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Track data for Last.fm.
    /// Library id of a file (exact path first; case-insensitive on Windows, where paths are).
    pub fn track_id_by_path(&self, path: &Path) -> Option<i64> {
        let conn = self.conn.lock().ok()?;
        let p = path.to_string_lossy();
        let exact = conn.query_row("SELECT id FROM tracks WHERE path = ?1", [p.as_ref()], |r| r.get(0)).ok();
        if exact.is_some() || !cfg!(windows) {
            return exact;
        }
        conn.query_row("SELECT id FROM tracks WHERE path = ?1 COLLATE NOCASE", [p.as_ref()], |r| r.get(0)).ok()
    }

    pub fn track_info(&self, track_id: i64) -> Option<crate::scrobble::TrackInfo> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT artist, title, album, album_artist, duration_ms FROM tracks WHERE id = ?1",
            [track_id],
            |r| {
                Ok(crate::scrobble::TrackInfo {
                    artist: r.get(0)?,
                    title: r.get(1)?,
                    album: r.get(2)?,
                    album_artist: r.get(3)?,
                    duration_s: (r.get::<_, i64>(4)?.max(0) / 1000) as u64,
                })
            },
        )
        .ok()
    }

    /// File to update when ratings/comments change, if "write to files" is on.
    pub fn write_back_path(&self, track_id: i64) -> Option<PathBuf> {
        if self.setting(SETTING_WRITE_BACK).as_deref() != Some("1") {
            return None;
        }
        let conn = self.conn.lock().ok()?;
        conn.query_row("SELECT path FROM tracks WHERE id = ?1", [track_id], |r| r.get::<_, String>(0))
            .ok()
            .filter(|p| !crate::navidrome::is_remote(p))
            .map(PathBuf::from)
    }

    /// Runs `f` on the UI connection.
    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        f(&conn).map_err(|e| e.to_string())
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock().ok()?;
        conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Album tracks in disc/track order.
    pub fn album_tracks(&self, album_id: i64) -> Result<Vec<PlayableTrack>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        album_tracks_query(&conn, album_id).map_err(|e| e.to_string())
    }

    /// Tracks in the given order; unknown ids are skipped.
    pub fn tracks_by_ids(&self, ids: &[i64]) -> Result<Vec<PlayableTrack>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare_cached(&format!(
                "SELECT {PLAYABLE_COLUMNS} FROM tracks t LEFT JOIN albums a ON a.id = t.album_id WHERE t.id = ?1"
            ))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Ok(track) = stmt.query_row([id], playable_from_row) {
                out.push(track);
            }
        }
        Ok(out)
    }
}

fn album_tracks_query(conn: &Connection, album_id: i64) -> rusqlite::Result<Vec<PlayableTrack>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {PLAYABLE_COLUMNS} FROM tracks t LEFT JOIN albums a ON a.id = t.album_id
         WHERE t.album_id = ?1
         ORDER BY COALESCE(t.disc_no, 1), COALESCE(t.track_no, 9999), t.path"
    ))?;
    let rows = stmt.query_map([album_id], playable_from_row)?;
    rows.collect()
}

// ---- Tauri commands ----

#[tauri::command]
pub fn list_albums(lib: State<'_, Library>) -> Result<Vec<AlbumSummary>, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    list_albums_query(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn library_status(lib: State<'_, Library>) -> Result<LibraryStatus, String> {
    lib.status()
}

#[tauri::command]
pub fn add_music_folder(path: String, lib: State<'_, Library>, app: AppHandle) -> Result<LibraryStatus, String> {
    {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        add_folder(&conn, Path::new(&path))?;
    }
    lib.request_scan(app.clone(), Scope::Full);
    lib.restart_watcher(&app);
    lib.status()
}

#[tauri::command]
pub fn remove_music_folder(path: String, lib: State<'_, Library>, app: AppHandle) -> Result<LibraryStatus, String> {
    {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM music_folders WHERE path = ?1", [&path]).map_err(|e| e.to_string())?;
    }
    lib.request_scan(app.clone(), Scope::Full);
    lib.restart_watcher(&app);
    lib.status()
}

/// Reads every file again, even unchanged ones (e.g. to pick up ratings from the tags).
#[tauri::command]
pub fn rescan_library_full(lib: State<'_, Library>, app: AppHandle) -> Result<LibraryStatus, String> {
    {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        // A negative mtime forces the re-read but keeps quality results of unchanged files.
        conn.execute("UPDATE tracks SET file_mtime = -file_mtime WHERE file_mtime > 0 AND path NOT LIKE 'navidrome:%'", [])
            .map_err(|e| e.to_string())?;
    }
    lib.request_scan(app, Scope::Full);
    lib.status()
}

#[tauri::command]
pub fn rescan_library(lib: State<'_, Library>, app: AppHandle) -> Result<LibraryStatus, String> {
    lib.request_scan(app, Scope::Full);
    lib.status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_folder_rejects_subfolders_and_absorbs_children() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let child = root.join("child");
        std::fs::create_dir(&child).unwrap();
        let conn = db::open_in_memory().unwrap();

        add_folder(&conn, &child).unwrap();
        add_folder(&conn, &root).unwrap();
        assert_eq!(folders(&conn).unwrap(), vec![root.to_string_lossy().into_owned()]);
        assert!(add_folder(&conn, &child).is_err());
        assert!(add_folder(&conn, &root.join("missing")).is_err());
    }

    #[test]
    fn throttle_emits_phase_changes_and_completion() {
        let mut t = ProgressThrottle::default();
        let p = |phase, done, total| ScanProgress { phase, done, total };
        assert!(t.should_emit(&p(ScanPhase::Reading, 0, 10)));
        assert!(!t.should_emit(&p(ScanPhase::Reading, 1, 10)));
        assert!(t.should_emit(&p(ScanPhase::Reading, 10, 10)));
        assert!(t.should_emit(&p(ScanPhase::Finishing, 10, 10)));
    }

    #[test]
    fn scan_queue_prefers_full_and_merges_subtrees() {
        let mut q = ScanQueue::default();
        assert_eq!(q.take(), None);
        q.subtrees = vec![PathBuf::from("/m/a/x"), PathBuf::from("/m/a")];
        assert_eq!(q.take(), Some(Job::Local(Scope::Subtrees(vec![PathBuf::from("/m/a")]))));
        q.subtrees.push(PathBuf::from("/m/b"));
        q.full = true;
        q.remote = true;
        assert_eq!(q.take(), Some(Job::Local(Scope::Full)));
        // The Navidrome sync comes after the folder scan.
        assert_eq!(q.take(), Some(Job::Remote));
        assert_eq!(q.take(), None);
    }

    #[test]
    fn album_tracks_are_ordered_by_disc_and_number() {
        let conn = db::open_in_memory().unwrap();
        conn.execute("INSERT INTO albums (id, artist, title, artist_key, title_key) VALUES (1, 'A', 'B', 'a', 'b')", []).unwrap();
        for (path, disc, no) in [("c", Some(2), Some(1)), ("b", Some(1), Some(2)), ("a", Some(1), Some(1)), ("d", None, None)] {
            conn.execute(
                "INSERT INTO tracks (path, title, artist, album_artist, album, album_id, disc_no, track_no, format, added_at, file_size, file_mtime)
                 VALUES (?1, ?1, 'A', 'A', 'B', 1, ?2, ?3, 'FLAC', 0, 0, 0)",
                rusqlite::params![path, disc, no],
            ).unwrap();
        }
        let order: Vec<String> = album_tracks_query(&conn, 1).unwrap().into_iter().map(|t| t.path).collect();
        assert_eq!(order, ["a", "b", "d", "c"]);
    }
}
