//! Walks the music folders, reads changed files and syncs the `tracks`/`albums` tables.
//!
//! Independent of Tauri so it can be tested directly; progress goes through a callback.

use super::compilations;
use super::covers;
use super::tags::{self, TrackMeta};
use rayon::prelude::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

/// Files read in parallel and written in one transaction.
const CHUNK_SIZE: usize = 256;
/// At most this many failed paths are reported back.
const MAX_REPORTED_FAILURES: usize = 20;
/// Albums whose covers are extracted in parallel per batch.
const COVER_CHUNK_SIZE: usize = 32;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ScanPhase {
    Discovering,
    Reading,
    Finishing,
    Covers,
    /// Songs fetched from Navidrome so far (`done`).
    Remote,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub phase: ScanPhase,
    /// Files found (discovering), files read (reading) or albums checked (covers).
    pub done: usize,
    /// Files to read or albums to check; 0 while discovering.
    pub total: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub failed: usize,
    pub failed_paths: Vec<String>,
    pub cancelled: bool,
    pub elapsed_ms: u64,
}

/// What a scan looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// All music folders; tracks outside them are removed.
    Full,
    /// Only these directories (from the folder watcher); tracks elsewhere stay untouched.
    Subtrees(Vec<PathBuf>),
}

struct FoundFile {
    path: String,
    size: i64,
    mtime: i64,
}

struct Existing {
    size: i64,
    mtime: i64,
}

pub fn scan(
    conn: &mut Connection,
    folders: &[PathBuf],
    scope: &Scope,
    cover_dir: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(&ScanProgress),
) -> rusqlite::Result<ScanSummary> {
    let started = Instant::now();
    let mut summary = ScanSummary::default();

    // 1. Discover audio files on disk.
    let roots: Vec<&PathBuf> = match scope {
        Scope::Full => folders.iter().collect(),
        // Ignore directories outside the music folders.
        Scope::Subtrees(dirs) => dirs.iter().filter(|d| folders.iter().any(|f| d.starts_with(f))).collect(),
    };
    let in_scope = |path: &str| match scope {
        Scope::Full => true,
        Scope::Subtrees(_) => roots.iter().any(|r| Path::new(path).starts_with(r)),
    };
    let mut found = Vec::new();
    for root in roots.iter().filter(|r| r.is_dir()) {
        for entry in WalkDir::new(root).follow_links(true).into_iter().filter_map(Result::ok) {
            if cancel.load(Ordering::Relaxed) {
                summary.cancelled = true;
                return Ok(finish(summary, started));
            }
            if !entry.file_type().is_file() || !tags::is_supported(entry.path()) {
                continue;
            }
            let Ok(md) = entry.metadata() else { continue };
            found.push(FoundFile {
                path: entry.path().to_string_lossy().into_owned(),
                size: md.len() as i64,
                mtime: md.modified().map(unix_secs).unwrap_or(0),
            });
            if found.len() % 500 == 0 {
                progress(&ScanProgress { phase: ScanPhase::Discovering, done: found.len(), total: 0 });
            }
        }
    }

    // Overlapping folders must not count a file twice.
    found.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    found.dedup_by(|a, b| a.path == b.path);

    // 2. Compare with the database.
    let mut existing = load_existing(conn)?;
    existing.retain(|path, _| in_scope(path));
    let found_paths: HashSet<&str> = found.iter().map(|f| f.path.as_str()).collect();
    let todo: Vec<&FoundFile> = found
        .iter()
        .filter(|f| match existing.get(&f.path) {
            Some(e) => e.size != f.size || e.mtime != f.mtime,
            None => true,
        })
        .collect();
    summary.unchanged = found.len() - todo.len();

    // Tracks in folders that are currently unreachable (e.g. unplugged drive) are kept.
    let offline: Vec<&PathBuf> = folders.iter().filter(|f| !f.is_dir()).collect();
    let to_remove: Vec<&String> = existing
        .keys()
        .filter(|p| !found_paths.contains(p.as_str()))
        .filter(|p| !offline.iter().any(|o| Path::new(p).starts_with(o)))
        .collect();

    // 3. Read changed files in parallel, write each chunk in one transaction.
    let total = todo.len();
    progress(&ScanProgress { phase: ScanPhase::Reading, done: 0, total });
    let mut albums = AlbumCache::default();
    let now = unix_secs(SystemTime::now());
    let mut done = 0;
    for chunk in todo.chunks(CHUNK_SIZE) {
        if cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            return Ok(finish(summary, started));
        }
        let results: Vec<(&FoundFile, Result<TrackMeta, String>)> =
            chunk.par_iter().map(|f| (*f, tags::read(Path::new(&f.path)))).collect();

        let tx = conn.transaction()?;
        for (file, result) in results {
            match result {
                Ok(meta) => {
                    let album_id = albums.get_or_create(&tx, &meta)?;
                    upsert_track(&tx, file, &meta, album_id, now)?;
                    if existing.contains_key(&file.path) {
                        // The embedded cover may have changed: look again.
                        tx.prepare_cached("UPDATE albums SET cover_path = NULL WHERE id = ?1")?.execute([album_id])?;
                        summary.updated += 1;
                    } else {
                        summary.added += 1;
                    }
                }
                Err(err) => {
                    summary.failed += 1;
                    if summary.failed_paths.len() < MAX_REPORTED_FAILURES {
                        summary.failed_paths.push(format!("{}: {err}", file.path));
                    }
                }
            }
        }
        tx.commit()?;
        done += chunk.len();
        progress(&ScanProgress { phase: ScanPhase::Reading, done, total });
    }

    // 4. Remove vanished files, join split compilations and remove albums without tracks.
    progress(&ScanProgress { phase: ScanPhase::Finishing, done: total, total });
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare_cached("DELETE FROM tracks WHERE path = ?1")?;
        for path in &to_remove {
            stmt.execute([path])?;
        }
    }
    compilations::join_split_albums(&tx, &mut albums)?;
    tx.execute("DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks WHERE album_id IS NOT NULL)", [])?;
    tx.commit()?;
    summary.removed = to_remove.len();
    // A new file may be the twin of a Navidrome song: the local one takes over.
    crate::navidrome::sync::reconcile(conn)?;

    // 5. Extract covers for albums that have not been checked yet.
    if update_covers(conn, cover_dir, cancel, &mut progress)? {
        summary.cancelled = true;
    }

    Ok(finish(summary, started))
}

