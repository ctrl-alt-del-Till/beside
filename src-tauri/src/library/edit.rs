//! Tag editing commands: edit fields and cover of one or many files, cover previews, settings.

use super::scanner::Scope;
use super::tag_writer::{CoverChange, TagChanges, write_tags};
use super::{Library, SETTING_WRITE_BACK};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, State};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditResult {
    pub written: usize,
    /// "file: reason" for files that could not be written (read-only, in use, …).
    pub failed: Vec<String>,
}

fn paths_for(lib: &Library, ids: &[i64]) -> Result<Vec<PathBuf>, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn.prepare_cached("SELECT path FROM tracks WHERE id = ?1").map_err(|e| e.to_string())?;
    let paths: Vec<String> = ids.iter().filter_map(|id| stmt.query_row([id], |r| r.get::<_, String>(0)).ok()).collect();
    // Navidrome songs are no files here: nothing to edit or show.
    if paths.iter().any(|p| crate::navidrome::is_remote(p)) {
        return Err(crate::errors::err0("navidrome.read_only"));
    }
    Ok(paths.into_iter().map(PathBuf::from).collect())
}

/// Writes the changes into every file, then rescans their folders so the library follows.
#[tauri::command]
pub async fn edit_tags(
    track_ids: Vec<i64>,
    changes: TagChanges,
    cover_path: Option<String>,
    remove_cover: bool,
    app: AppHandle,
    lib: State<'_, Library>,
) -> Result<EditResult, String> {
    let paths = paths_for(&lib, &track_ids)?;
    let cover = match (cover_path, remove_cover) {
        (Some(p), _) => CoverChange::Set(std::fs::read(&p).map_err(|e| crate::errors::err("tags.cover_read", e))?),
        (None, true) => CoverChange::Remove,
        (None, false) => CoverChange::Keep,
    };
    if changes.is_empty() && cover == CoverChange::Keep {
        return Ok(EditResult { written: 0, failed: Vec::new() });
    }
    // Edited by hand: the analysis result must not come back on the rescan.
    if changes.bpm.is_some() || changes.musical_key.is_some() {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare_cached(
                "UPDATE tracks SET analyzed_bpm = CASE WHEN ?2 THEN NULL ELSE analyzed_bpm END,
                    analyzed_key = CASE WHEN ?3 THEN NULL ELSE analyzed_key END WHERE id = ?1",
            )
            .map_err(|e| e.to_string())?;
        for id in &track_ids {
            stmt.execute(rusqlite::params![id, changes.bpm.is_some(), changes.musical_key.is_some()]).map_err(|e| e.to_string())?;
        }
    }
    let label = batch_label(&paths);
    let mut batch = super::safety::Batch::begin(&lib, "edit", &label)?;
    let summary = changes.summary(&cover);
    let (written, failed, dirs, batch) = tauri::async_runtime::spawn_blocking(move || {
        let (mut written, mut failed, mut dirs) = (0, Vec::new(), Vec::new());
        for path in &paths {
            match batch.write(None, path, &summary, |p| write_tags(p, &changes, &cover)) {
                Ok(()) => {
                    written += 1;
                    if let Some(d) = path.parent() {
                        dirs.push(d.to_path_buf());
                    }
                }
                Err(e) => failed.push(format!("{}: {e}", file_name(path))),
            }
        }
        (written, failed, dirs, batch)
    })
    .await
    .map_err(|e| e.to_string())?;
    batch.finish(&lib)?;
    if !dirs.is_empty() {
        app.state::<Library>().request_scan(app.clone(), Scope::Subtrees(dirs));
    }
    Ok(EditResult { written, failed })
}

/// Name for the write history: the album folder for files from one folder, else the first file
/// and how many more.
pub fn batch_label(paths: &[PathBuf]) -> String {
    let Some(first) = paths.first() else { return String::new() };
    let same_dir = paths.iter().all(|p| p.parent() == first.parent());
    match (paths.len(), same_dir) {
        (1, _) => file_name(first),
        (_, true) => first.parent().map(file_name).unwrap_or_default(),
        (n, false) => format!("{} +{}", file_name(first), n - 1),
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

/// Shows the files in Explorer (Windows) or Finder (macOS), selected. Tracks from several folders:
/// only the folder of the first one is opened.
#[tauri::command]
pub fn reveal_tracks(track_ids: Vec<i64>, lib: State<'_, Library>) -> Result<(), String> {
    let paths = paths_for(&lib, &track_ids)?;
    let Some(first) = paths.first() else { return Ok(()) };
    let same_dir: Vec<&PathBuf> = paths.iter().filter(|p| p.parent() == first.parent()).collect();
    let result = if same_dir.len() == 1 {
        tauri_plugin_opener::reveal_item_in_dir(first)
    } else {
        tauri_plugin_opener::reveal_items_in_dir(same_dir)
    };
    result.map_err(|e| crate::errors::err("files.reveal", e))
}

/// Small JPEG of an image file, for the cover preview in the tag editor.
#[tauri::command]
pub async fn image_preview(path: String) -> Result<Response, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let img = image::open(&path).map_err(|e| crate::errors::err("tags.image_read", e))?;
        let thumb = img.thumbnail(400, 400).to_rgb8();
        let mut out = std::io::Cursor::new(Vec::new());
        thumb.write_to(&mut out, image::ImageFormat::Jpeg).map_err(|e| e.to_string())?;
        Ok(Response::new(out.into_inner()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Settings the frontend may read and change.
const UI_SETTINGS: [&str; 3] = [SETTING_WRITE_BACK, super::lyrics::SETTING_WRITE_LRC, super::analysis::SETTING_WRITE_TAGS];

#[tauri::command]
pub fn app_setting_get(key: String, lib: State<'_, Library>) -> Result<Option<String>, String> {
    if !UI_SETTINGS.contains(&key.as_str()) {
        return Err(crate::errors::err("settings.unknown", key));
    }
    Ok(lib.setting(&key))
}

#[tauri::command]
pub fn app_setting_set(key: String, value: String, lib: State<'_, Library>) -> Result<(), String> {
    if !UI_SETTINGS.contains(&key.as_str()) {
        return Err(crate::errors::err("settings.unknown", key));
    }
    lib.set_setting(&key, &value)
}
