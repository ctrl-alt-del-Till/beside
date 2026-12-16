//! Safety net for everything that writes tags in batches (Library Doctor, tag editor, Discogs,
//! covers, lyrics): before a file is written for the first time in a batch, an exact copy goes
//! into the backup folder; after writing, the audio data is compared with before (packet by
//! packet, without decoding) and the copy is put back at once if it changed. Every batch is
//! recorded in `tag_batches`/`tag_history` and can be undone later, as long as its backups exist.

use crate::util::now;
use super::Library;
use crate::errors::{err, err0};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Backups older than this are deleted (the batch can no longer be undone).
const KEEP_DAYS: i64 = 30;
/// Setting: upper limit for all backups together in GB (0 = keep none); the oldest go first.
pub const SETTING_MAX_GB: &str = "safety.max_gb";
const DEFAULT_MAX_GB: u64 = 2;
pub const ALLOWED_GB: [u64; 6] = [0, 1, 2, 4, 8, 10];
const GB: u64 = 1024 * 1024 * 1024;

pub fn max_gb(lib: &Library) -> u64 {
    lib.setting(SETTING_MAX_GB).and_then(|v| v.parse().ok()).filter(|v| ALLOWED_GB.contains(v)).unwrap_or(DEFAULT_MAX_GB)
}


/// Batches still writing: their backups are never pruned or cleared under them.
fn active() -> &'static Mutex<HashSet<i64>> {
    static ACTIVE: OnceLock<Mutex<HashSet<i64>>> = OnceLock::new();
    ACTIVE.get_or_init(Default::default)
}

fn is_active(id: i64) -> bool {
    active().lock().map(|a| a.contains(&id)).unwrap_or(true)
}

pub fn backup_root(lib: &Library) -> PathBuf {
    lib.data_dir().join("tag-backups")
}

/// FNV-1a over all audio packets of the first audio track (length and data). Tags are not
/// packets, so writing tags must never change this. None for formats symphonia cannot read
/// (DSD), where only the backup protects.
pub fn audio_hash(path: &Path) -> Option<u64> {
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    if crate::playback::dsd::is_dsd_path(path) {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).ok()?;
    let track = format.default_track(TrackType::Audio)?.id;
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    let mut packets = 0u64;
    loop {
        match format.next_packet() {
            Ok(Some(p)) if p.track_id == track => {
                h.write(&(p.data.len() as u64).to_le_bytes());
                h.write(&p.data);
                packets += 1;
            }
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(symphonia::core::errors::Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(_) => return None,
        }
    }
    (packets > 0).then(|| h.finish())
}

struct Fnv(u64);
impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x100_0000_01b3);
        }
    }
}

fn stamp(path: &Path) -> Result<(i64, i64), String> {
    let md = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let mtime = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    Ok((md.len() as i64, mtime))
}