/// Returns true if cancelled. An album without any cover art gets an empty `cover_path`,
/// so it is not checked again on every scan.
fn update_covers(
    conn: &mut Connection,
    cover_dir: &Path,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(&ScanProgress),
) -> rusqlite::Result<bool> {
    let pending: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT a.id, (SELECT t.path FROM tracks t WHERE t.album_id = a.id
                           ORDER BY t.disc_no, t.track_no, t.path LIMIT 1)
             FROM albums a WHERE a.cover_path IS NULL
               AND NOT EXISTS (SELECT 1 FROM tracks t WHERE t.album_id = a.id AND t.path LIKE 'navidrome:%')",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };

    let total = pending.len();
    progress(&ScanProgress { phase: ScanPhase::Covers, done: 0, total });
    let mut done = 0;
    for chunk in pending.chunks(COVER_CHUNK_SIZE) {
        if cancel.load(Ordering::Relaxed) {
            return Ok(true);
        }
        let keys: Vec<(i64, String)> = chunk
            .par_iter()
            .map(|(id, track)| {
                let key = covers::find_source(Path::new(track))
                    .and_then(|bytes| covers::store(cover_dir, &bytes).ok())
                    .unwrap_or_default();
                (*id, key)
            })
            .collect();
        let tx = conn.transaction()?;
        for (id, key) in keys {
            tx.prepare_cached("UPDATE albums SET cover_path = ?2 WHERE id = ?1")?.execute(params![id, key])?;
        }
        tx.commit()?;
        done += chunk.len();
        progress(&ScanProgress { phase: ScanPhase::Covers, done, total });
    }

    // Album covers and radio station logos share the cache.
    let mut stmt = conn.prepare(
        "SELECT cover_path FROM albums WHERE cover_path <> '' UNION SELECT logo FROM radio_stations WHERE logo IS NOT NULL",
    )?;
    let keep = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<HashSet<String>>>()?;
    covers::cleanup(cover_dir, &keep);
    Ok(false)
}

