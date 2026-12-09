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
    Ok(ids.iter().filter_map(|id| stmt.query_row([id], |r| r.get::<_, String>(0)).ok()).map(PathBuf::from).collect())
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
        (Some(p), _) => CoverChange::Set(std::fs::read(&p).map_err(|e| format!("Cover-Datei: {e}"))?),
        (None, true) => CoverChange::Remove,
        (None, false) => CoverChange::Keep,
    };
    if changes.is_empty() && cover == CoverChange::Keep {
        return Ok(EditResult { written: 0, failed: Vec::new() });
    }
    let (written, failed, dirs) = tauri::async_runtime::spawn_blocking(move || {
        let (mut written, mut failed, mut dirs) = (0, Vec::new(), Vec::new());
        for path in &paths {
            match write_tags(path, &changes, &cover) {
                Ok(()) => {
                    written += 1;
                    if let Some(d) = path.parent() {
                        dirs.push(d.to_path_buf());
                    }
                }
                Err(e) => failed.push(format!("{}: {e}", file_name(path))),
            }
        }
        (written, failed, dirs)
    })
    .await
    .map_err(|e| e.to_string())?;
    if !dirs.is_empty() {
        app.state::<Library>().request_scan(app.clone(), Scope::Subtrees(dirs));
    }
    Ok(EditResult { written, failed })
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
    result.map_err(|e| format!("Speicherort kann nicht geöffnet werden: {e}"))
}

/// Small JPEG of an image file, for the cover preview in the tag editor.
#[tauri::command]
pub async fn image_preview(path: String) -> Result<Response, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let img = image::open(&path).map_err(|e| format!("Bild kann nicht gelesen werden: {e}"))?;
        let thumb = img.thumbnail(400, 400).to_rgb8();
        let mut out = std::io::Cursor::new(Vec::new());
        thumb.write_to(&mut out, image::ImageFormat::Jpeg).map_err(|e| e.to_string())?;
        Ok(Response::new(out.into_inner()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Settings the frontend may read and change.
const UI_SETTINGS: [&str; 2] = [SETTING_WRITE_BACK, super::lyrics::SETTING_WRITE_LRC];

#[tauri::command]
pub fn app_setting_get(key: String, lib: State<'_, Library>) -> Result<Option<String>, String> {
    if !UI_SETTINGS.contains(&key.as_str()) {
        return Err(format!("unbekannte Einstellung {key}"));
    }
    Ok(lib.setting(&key))
}

#[tauri::command]
pub fn app_setting_set(key: String, value: String, lib: State<'_, Library>) -> Result<(), String> {
    if !UI_SETTINGS.contains(&key.as_str()) {
        return Err(format!("unbekannte Einstellung {key}"));
    }
    lib.set_setting(&key, &value)
}