/// Copies `from` over `to` without leaving a half-written file: copy next to it, then rename.
fn replace_file(from: &Path, to: &Path) -> Result<(), String> {
    let tmp = to.with_file_name(format!(".{}.beside-restore", to.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    std::fs::copy(from, &tmp).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, to).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

struct Entry {
    track_id: Option<i64>,
    path: PathBuf,
    /// None: the file did not exist before (a new sidecar); undo deletes it.
    backup: Option<PathBuf>,
    size_after: i64,
    mtime_after: i64,
    summary: String,
}

/// One batch of writes. Create with `begin`, write with `write`, then `finish`.
pub struct Batch {
    id: i64,
    dir: PathBuf,
    entries: Vec<Entry>,
    /// Backup per path, so a file written twice in one batch is copied only once.
    backups: HashMap<PathBuf, PathBuf>,
    /// Backups are kept for undo (else only during the write, for the audio check).
    keep: bool,
    max_bytes: u64,
    /// Size of this batch's kept backups so far.
    bytes: u64,
}

impl Drop for Batch {
    /// A batch that never finished (error, panic) is no longer protected from pruning.
    fn drop(&mut self) {
        if let Ok(mut a) = active().lock() {
            a.remove(&self.id);
        }
    }
}

impl Batch {
    pub fn begin(lib: &Library, source: &str, label: &str) -> Result<Self, String> {
        let id = lib.with_conn(|c| {
            c.execute("INSERT INTO tag_batches (source, label, created_at) VALUES (?1, ?2, ?3)", params![source, label, now()])?;
            Ok(c.last_insert_rowid())
        })?;
        let dir = backup_root(lib).join(id.to_string());
        std::fs::create_dir_all(&dir).map_err(|e| err("safety.backup_dir", e))?;
        let max_bytes = max_gb(lib) * GB;
        if let Ok(mut a) = active().lock() {
            a.insert(id);
        }
        Ok(Self { id, dir, entries: Vec::new(), backups: HashMap::new(), keep: max_bytes > 0, max_bytes, bytes: 0 })
    }

    /// For tests: a batch writing its backups into `dir`.
    #[cfg(test)]
    fn in_dir(id: i64, dir: PathBuf) -> Self {
        std::fs::create_dir_all(&dir).unwrap();
        Self { id, dir, entries: Vec::new(), backups: HashMap::new(), keep: true, max_bytes: u64::MAX, bytes: 0 }
    }

    /// Backs the file up, runs `write`, and checks the audio data afterwards. If the audio
    /// changed or `write` failed half-way, the backup is put back and an error returned.
    pub fn write(&mut self, track_id: Option<i64>, path: &Path, summary: &str, write: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
        if crate::navidrome::is_remote(&path.to_string_lossy()) {
            return Err(err0("navidrome.read_only"));
        }
        let backup = match self.backups.get(path) {
            Some(b) => b.clone(),
            None => {
                let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                let b = self.dir.join(format!("{}.{ext}", self.backups.len() + 1));
                let size = std::fs::copy(path, &b).map_err(|e| err("safety.backup", e))?;
                self.backups.insert(path.to_path_buf(), b.clone());
                self.bytes += size;
                b
            }
        };
        let before = audio_hash(&backup);
        if let Err(e) = write(path) {
            // Some writers fail after touching the file: make sure it is as before.
            let _ = replace_file(&backup, path);
            return Err(e);
        }
        if before.is_some() && audio_hash(path) != before {
            replace_file(&backup, path).map_err(|e| err("safety.restore_failed", e))?;
            return Err(err0("safety.audio_changed"));
        }
        // The file is written: record it even if its stamp cannot be read (undo then asks first).
        let (size_after, mtime_after) = stamp(path).unwrap_or((-1, -1));
        self.entries.retain(|e| e.path != path);
        self.entries.push(Entry { track_id, path: path.to_path_buf(), backup: Some(backup.clone()), size_after, mtime_after, summary: summary.to_string() });
        if !self.keep {
            // Only needed during the write: never more than one file's copy on disk.
            let _ = std::fs::remove_file(&backup);
        } else if self.bytes > self.max_bytes {
            // This batch alone is larger than the limit, so it could not be kept anyway: drop its
            // backups now instead of filling the disk, and go on without keeping any.
            self.keep = false;
            for b in self.backups.values() {
                let _ = std::fs::remove_file(b);
            }
        }
        Ok(())
    }

    /// Writes a small file next to a song (a `.lrc`): an existing one is backed up first, a new
    /// one is recorded as created, so undo deletes it again. No audio check (it is not audio).
    pub fn write_sidecar(&mut self, track_id: Option<i64>, path: &Path, contents: &[u8], summary: &str) -> Result<(), String> {
        // Created earlier in this batch: it stays "created" (undo deletes it).
        let created_before = self.entries.iter().any(|e| e.path == path && e.backup.is_none());
        let backup = if created_before || !path.exists() {
            None
        } else {
            Some(match self.backups.get(path) {
                Some(b) => b.clone(),
                None => {
                    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                    let b = self.dir.join(format!("{}.{ext}", self.backups.len() + 1));
                    self.bytes += std::fs::copy(path, &b).map_err(|e| err("safety.backup", e))?;
                    self.backups.insert(path.to_path_buf(), b.clone());
                    b
                }
            })
        };
        std::fs::write(path, contents).map_err(|e| err("lyrics.lrc_write", e))?;
        let (size_after, mtime_after) = stamp(path).unwrap_or((-1, -1));
        self.entries.retain(|e| e.path != path);
        self.entries.push(Entry { track_id, path: path.to_path_buf(), backup: backup.clone(), size_after, mtime_after, summary: summary.to_string() });
        if let (false, Some(b)) = (self.keep, &backup) {
            let _ = std::fs::remove_file(b);
        }
        Ok(())
    }

    /// Records the written files (a batch without any is removed again) and keeps the backups
    /// within the size limit. Without keeping, the history stays but cannot be undone.
    pub fn finish(self, lib: &Library) -> Result<(), String> {
        let root = backup_root(lib);
        let max = self.max_bytes;
        let recorded = lib.with_conn(|c| self.record(c));
        // From here on the backups may be pruned like any others.
        if let Ok(mut a) = active().lock() {
            a.remove(&self.id);
        }
        recorded?;
        lib.with_conn(|c| prune(c, &root, now(), max).map(|_| ()))
    }

    fn record(&self, c: &Connection) -> rusqlite::Result<()> {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.dir);
            c.execute("UPDATE tag_batches SET pruned = 1 WHERE id = ?1", [self.id])?;
        }
        if self.entries.is_empty() {
            c.execute("DELETE FROM tag_batches WHERE id = ?1", [self.id])?;
            let _ = std::fs::remove_dir_all(&self.dir);
            return Ok(());
        }
        let tx = c.unchecked_transaction()?;
        {
            let mut ins = tx.prepare_cached(
                "INSERT INTO tag_history (batch_id, track_id, path, backup, size_after, mtime_after, summary) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for e in &self.entries {
                ins.execute(params![
                    self.id,
                    e.track_id,
                    e.path.to_string_lossy(),
                    e.backup.as_ref().map(|b| b.to_string_lossy().into_owned()).unwrap_or_default(),
                    e.size_after,
                    e.mtime_after,
                    e.summary
                ])?;
            }
        }
        tx.commit()
    }
}