fn finish(mut summary: ScanSummary, started: Instant) -> ScanSummary {
    summary.elapsed_ms = started.elapsed().as_millis() as u64;
    summary
}

fn load_existing(conn: &Connection) -> rusqlite::Result<HashMap<String, Existing>> {
    // Navidrome songs are not files: the folder scan leaves them alone.
    let mut stmt = conn.prepare("SELECT path, file_size, file_mtime FROM tracks WHERE path NOT LIKE 'navidrome:%'")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, Existing { size: r.get(1)?, mtime: r.get(2)? })))?;
    rows.collect()
}

fn upsert_track(
    tx: &Connection,
    file: &FoundFile,
    m: &TrackMeta,
    album_id: Option<i64>,
    now: i64,
) -> rusqlite::Result<()> {
    // Play count, last played and added_at belong to the library and survive rescans.
    tx.prepare_cached(
        "INSERT INTO tracks (
            path, title, artist, album_artist, album, album_id, track_no, disc_no, year, genre,
            duration_ms, format, bitrate, sample_rate, bit_depth, bpm, musical_key, comment,
            rg_track_gain, rg_track_peak, rg_album_gain, rg_album_peak,
            added_at, file_size, file_mtime, rating, explicit, release_type, composer, credits
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
                  ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30)
        ON CONFLICT(path) DO UPDATE SET
            title = excluded.title, artist = excluded.artist, album_artist = excluded.album_artist,
            album = excluded.album, album_id = excluded.album_id, track_no = excluded.track_no,
            disc_no = excluded.disc_no, year = excluded.year, genre = excluded.genre,
            duration_ms = excluded.duration_ms, format = excluded.format, bitrate = excluded.bitrate,
            sample_rate = excluded.sample_rate, bit_depth = excluded.bit_depth,
            -- Values from the audio analysis fill in where the tags have none.
            bpm = COALESCE(NULLIF(excluded.bpm, 0), tracks.analyzed_bpm),
            musical_key = COALESCE(NULLIF(TRIM(excluded.musical_key), ''), tracks.analyzed_key),
            comment = excluded.comment,
            rg_track_gain = excluded.rg_track_gain, rg_track_peak = excluded.rg_track_peak,
            rg_album_gain = excluded.rg_album_gain, rg_album_peak = excluded.rg_album_peak,
            file_size = excluded.file_size, explicit = excluded.explicit,
            release_type = excluded.release_type, file_mtime = excluded.file_mtime,
            composer = excluded.composer, credits = excluded.credits,
            -- The file changed: its quality check no longer applies. A negative stored mtime only
            -- forced a re-read (schema update) of an unchanged file.
            quality_at = CASE WHEN tracks.file_mtime = -excluded.file_mtime AND tracks.file_size = excluded.file_size
                              THEN tracks.quality_at END,
            dr = CASE WHEN tracks.file_mtime = -excluded.file_mtime AND tracks.file_size = excluded.file_size THEN tracks.dr END,
            quality_cutoff = CASE WHEN tracks.file_mtime = -excluded.file_mtime AND tracks.file_size = excluded.file_size
                                  THEN tracks.quality_cutoff END,
            quality_bits = CASE WHEN tracks.file_mtime = -excluded.file_mtime AND tracks.file_size = excluded.file_size
                                THEN tracks.quality_bits END,
            quality_verdict = CASE WHEN tracks.file_mtime = -excluded.file_mtime AND tracks.file_size = excluded.file_size
                                   THEN tracks.quality_verdict END,
            -- Same for the loudness measurement (the album value stays until it is measured again).
            loudness_at = CASE WHEN tracks.file_mtime = -excluded.file_mtime AND tracks.file_size = excluded.file_size THEN tracks.loudness_at END,
            loudness_hist = CASE WHEN tracks.file_mtime = -excluded.file_mtime AND tracks.file_size = excluded.file_size THEN tracks.loudness_hist END,
            analyzed_rg_track_gain = CASE WHEN tracks.file_mtime = -excluded.file_mtime AND tracks.file_size = excluded.file_size THEN tracks.analyzed_rg_track_gain END,
            analyzed_rg_track_peak = CASE WHEN tracks.file_mtime = -excluded.file_mtime AND tracks.file_size = excluded.file_size THEN tracks.analyzed_rg_track_peak END,
            -- The library's rating wins; a rating from the file only fills an empty one.
            rating = CASE WHEN tracks.rating = 0 THEN excluded.rating ELSE tracks.rating END",
    )?
    .execute(params![
        file.path, m.title, m.artist, m.album_artist, m.album, album_id, m.track_no, m.disc_no, m.year,
        m.genre, m.duration_ms as i64, m.format, m.bitrate, m.sample_rate, m.bit_depth, m.bpm,
        m.musical_key, m.comment, m.rg_track_gain, m.rg_track_peak, m.rg_album_gain, m.rg_album_peak,
        now, file.size, file.mtime, m.rating.unwrap_or(0), m.explicit, m.release_type,
        m.composer, credits_json(&m.credits),
    ])?;
    // Lyrics: a copy of the tag for the search index.
    let id: i64 = tx.prepare_cached("SELECT id FROM tracks WHERE path = ?1")?.query_row([&file.path], |r| r.get(0))?;
    match &m.lyrics {
        Some(text) => {
            tx.prepare_cached(
                "INSERT INTO track_lyrics (track_id, text) VALUES (?1, ?2)
                 ON CONFLICT(track_id) DO UPDATE SET text = excluded.text WHERE text <> excluded.text",
            )?
            .execute(params![id, text])?;
        }
        None => {
            tx.prepare_cached("DELETE FROM track_lyrics WHERE track_id = ?1")?.execute([id])?;
        }
    }
    Ok(())
}

/// Credits as stored in `tracks.credits`: JSON list of [role, name], None without any.
fn credits_json(credits: &[(String, String)]) -> Option<String> {
    (!credits.is_empty()).then(|| serde_json::to_string(credits).unwrap_or_default())
}

/// Grouping key for albums: case-insensitive, surrounding whitespace ignored.
pub fn album_key(s: &str) -> String {
    s.trim().to_lowercase()
}

/// Grouping key for album artists: like `album_key`, but "VA", "V.A." etc. count as "Various Artists".
pub fn album_artist_key(s: &str) -> String {
    if compilations::is_various(s) { album_key(compilations::VARIOUS_ARTISTS) } else { album_key(s) }
}

#[derive(Default)]
pub(crate) struct AlbumCache {
    ids: HashMap<(String, String), i64>,
}

impl AlbumCache {
    /// Tracks without an album tag get no album.
    fn get_or_create(&mut self, tx: &Connection, m: &TrackMeta) -> rusqlite::Result<Option<i64>> {
        self.id_for(tx, &m.album_artist, &m.album, m.year)
    }

    pub(crate) fn id_for(
        &mut self,
        tx: &Connection,
        album_artist: &str,
        album: &str,
        year: Option<u32>,
    ) -> rusqlite::Result<Option<i64>> {
        if album.is_empty() {
            return Ok(None);
        }
        let key = (album_artist_key(album_artist), album_key(album));
        if let Some(&id) = self.ids.get(&key) {
            return Ok(Some(id));
        }
        let id = match tx
            .prepare_cached("SELECT id FROM albums WHERE artist_key = ?1 AND title_key = ?2")?
            .query_row(params![key.0, key.1], |r| r.get(0))
            .optional()?
        {
            Some(id) => {
                tx.prepare_cached("UPDATE albums SET year = COALESCE(year, ?2) WHERE id = ?1")?
                    .execute(params![id, year])?;
                id
            }
            None => {
                tx.prepare_cached(
                    "INSERT INTO albums (artist, title, artist_key, title_key, year) VALUES (?1, ?2, ?3, ?4, ?5)",
                )?
                .execute(params![album_artist, album, key.0, key.1, year])?;
                tx.last_insert_rowid()
            }
        };
        self.ids.insert(key, id);
        Ok(Some(id))
    }
}