// ---------- running a batch ----------

/// Writes the files of one batch for a command and collects the outcome per file.
pub struct Writer {
    batch: Batch,
    result: super::edit::EditResult,
    dirs: Vec<PathBuf>,
}

impl Writer {
    /// Writes one file through the safety net; a failure is noted, the batch goes on.
    pub fn write(&mut self, track_id: Option<i64>, path: &Path, summary: &str, write: impl FnOnce(&Path) -> Result<(), String>) {
        let r = self.batch.write(track_id, path, summary, write);
        self.done(path, r);
    }

    /// Like `write`, but leaves noting the outcome to the caller (`done`), for steps that belong together.
    pub fn try_write(&mut self, track_id: Option<i64>, path: &Path, summary: &str, write: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
        self.batch.write(track_id, path, summary, write)
    }

    /// A small file next to a song (see `Batch::write_sidecar`).
    pub fn write_sidecar(&mut self, track_id: Option<i64>, path: &Path, contents: &[u8], summary: &str) -> Result<(), String> {
        self.batch.write_sidecar(track_id, path, contents, summary)
    }

    /// Notes the outcome for one song file.
    pub fn done(&mut self, path: &Path, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.result.written += 1;
                if let Some(d) = path.parent() {
                    self.dirs.push(d.to_path_buf());
                }
            }
            Err(e) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
                self.result.failed.push(format!("{name}: {e}"));
            }
        }
    }
}

/// Runs `work` as one batch in the background: the batch is always finished (recorded, or
/// removed again if nothing was written, even when `work` fails early, e.g. a download), and the
/// folders of written files are rescanned. `label` names the batch in the write history.
pub async fn run(
    app: &tauri::AppHandle,
    source: &str,
    label: &str,
    work: impl FnOnce(&mut Writer) -> Result<(), String> + Send + 'static,
) -> Result<super::edit::EditResult, String> {
    use tauri::Manager;
    let lib = app.state::<Library>();
    let batch = Batch::begin(&lib, source, label)?;
    let (writer, outcome) = tauri::async_runtime::spawn_blocking(move || {
        let mut w = Writer { batch, result: super::edit::EditResult { written: 0, failed: Vec::new() }, dirs: Vec::new() };
        let outcome = work(&mut w);
        (w, outcome)
    })
    .await
    .map_err(|e| e.to_string())?;
    let Writer { batch, result, mut dirs } = writer;
    batch.finish(&lib)?;
    if !dirs.is_empty() {
        dirs.sort();
        dirs.dedup();
        lib.request_scan(app.clone(), super::scanner::Scope::Subtrees(dirs));
    }
    outcome.map(|()| result)
}