fn unix_secs(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::db;
    use std::fs;

    /// Updates an existing track as a rescan would, with these BPM/key tags.
    pub(crate) fn rescan_with(conn: &Connection, path: &str, bpm: Option<f64>, key: Option<&str>) {
        let file = FoundFile { path: path.into(), size: 1, mtime: 1 };
        let meta = TrackMeta { title: "x".into(), format: "FLAC".into(), bpm, musical_key: key.map(str::to_string), ..Default::default() };
        upsert_track(conn, &file, &meta, None, 0).unwrap();
    }

    /// Writes a tiny valid PCM WAV file (mono, 8 kHz, 16 bit).
    fn write_wav(path: &Path, samples: usize) {
        crate::util::write_test_wav(path, 8000, 1, std::iter::repeat_n(0, samples));
    }

    fn run(conn: &mut Connection, folders: &[PathBuf]) -> ScanSummary {
        run_scoped(conn, folders, &Scope::Full)
    }

    fn run_scoped(conn: &mut Connection, folders: &[PathBuf], scope: &Scope) -> ScanSummary {
        let covers = std::env::temp_dir().join("musikplayer-test-covers-unused");
        scan(conn, folders, scope, &covers, &AtomicBool::new(false), |_| {}).unwrap()
    }

    fn count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn scan_adds_updates_and_removes() {
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().to_path_buf();
        fs::create_dir(music.join("sub")).unwrap();
        write_wav(&music.join("a.wav"), 8000);
        write_wav(&music.join("sub/b.WAV"), 8000);
        fs::write(music.join("cover.jpg"), b"not audio").unwrap();

        let mut conn = db::open_in_memory().unwrap();
        let s = run(&mut conn, std::slice::from_ref(&music));
        assert_eq!((s.added, s.updated, s.removed, s.failed), (2, 0, 0, 0));
        assert_eq!(count(&conn), 2);

        let (title, format, duration): (String, String, i64) = conn
            .query_row("SELECT title, format, duration_ms FROM tracks WHERE path LIKE '%a.wav'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!((title.as_str(), format.as_str(), duration), ("a", "WAV", 1000));

        // Nothing changed: nothing is read again.
        let s = run(&mut conn, std::slice::from_ref(&music));
        assert_eq!((s.added, s.updated, s.unchanged), (0, 0, 2));

        // Rating survives a changed file; a deleted file disappears.
        conn.execute("UPDATE tracks SET rating = 4 WHERE path LIKE '%a.wav'", []).unwrap();
        write_wav(&music.join("a.wav"), 16000);
        fs::remove_file(music.join("sub/b.WAV")).unwrap();
        let s = run(&mut conn, std::slice::from_ref(&music));
        assert_eq!((s.updated, s.removed), (1, 1));
        let (rating, duration): (i64, i64) = conn
            .query_row("SELECT rating, duration_ms FROM tracks", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((rating, duration), (4, 2000));
    }

    #[test]
    fn removing_a_folder_removes_its_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = (dir.path().join("one"), dir.path().join("two"));
        fs::create_dir(&one).unwrap();
        fs::create_dir(&two).unwrap();
        write_wav(&one.join("a.wav"), 100);
        write_wav(&two.join("b.wav"), 100);

        let mut conn = db::open_in_memory().unwrap();
        run(&mut conn, &[one.clone(), two.clone()]);
        assert_eq!(count(&conn), 2);
        let s = run(&mut conn, &[one]);
        assert_eq!(s.removed, 1);
        assert_eq!(count(&conn), 1);
    }

    #[test]
    fn offline_folder_keeps_its_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let drive = dir.path().join("drive");
        fs::create_dir(&drive).unwrap();
        write_wav(&drive.join("a.wav"), 100);

        let mut conn = db::open_in_memory().unwrap();
        run(&mut conn, std::slice::from_ref(&drive));
        fs::rename(&drive, dir.path().join("elsewhere")).unwrap();
        let s = run(&mut conn, &[drive]);
        assert_eq!(s.removed, 0);
        assert_eq!(count(&conn), 1);
    }

    #[test]
    fn broken_file_is_reported_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("broken.flac"), b"definitely not flac").unwrap();
        write_wav(&dir.path().join("ok.wav"), 100);

        let mut conn = db::open_in_memory().unwrap();
        let s = run(&mut conn, &[dir.path().to_path_buf()]);
        assert_eq!((s.added, s.failed), (1, 1));
        assert_eq!(s.failed_paths.len(), 1);
    }

    #[test]
    fn album_keys_group_case_insensitively() {
        let mut conn = db::open_in_memory().unwrap();
        let tx = conn.transaction().unwrap();
        let mut cache = AlbumCache::default();
        let a = TrackMeta { album: "Abbey Road".into(), album_artist: "The Beatles".into(), ..Default::default() };
        let b = TrackMeta { album: " abbey road ".into(), album_artist: "THE BEATLES".into(), year: Some(1969), ..Default::default() };
        let none = TrackMeta::default();
        let id_a = cache.get_or_create(&tx, &a).unwrap();
        let mut fresh = AlbumCache::default();
        let id_b = fresh.get_or_create(&tx, &b).unwrap();
        assert!(id_a.is_some());
        assert_eq!(id_a, id_b);
        assert_eq!(cache.get_or_create(&tx, &none).unwrap(), None);
        let year: Option<i64> = tx.query_row("SELECT year FROM albums", [], |r| r.get(0)).unwrap();
        assert_eq!(year, Some(1969));
    }

    /// Timing check for the milestone: `cargo test --release -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn scan_10k_files_timing() {
        let dir = tempfile::tempdir().unwrap();
        for a in 0..500 {
            let album = dir.path().join(format!("album{a}"));
            fs::create_dir(&album).unwrap();
            for t in 0..20 {
                write_wav(&album.join(format!("{t:02}.wav")), 100);
            }
        }
        let mut conn = db::open(&dir.path().join("bench.db")).unwrap();
        let folders = [dir.path().to_path_buf()];
        let first = run(&mut conn, &folders);
        let second = run(&mut conn, &folders);
        println!("first scan: {} ms, rescan: {} ms", first.elapsed_ms, second.elapsed_ms);
        assert_eq!(first.added, 10_000);
        assert_eq!(second.unchanged, 10_000);
    }

    #[test]
    fn folder_cover_is_cached_and_rechecked_after_change() {
        let dir = tempfile::tempdir().unwrap();
        let (music, cache) = (dir.path().join("music"), dir.path().join("covers"));
        fs::create_dir(&music).unwrap();
        write_wav(&music.join("a.wav"), 100);
        // Untagged WAV files get no album, so no cover is looked up.
        let mut conn = db::open_in_memory().unwrap();
        scan(&mut conn, std::slice::from_ref(&music), &Scope::Full, &cache, &AtomicBool::new(false), |_| {}).unwrap();
        let albums: i64 = conn.query_row("SELECT COUNT(*) FROM albums", [], |r| r.get(0)).unwrap();
        assert_eq!(albums, 0);

        // Simulate an album row whose cover has not been checked yet.
        conn.execute("INSERT INTO albums (artist, title, artist_key, title_key) VALUES ('A', 'B', 'a', 'b')", []).unwrap();
        conn.execute("UPDATE tracks SET album_id = 1", []).unwrap();
        let img = image::RgbImage::from_pixel(800, 800, image::Rgb([1, 2, 3]));
        img.save(music.join("cover.jpg")).unwrap();

        let mut phases = Vec::new();
        scan(&mut conn, std::slice::from_ref(&music), &Scope::Full, &cache, &AtomicBool::new(false), |p| phases.push(p.phase)).unwrap();
        assert!(phases.contains(&ScanPhase::Covers));
        let key: String = conn.query_row("SELECT cover_path FROM albums", [], |r| r.get(0)).unwrap();
        assert_eq!(key.len(), 16);
        assert!(covers::file_path(&cache, &key, "l").exists());
    }

    #[test]
    fn subtree_scan_only_touches_its_directories() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let (a, b) = (root.join("a"), root.join("b"));
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        write_wav(&a.join("1.wav"), 100);
        write_wav(&b.join("1.wav"), 100);
        let mut conn = db::open_in_memory().unwrap();
        let folders = [root.clone()];
        run(&mut conn, &folders);

        // New file in a, deleted file in b; only a is reported.
        write_wav(&a.join("2.wav"), 100);
        fs::remove_file(b.join("1.wav")).unwrap();
        let s = run_scoped(&mut conn, &folders, &Scope::Subtrees(vec![a.clone()]));
        assert_eq!((s.added, s.removed, s.unchanged), (1, 0, 1));
        assert_eq!(count(&conn), 3);

        // Whole directory b deleted: its tracks go.
        fs::remove_dir_all(&b).unwrap();
        let s = run_scoped(&mut conn, &folders, &Scope::Subtrees(vec![b]));
        assert_eq!(s.removed, 1);
        assert_eq!(count(&conn), 2);

        // Directories outside the music folders are ignored.
        let s = run_scoped(&mut conn, &folders, &Scope::Subtrees(vec![std::env::temp_dir()]));
        assert_eq!((s.added, s.removed), (0, 0));
    }

    #[test]
    fn rating_from_file_fills_only_empty_ratings() {
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().to_path_buf();
        let file = music.join("a.wav");
        write_wav(&file, 8000);
        crate::library::tag_writer::write_rating(&file, 4).unwrap();
        let mut conn = db::open_in_memory().unwrap();
        run(&mut conn, std::slice::from_ref(&music));
        let rating = |c: &Connection| c.query_row("SELECT rating FROM tracks", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(rating(&conn), 4);
        // A rating set in the app is kept when the file changes.
        conn.execute("UPDATE tracks SET rating = 2", []).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        crate::library::tag_writer::write_rating(&file, 5).unwrap();
        run(&mut conn, std::slice::from_ref(&music));
        assert_eq!(rating(&conn), 2);
    }

    #[test]
    fn forced_reread_keeps_quality_but_a_changed_file_drops_it() {
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().to_path_buf();
        write_wav(&music.join("a.wav"), 8000);
        let mut conn = db::open_in_memory().unwrap();
        run(&mut conn, std::slice::from_ref(&music));
        let dr = |c: &Connection| c.query_row("SELECT dr FROM tracks", [], |r| r.get::<_, Option<i64>>(0)).unwrap();
        conn.execute("UPDATE tracks SET quality_at = 1, dr = 12", []).unwrap();

        // Full rescan / schema update: re-read, file unchanged.
        conn.execute("UPDATE tracks SET file_mtime = -file_mtime WHERE file_mtime > 0", []).unwrap();
        let s = run(&mut conn, std::slice::from_ref(&music));
        assert_eq!(s.updated, 1);
        assert_eq!(dr(&conn), Some(12));
        let mtime: i64 = conn.query_row("SELECT file_mtime FROM tracks", [], |r| r.get(0)).unwrap();
        assert!(mtime > 0);

        write_wav(&music.join("a.wav"), 16000);
        run(&mut conn, std::slice::from_ref(&music));
        assert_eq!(dr(&conn), None);
    }
}