// ---------- undo ----------

#[derive(Debug, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UndoResult {
    pub restored: usize,
    /// Files changed since (by another program or a later batch): left alone unless forced.
    pub conflicts: Vec<String>,
    pub failed: Vec<String>,
}

/// Puts the batch's backups back. Files changed since are only restored with `force`.
pub fn undo(c: &Connection, batch_id: i64, force: bool) -> Result<(UndoResult, Vec<PathBuf>), String> {
    let (undone, pruned): (Option<i64>, bool) = c
        .query_row("SELECT undone_at, pruned FROM tag_batches WHERE id = ?1", [batch_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|_| err0("safety.unknown_batch"))?;
    if undone.is_some() {
        return Err(err0("safety.already_undone"));
    }
    if pruned {
        return Err(err0("safety.pruned"));
    }
    let rows: Vec<(String, String, i64, i64)> = c
        .prepare("SELECT path, backup, size_after, mtime_after FROM tag_history WHERE batch_id = ?1 ORDER BY id")
        .and_then(|mut s| s.query_map([batch_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect())
        .map_err(|e| e.to_string())?;
    let mut result = UndoResult::default();
    let mut dirs = Vec::new();
    for (path, backup, size, mtime) in rows {
        let (p, b) = (PathBuf::from(&path), PathBuf::from(&backup));
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(path.clone());
        if backup.is_empty() {
            // Created by the batch (a new `.lrc`): undo removes it, unless changed since.
            if !force && p.exists() && stamp(&p).ok() != Some((size, mtime)) {
                result.conflicts.push(name);
                continue;
            }
            match std::fs::remove_file(&p) {
                Ok(()) => result.restored += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => result.restored += 1,
                Err(e) => result.failed.push(format!("{name}: {e}")),
            }
            continue;
        }
        if !b.exists() {
            result.failed.push(format!("{name}: {}", err0("safety.backup_missing")));
            continue;
        }
        if !force && stamp(&p).ok() != Some((size, mtime)) {
            result.conflicts.push(name);
            continue;
        }
        match replace_file(&b, &p) {
            Ok(()) => {
                result.restored += 1;
                if let Some(d) = p.parent() {
                    dirs.push(d.to_path_buf());
                }
            }
            Err(e) => result.failed.push(format!("{name}: {e}")),
        }
    }
    // Done when nothing is left waiting for a decision.
    if result.conflicts.is_empty() {
        c.execute("UPDATE tag_batches SET undone_at = ?2 WHERE id = ?1", params![batch_id, now()]).map_err(|e| e.to_string())?;
    }
    dirs.sort();
    dirs.dedup();
    Ok((result, dirs))
}

// ---------- housekeeping ----------

fn dir_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir).map(|it| it.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0)
}

/// Deletes backups older than `KEEP_DAYS` and, oldest first, beyond `MAX_BYTES`.
pub fn prune(c: &Connection, root: &Path, now: i64, max_bytes: u64) -> rusqlite::Result<usize> {
    let batches: Vec<(i64, i64)> = c
        .prepare("SELECT id, created_at FROM tag_batches WHERE pruned = 0 ORDER BY created_at DESC, id DESC")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut total = 0u64;
    let mut pruned = 0;
    for (id, created) in batches {
        if is_active(id) {
            continue;
        }
        let dir = root.join(id.to_string());
        let size = dir_size(&dir);
        total += size;
        if created < now - KEEP_DAYS * 86_400 || total > max_bytes {
            let _ = std::fs::remove_dir_all(&dir);
            c.execute("UPDATE tag_batches SET pruned = 1 WHERE id = ?1", [id])?;
            pruned += 1;
        }
    }
    Ok(pruned)
}

pub fn prune_library(lib: &Library) {
    let root = backup_root(lib);
    let max = max_gb(lib) * GB;
    if let Err(e) = lib.with_conn(|c| prune(c, &root, now(), max)) {
        eprintln!("pruning tag backups: {e}");
    }
}

// ---------- commands ----------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchInfo {
    pub id: i64,
    pub source: String,
    pub label: String,
    pub created_at: i64,
    pub undone_at: Option<i64>,
    pub pruned: bool,
    pub files: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryFile {
    pub path: String,
    pub summary: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryOverview {
    pub batches: Vec<BatchInfo>,
    pub backup_bytes: u64,
    pub keep_days: i64,
    /// Size limit in GB, 0 = no backups kept.
    pub max_gb: u64,
}

#[tauri::command]
pub fn tag_history(lib: tauri::State<'_, Library>) -> Result<HistoryOverview, String> {
    let batches = lib.with_conn(|c| {
        c.prepare(
            "SELECT b.id, b.source, b.label, b.created_at, b.undone_at, b.pruned, COUNT(h.id)
             FROM tag_batches b LEFT JOIN tag_history h ON h.batch_id = b.id
             GROUP BY b.id ORDER BY b.created_at DESC, b.id DESC LIMIT 200",
        )?
        .query_map([], |r| {
            Ok(BatchInfo {
                id: r.get(0)?,
                source: r.get(1)?,
                label: r.get(2)?,
                created_at: r.get(3)?,
                undone_at: r.get(4)?,
                pruned: r.get(5)?,
                files: r.get(6)?,
            })
        })?
        .collect()
    })?;
    let root = backup_root(&lib);
    let backup_bytes = std::fs::read_dir(&root).map(|it| it.flatten().map(|e| dir_size(&e.path())).sum()).unwrap_or(0);
    Ok(HistoryOverview { batches, backup_bytes, keep_days: KEEP_DAYS, max_gb: max_gb(&lib) })
}

/// New size limit; older backups beyond it are deleted at once.
#[tauri::command]
pub fn tag_backup_limit_set(gb: u64, lib: tauri::State<'_, Library>) -> Result<(), String> {
    if !ALLOWED_GB.contains(&gb) {
        return Err(err0("safety.bad_limit"));
    }
    lib.set_setting(SETTING_MAX_GB, &gb.to_string())?;
    prune_library(&lib);
    Ok(())
}

#[tauri::command]
pub fn tag_history_files(batch_id: i64, lib: tauri::State<'_, Library>) -> Result<Vec<HistoryFile>, String> {
    lib.with_conn(|c| {
        c.prepare("SELECT path, summary FROM tag_history WHERE batch_id = ?1 ORDER BY id")?
            .query_map([batch_id], |r| Ok(HistoryFile { path: r.get(0)?, summary: r.get(1)? }))?
            .collect()
    })
}

#[tauri::command]
pub async fn tag_undo(batch_id: i64, force: bool, app: tauri::AppHandle, lib: tauri::State<'_, Library>) -> Result<UndoResult, String> {
    use tauri::Manager;
    let db = lib.db_path_for_threads();
    let (result, dirs) = tauri::async_runtime::spawn_blocking(move || {
        let c = crate::db::open(&db).map_err(|e| e.to_string())?;
        undo(&c, batch_id, force)
    })
    .await
    .map_err(|e| e.to_string())??;
    if !dirs.is_empty() {
        app.state::<Library>().request_scan(app.clone(), super::scanner::Scope::Subtrees(dirs));
    }
    Ok(result)
}

/// Deletes all backups (no batch can be undone afterwards).
#[tauri::command]
pub fn tag_backups_clear(lib: tauri::State<'_, Library>) -> Result<(), String> {
    let root = backup_root(&lib);
    lib.with_conn(|c| prune(c, &root, i64::MAX / 2, 0).map(|_| ()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn write_wav(path: &Path, frames: usize, seed: i16) {
        let data_len = (frames * 4) as u32;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&44_100u32.to_le_bytes());
        b.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
        b.extend_from_slice(&4u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let v = (i as i16).wrapping_mul(7).wrapping_add(seed);
            b.extend_from_slice(&v.to_le_bytes());
            b.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(path, b).unwrap();
    }

    fn batch(c: &Connection, dir: &Path) -> Batch {
        c.execute("INSERT INTO tag_batches (source, label, created_at) VALUES ('test', 't', 100)", []).unwrap();
        Batch::in_dir(c.last_insert_rowid(), dir.join("backups").join(c.last_insert_rowid().to_string()))
    }

    #[test]
    fn audio_hash_ignores_tags_but_sees_audio() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        write_wav(&p, 20_000, 0);
        let h = audio_hash(&p).unwrap();
        crate::library::tag_writer::write_tags(&p, &crate::library::tag_writer::TagChanges { title: Some("X".into()), ..Default::default() }, &crate::library::tag_writer::CoverChange::Keep).unwrap();
        assert_eq!(audio_hash(&p), Some(h));
        write_wav(&p, 20_000, 1);
        assert_ne!(audio_hash(&p), Some(h));
    }

    #[test]
    fn write_backs_up_records_and_undoes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        write_wav(&p, 20_000, 0);
        let original = std::fs::read(&p).unwrap();
        let c = db::open_in_memory().unwrap();
        let mut b = batch(&c, dir.path());
        let changes = crate::library::tag_writer::TagChanges { title: Some("Neu".into()), ..Default::default() };
        b.write(Some(1), &p, "Titel", |p| crate::library::tag_writer::write_tags(p, &changes, &crate::library::tag_writer::CoverChange::Keep)).unwrap();
        let id = b.id;
        b.record(&c).unwrap();
        assert_ne!(std::fs::read(&p).unwrap(), original);
        let (r, dirs) = undo(&c, id, false).unwrap();
        assert_eq!(r, UndoResult { restored: 1, ..Default::default() });
        assert_eq!(dirs, vec![dir.path().to_path_buf()]);
        assert_eq!(std::fs::read(&p).unwrap(), original, "byte-exact original");
        assert!(undo(&c, id, false).is_err(), "only once");
    }

    #[test]
    fn changed_audio_is_rolled_back() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        write_wav(&p, 20_000, 0);
        let original = std::fs::read(&p).unwrap();
        let c = db::open_in_memory().unwrap();
        let mut b = batch(&c, dir.path());
        let e = b.write(None, &p, "", |p| {
            write_wav(p, 20_000, 5);
            Ok(())
        });
        assert_eq!(e, Err(err0("safety.audio_changed")));
        assert_eq!(std::fs::read(&p).unwrap(), original);
        // A failing writer also leaves the file as it was.
        let e = b.write(None, &p, "", |p| {
            std::fs::write(p, b"broken").unwrap();
            Err("boom".into())
        });
        assert_eq!(e, Err("boom".to_string()));
        assert_eq!(std::fs::read(&p).unwrap(), original);
        // Nothing written successfully: the batch disappears.
        let id = b.id;
        b.record(&c).unwrap();
        assert_eq!(c.query_row("SELECT COUNT(*) FROM tag_batches WHERE id = ?1", [id], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn files_changed_since_are_conflicts_unless_forced() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        write_wav(&p, 20_000, 0);
        let original = std::fs::read(&p).unwrap();
        let c = db::open_in_memory().unwrap();
        let mut b = batch(&c, dir.path());
        let changes = crate::library::tag_writer::TagChanges { album: Some("A".into()), ..Default::default() };
        b.write(None, &p, "", |p| crate::library::tag_writer::write_tags(p, &changes, &crate::library::tag_writer::CoverChange::Keep)).unwrap();
        let id = b.id;
        b.record(&c).unwrap();
        // Someone else changes the file afterwards.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let other = crate::library::tag_writer::TagChanges { album: Some("B and more text".into()), ..Default::default() };
        crate::library::tag_writer::write_tags(&p, &other, &crate::library::tag_writer::CoverChange::Keep).unwrap();
        let (r, _) = undo(&c, id, false).unwrap();
        assert_eq!((r.restored, r.conflicts.len()), (0, 1));
        let (r, _) = undo(&c, id, true).unwrap();
        assert_eq!(r.restored, 1);
        assert_eq!(std::fs::read(&p).unwrap(), original);
    }

    #[test]
    fn prune_by_age_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("backups");
        let c = db::open_in_memory().unwrap();
        for (id, created, bytes) in [(1, 0, 10usize), (2, 9_000_000, 10), (3, 9_500_000, 10)] {
            c.execute("INSERT INTO tag_batches (id, source, label, created_at) VALUES (?1, 's', 'l', ?2)", params![id, created]).unwrap();
            std::fs::create_dir_all(root.join(id.to_string())).unwrap();
            std::fs::write(root.join(id.to_string()).join("1.wav"), vec![0u8; bytes]).unwrap();
        }
        // Batch 1 is too old; of the rest only 15 bytes fit, so batch 2 (older) goes too.
        let n = prune(&c, &root, 10_000_000, 15).unwrap();
        assert_eq!(n, 2);
        assert!(root.join("3").exists() && !root.join("2").exists() && !root.join("1").exists());
        let pruned: i64 = c.query_row("SELECT SUM(pruned) FROM tag_batches", [], |r| r.get(0)).unwrap();
        assert_eq!(pruned, 2);
    }

    #[test]
    fn backups_never_outgrow_the_limit_or_get_pruned_while_writing() {
        let dir = tempfile::tempdir().unwrap();
        let (p1, p2) = (dir.path().join("a.wav"), dir.path().join("b.wav"));
        write_wav(&p1, 20_000, 0);
        write_wav(&p2, 20_000, 1);
        let c = db::open_in_memory().unwrap();
        // An id no other test uses: the set of running batches is shared by all tests.
        c.execute("INSERT INTO tag_batches (id, source, label, created_at) VALUES (900001, 'test', '', 1)", []).unwrap();
        let mut b = Batch::in_dir(900001, dir.path().join("backups").join("900001"));
        let changes = crate::library::tag_writer::TagChanges { title: Some("X".into()), ..Default::default() };
        let tag = |p: &Path| crate::library::tag_writer::write_tags(p, &changes, &crate::library::tag_writer::CoverChange::Keep);
        // A running batch is skipped by pruning, even with a limit of 0.
        active().lock().unwrap().insert(b.id);
        b.write(None, &p1, "", tag).unwrap();
        assert_eq!(prune(&c, &dir.path().join("backups"), i64::MAX / 2, 0).unwrap(), 0);
        assert!(b.dir.join("1.wav").exists());
        // Over its limit, the batch drops its backups and keeps none from then on.
        b.max_bytes = 1;
        b.write(None, &p2, "", tag).unwrap();
        assert!(!b.keep);
        assert_eq!(std::fs::read_dir(&b.dir).unwrap().count(), 0, "no copies left on disk");
        assert_eq!(b.entries.len(), 2, "both writes recorded");
        drop(b);
    }

    #[test]
    fn sidecars_are_backed_up_or_removed_again_on_undo() {
        let dir = tempfile::tempdir().unwrap();
        let (new_lrc, old_lrc) = (dir.path().join("a.lrc"), dir.path().join("b.lrc"));
        std::fs::write(&old_lrc, b"[00:01.00]old").unwrap();
        let c = db::open_in_memory().unwrap();
        let mut b = batch(&c, dir.path());
        b.write_sidecar(None, &new_lrc, b"[00:01.00]new", "lrc").unwrap();
        b.write_sidecar(None, &old_lrc, b"[00:01.00]replaced", "lrc").unwrap();
        // Written twice in one batch: still "created", undo must delete it.
        b.write_sidecar(None, &new_lrc, b"[00:01.00]newer", "lrc").unwrap();
        let id = b.id;
        b.record(&c).unwrap();
        let (r, _) = undo(&c, id, false).unwrap();
        assert_eq!(r.restored, 2, "{r:?}");
        assert!(!new_lrc.exists(), "created sidecar removed");
        assert_eq!(std::fs::read(&old_lrc).unwrap(), b"[00:01.00]old", "existing one restored");
    }

    #[test]
    fn without_keeping_the_audio_check_still_works_but_no_undo() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        write_wav(&p, 20_000, 0);
        let original = std::fs::read(&p).unwrap();
        let c = db::open_in_memory().unwrap();
        let mut b = batch(&c, dir.path());
        b.keep = false;
        assert_eq!(b.write(None, &p, "", |p| { write_wav(p, 20_000, 3); Ok(()) }), Err(err0("safety.audio_changed")));
        assert_eq!(std::fs::read(&p).unwrap(), original);
        let changes = crate::library::tag_writer::TagChanges { title: Some("X".into()), ..Default::default() };
        b.write(None, &p, "title", |p| crate::library::tag_writer::write_tags(p, &changes, &crate::library::tag_writer::CoverChange::Keep)).unwrap();
        let (id, bdir) = (b.id, b.dir.clone());
        b.record(&c).unwrap();
        assert!(!bdir.exists(), "backup removed");
        assert_eq!(undo(&c, id, false), Err(err0("safety.pruned")));
    }
}
