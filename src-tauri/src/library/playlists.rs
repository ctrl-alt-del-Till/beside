//! Playlists, playlist folders and their items.

use super::Library;
use super::smart::{self, SmartRules};
use super::views::{TRACK_COLUMNS, TrackRow, track_from_row_at};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::State;

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistInfo {
    pub id: i64,
    pub name: String,
    pub folder_id: Option<i64>,
    pub position: i64,
    pub pinned: bool,
    pub track_count: i64,
    pub duration_ms: i64,
    pub last_used_at: Option<i64>,
    /// Smart playlists have rules instead of items.
    pub smart: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderInfo {
    pub id: i64,
    pub name: String,
    pub parent_id: Option<i64>,
    pub position: i64,
    pub collapsed: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistTree {
    pub folders: Vec<FolderInfo>,
    pub playlists: Vec<PlaylistInfo>,
}

pub fn tree(conn: &Connection) -> rusqlite::Result<PlaylistTree> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, name, parent_id, position, collapsed FROM playlist_folders ORDER BY position, name COLLATE NOCASE",
    )?;
    let folders = stmt
        .query_map([], |r| Ok(FolderInfo { id: r.get(0)?, name: r.get(1)?, parent_id: r.get(2)?, position: r.get(3)?, collapsed: r.get(4)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt = conn.prepare_cached(
        "SELECT p.id, p.name, p.folder_id, p.position, p.pinned, COUNT(i.id), COALESCE(SUM(t.duration_ms), 0), p.last_used_at, p.rules
         FROM playlists p
         LEFT JOIN playlist_items i ON i.playlist_id = p.id
         LEFT JOIN tracks t ON t.id = i.track_id
         GROUP BY p.id ORDER BY p.position, p.name COLLATE NOCASE",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                PlaylistInfo {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    folder_id: r.get(2)?,
                    position: r.get(3)?,
                    pinned: r.get(4)?,
                    track_count: r.get(5)?,
                    duration_ms: r.get(6)?,
                    last_used_at: r.get(7)?,
                    smart: false,
                },
                r.get::<_, Option<String>>(8)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut playlists = Vec::with_capacity(rows.len());
    for (mut info, rules) in rows {
        // Smart playlists: count what the rules match right now.
        if let Some(rules) = rules.as_deref().and_then(|j| serde_json::from_str::<SmartRules>(j).ok()) {
            let p = smart::preview(conn, &rules, now())?;
            info.smart = true;
            info.track_count = p.count as i64;
            info.duration_ms = p.duration_ms as i64;
        }
        playlists.push(info);
    }
    Ok(PlaylistTree { folders, playlists })
}

fn clean_name(name: &str, fallback: &str) -> String {
    let n = name.trim();
    if n.is_empty() { fallback.to_string() } else { n.to_string() }
}

pub fn create(conn: &Connection, name: &str, folder_id: Option<i64>) -> rusqlite::Result<i64> {
    let position: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM playlists WHERE folder_id IS ?1",
        [folder_id],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO playlists (name, folder_id, position, created_at, last_used_at) VALUES (?1, ?2, ?3, ?4, ?4)",
        params![clean_name(name, "Neue Playlist"), folder_id, position, now()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn create_folder(conn: &Connection, name: &str, parent_id: Option<i64>) -> rusqlite::Result<i64> {
    let position: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_folders WHERE parent_id IS ?1",
        [parent_id],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO playlist_folders (name, parent_id, position) VALUES (?1, ?2, ?3)",
        params![clean_name(name, "Neuer Ordner"), parent_id, position],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Deleting a folder keeps its contents: they move up to the folder's parent.
pub fn delete_folder(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let parent: Option<i64> = conn
        .query_row("SELECT parent_id FROM playlist_folders WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .flatten();
    conn.execute("UPDATE playlists SET folder_id = ?2 WHERE folder_id = ?1", params![id, parent])?;
    conn.execute("UPDATE playlist_folders SET parent_id = ?2 WHERE parent_id = ?1", params![id, parent])?;
    conn.execute("DELETE FROM playlist_folders WHERE id = ?1", [id])?;
    Ok(())
}

/// Puts a folder into another one, unless that would nest it inside itself.
pub fn move_folder(conn: &Connection, id: i64, parent_id: Option<i64>) -> rusqlite::Result<bool> {
    let mut cursor = parent_id;
    while let Some(c) = cursor {
        if c == id {
            return Ok(false);
        }
        cursor = conn.query_row("SELECT parent_id FROM playlist_folders WHERE id = ?1", [c], |r| r.get(0)).optional()?.flatten();
    }
    conn.execute("UPDATE playlist_folders SET parent_id = ?2 WHERE id = ?1", params![id, parent_id])?;
    Ok(true)
}

/// Moves a playlist into `folder_id`, placed before `before_id` (or at the end).
pub fn move_playlist(conn: &Connection, id: i64, folder_id: Option<i64>, before_id: Option<i64>) -> rusqlite::Result<()> {
    let mut siblings: Vec<i64> = conn
        .prepare_cached("SELECT id FROM playlists WHERE folder_id IS ?1 AND id <> ?2 ORDER BY position, name COLLATE NOCASE")?
        .query_map(params![folder_id, id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let at = before_id.and_then(|b| siblings.iter().position(|&s| s == b)).unwrap_or(siblings.len());
    siblings.insert(at, id);
    let tx = conn.unchecked_transaction()?;
    tx.execute("UPDATE playlists SET folder_id = ?2 WHERE id = ?1", params![id, folder_id])?;
    for (pos, pid) in siblings.iter().enumerate() {
        tx.execute("UPDATE playlists SET position = ?2 WHERE id = ?1", params![pid, pos as i64])?;
    }
    tx.commit()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDetail {
    pub id: i64,
    pub name: String,
    pub rules: Option<SmartRules>,
    pub tracks: Vec<PlaylistTrack>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistTrack {
    /// Entry id in a normal playlist; smart playlists have no entries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_id: Option<i64>,
    #[serde(flatten)]
    pub track: TrackRow,
}

pub fn detail(conn: &Connection, id: i64) -> rusqlite::Result<Option<PlaylistDetail>> {
    let Some((name, rules)) = conn
        .query_row("SELECT name, rules FROM playlists WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?)))
        .optional()?
    else {
        return Ok(None);
    };
    if let Some(rules) = rules.as_deref().and_then(|j| serde_json::from_str::<SmartRules>(j).ok()) {
        let tracks = smart::tracks(conn, &rules, now())?.into_iter().map(|track| PlaylistTrack { item_id: None, track }).collect();
        return Ok(Some(PlaylistDetail { id, name, rules: Some(rules), tracks }));
    }
    let cols: String = TRACK_COLUMNS.split(',').map(|c| format!("t.{}", c.trim())).collect::<Vec<_>>().join(", ");
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT i.id, {cols} FROM playlist_items i JOIN tracks t ON t.id = i.track_id
         WHERE i.playlist_id = ?1 ORDER BY i.position, i.id"
    ))?;
    let tracks = stmt
        .query_map([id], |r| {
            let item_id: Option<i64> = r.get(0)?;
            let track = track_from_row_at(r, 1)?;
            Ok(PlaylistTrack { item_id, track })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(PlaylistDetail { id, name, rules: None, tracks }))
}

/// How many of `track_ids` are already in the playlist.
pub fn count_present(conn: &Connection, playlist_id: i64, track_ids: &[i64]) -> rusqlite::Result<usize> {
    let present = present_ids(conn, playlist_id)?;
    Ok(track_ids.iter().filter(|id| present.contains(id)).count())
}

/// For every normal playlist: how many distinct tracks of `track_ids` it contains (only
/// playlists with at least one, for the picker's check marks).
pub fn membership(conn: &Connection, track_ids: &[i64]) -> rusqlite::Result<Vec<(i64, usize)>> {
    let wanted: HashSet<i64> = track_ids.iter().copied().collect();
    let mut counts: std::collections::HashMap<i64, HashSet<i64>> = std::collections::HashMap::new();
    let mut stmt = conn.prepare_cached(
        "SELECT i.playlist_id, i.track_id FROM playlist_items i JOIN playlists p ON p.id = i.playlist_id WHERE p.rules IS NULL",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (pl, track) = row?;
        if wanted.contains(&track) {
            counts.entry(pl).or_default().insert(track);
        }
    }
    let mut out: Vec<(i64, usize)> = counts.into_iter().map(|(pl, set)| (pl, set.len())).collect();
    out.sort_unstable();
    Ok(out)
}

/// Removes every entry of these tracks from the playlist; returns how many entries went.
pub fn remove_tracks(conn: &Connection, playlist_id: i64, track_ids: &[i64]) -> rusqlite::Result<usize> {
    let tx = conn.unchecked_transaction()?;
    let mut removed = 0;
    {
        let mut del = tx.prepare_cached("DELETE FROM playlist_items WHERE playlist_id = ?1 AND track_id = ?2")?;
        for id in track_ids.iter().collect::<HashSet<_>>() {
            removed += del.execute(params![playlist_id, id])?;
        }
    }
    tx.commit()?;
    renumber(conn, playlist_id)?;
    Ok(removed)
}

fn present_ids(conn: &Connection, playlist_id: i64) -> rusqlite::Result<HashSet<i64>> {
    conn.prepare_cached("SELECT track_id FROM playlist_items WHERE playlist_id = ?1")?
        .query_map([playlist_id], |r| r.get(0))?
        .collect()
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AddResult {
    pub added: usize,
    pub skipped: usize,
}

/// Appends tracks. With `skip_duplicates`, tracks already in the playlist (or repeated in the
/// input) are left out.
pub fn add(conn: &Connection, playlist_id: i64, track_ids: &[i64], skip_duplicates: bool) -> rusqlite::Result<AddResult> {
    let is_smart: bool = conn.query_row("SELECT rules IS NOT NULL FROM playlists WHERE id = ?1", [playlist_id], |r| r.get(0))?;
    if is_smart {
        // The UI never offers this; refuse quietly instead of storing entries nobody sees.
        return Ok(AddResult { added: 0, skipped: track_ids.len() });
    }
    let mut present = if skip_duplicates { present_ids(conn, playlist_id)? } else { HashSet::new() };
    let mut position: i64 =
        conn.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_items WHERE playlist_id = ?1", [playlist_id], |r| r.get(0))?;
    let tx = conn.unchecked_transaction()?;
    let mut result = AddResult { added: 0, skipped: 0 };
    {
        let mut insert = tx.prepare_cached("INSERT INTO playlist_items (playlist_id, track_id, position) VALUES (?1, ?2, ?3)")?;
        for &tid in track_ids {
            if skip_duplicates && !present.insert(tid) {
                result.skipped += 1;
                continue;
            }
            insert.execute(params![playlist_id, tid, position])?;
            position += 1;
            result.added += 1;
        }
    }
    tx.execute("UPDATE playlists SET last_used_at = ?2 WHERE id = ?1", params![playlist_id, now()])?;
    tx.commit()?;
    Ok(result)
}

pub fn remove_items(conn: &Connection, playlist_id: i64, item_ids: &[i64]) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    {
        let mut del = tx.prepare_cached("DELETE FROM playlist_items WHERE playlist_id = ?1 AND id = ?2")?;
        for id in item_ids {
            del.execute(params![playlist_id, id])?;
        }
    }
    tx.commit()?;
    renumber(conn, playlist_id)
}

/// New order after moving `moving` (kept in their current relative order) before `before`
/// (or to the end). `before` must not be one of the moved items.
pub fn reorder(order: &[i64], moving: &[i64], before: Option<i64>) -> Vec<i64> {
    let moving_set: HashSet<i64> = moving.iter().copied().collect();
    let moved: Vec<i64> = order.iter().copied().filter(|id| moving_set.contains(id)).collect();
    let mut rest: Vec<i64> = order.iter().copied().filter(|id| !moving_set.contains(id)).collect();
    let at = before.and_then(|b| rest.iter().position(|&id| id == b)).unwrap_or(rest.len());
    rest.splice(at..at, moved);
    rest
}

pub fn move_items(conn: &Connection, playlist_id: i64, item_ids: &[i64], before_item: Option<i64>) -> rusqlite::Result<()> {
    let order = item_order(conn, playlist_id)?;
    write_order(conn, &reorder(&order, item_ids, before_item))
}

fn item_order(conn: &Connection, playlist_id: i64) -> rusqlite::Result<Vec<i64>> {
    conn.prepare_cached("SELECT id FROM playlist_items WHERE playlist_id = ?1 ORDER BY position, id")?
        .query_map([playlist_id], |r| r.get(0))?
        .collect()
}

fn write_order(conn: &Connection, order: &[i64]) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    {
        let mut upd = tx.prepare_cached("UPDATE playlist_items SET position = ?2 WHERE id = ?1")?;
        for (pos, id) in order.iter().enumerate() {
            upd.execute(params![id, pos as i64])?;
        }
    }
    tx.commit()
}

fn renumber(conn: &Connection, playlist_id: i64) -> rusqlite::Result<()> {
    let order = item_order(conn, playlist_id)?;
    write_order(conn, &order)
}

pub fn create_smart(conn: &Connection, name: &str, rules: &SmartRules, folder_id: Option<i64>) -> rusqlite::Result<i64> {
    let id = create(conn, name, folder_id)?;
    save_rules(conn, id, rules)?;
    Ok(id)
}

pub fn save_rules(conn: &Connection, id: i64, rules: &SmartRules) -> rusqlite::Result<()> {
    let json = serde_json::to_string(rules).expect("rules serialize");
    conn.execute("UPDATE playlists SET rules = ?2 WHERE id = ?1", params![id, json])?;
    Ok(())
}

// ---- Tauri commands ----

macro_rules! with_conn {
    ($lib:expr, |$c:ident| $body:expr) => {{
        let $c = $lib.conn.lock().map_err(|e| e.to_string())?;
        $body.map_err(|e: rusqlite::Error| e.to_string())
    }};
}

#[tauri::command]
pub fn playlist_tree(lib: State<'_, Library>) -> Result<PlaylistTree, String> {
    with_conn!(lib, |c| tree(&c))
}

#[tauri::command]
pub fn playlist_create(name: String, folder_id: Option<i64>, lib: State<'_, Library>) -> Result<i64, String> {
    with_conn!(lib, |c| create(&c, &name, folder_id))
}

#[tauri::command]
pub fn playlist_rename(id: i64, name: String, lib: State<'_, Library>) -> Result<(), String> {
    with_conn!(lib, |c| c.execute("UPDATE playlists SET name = ?2 WHERE id = ?1", params![id, clean_name(&name, "Playlist")]).map(|_| ()))
}

#[tauri::command]
pub fn playlist_delete(id: i64, lib: State<'_, Library>) -> Result<(), String> {
    with_conn!(lib, |c| c.execute("DELETE FROM playlists WHERE id = ?1", [id]).map(|_| ()))
}

#[tauri::command]
pub fn playlist_set_pinned(id: i64, pinned: bool, lib: State<'_, Library>) -> Result<(), String> {
    with_conn!(lib, |c| c.execute("UPDATE playlists SET pinned = ?2 WHERE id = ?1", params![id, pinned]).map(|_| ()))
}

#[tauri::command]
pub fn playlist_move(id: i64, folder_id: Option<i64>, before_id: Option<i64>, lib: State<'_, Library>) -> Result<(), String> {
    with_conn!(lib, |c| move_playlist(&c, id, folder_id, before_id))
}

#[tauri::command]
pub fn playlist_folder_create(name: String, parent_id: Option<i64>, lib: State<'_, Library>) -> Result<i64, String> {
    with_conn!(lib, |c| create_folder(&c, &name, parent_id))
}

#[tauri::command]
pub fn playlist_folder_rename(id: i64, name: String, lib: State<'_, Library>) -> Result<(), String> {
    with_conn!(lib, |c| c.execute("UPDATE playlist_folders SET name = ?2 WHERE id = ?1", params![id, clean_name(&name, "Ordner")]).map(|_| ()))
}

#[tauri::command]
pub fn playlist_folder_delete(id: i64, lib: State<'_, Library>) -> Result<(), String> {
    with_conn!(lib, |c| delete_folder(&c, id))
}

#[tauri::command]
pub fn playlist_folder_move(id: i64, parent_id: Option<i64>, lib: State<'_, Library>) -> Result<bool, String> {
    with_conn!(lib, |c| move_folder(&c, id, parent_id))
}

#[tauri::command]
pub fn playlist_folder_set_collapsed(id: i64, collapsed: bool, lib: State<'_, Library>) -> Result<(), String> {
    with_conn!(lib, |c| c.execute("UPDATE playlist_folders SET collapsed = ?2 WHERE id = ?1", params![id, collapsed]).map(|_| ()))
}

#[tauri::command]
pub fn playlist_get(id: i64, lib: State<'_, Library>) -> Result<Option<PlaylistDetail>, String> {
    with_conn!(lib, |c| detail(&c, id))
}

#[tauri::command]
pub fn playlist_count_present(playlist_id: i64, track_ids: Vec<i64>, lib: State<'_, Library>) -> Result<usize, String> {
    with_conn!(lib, |c| count_present(&c, playlist_id, &track_ids))
}

#[tauri::command]
pub fn playlist_membership(track_ids: Vec<i64>, lib: State<'_, Library>) -> Result<Vec<(i64, usize)>, String> {
    with_conn!(lib, |c| membership(&c, &track_ids))
}

#[tauri::command]
pub fn playlist_remove_tracks(playlist_id: i64, track_ids: Vec<i64>, lib: State<'_, Library>) -> Result<usize, String> {
    with_conn!(lib, |c| remove_tracks(&c, playlist_id, &track_ids))
}

#[tauri::command]
pub fn playlist_add(playlist_id: i64, track_ids: Vec<i64>, skip_duplicates: bool, lib: State<'_, Library>) -> Result<AddResult, String> {
    with_conn!(lib, |c| add(&c, playlist_id, &track_ids, skip_duplicates))
}

#[tauri::command]
pub fn playlist_remove_items(playlist_id: i64, item_ids: Vec<i64>, lib: State<'_, Library>) -> Result<(), String> {
    with_conn!(lib, |c| remove_items(&c, playlist_id, &item_ids))
}

#[tauri::command]
pub fn playlist_move_items(playlist_id: i64, item_ids: Vec<i64>, before_item: Option<i64>, lib: State<'_, Library>) -> Result<(), String> {
    with_conn!(lib, |c| move_items(&c, playlist_id, &item_ids, before_item))
}

/// Track ids of an album in album order (for adding a whole album).
#[tauri::command]
pub fn album_track_ids(album_id: i64, lib: State<'_, Library>) -> Result<Vec<i64>, String> {
    with_conn!(lib, |c| c
        .prepare_cached("SELECT id FROM tracks WHERE album_id = ?1 ORDER BY COALESCE(disc_no, 1), COALESCE(track_no, 9999), path")
        .and_then(|mut s| s.query_map([album_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()))
}

#[tauri::command]
pub fn smart_preview(rules: SmartRules, lib: State<'_, Library>) -> Result<smart::Preview, String> {
    with_conn!(lib, |c| smart::preview(&c, &rules, now()))
}

#[tauri::command]
pub fn smart_create(name: String, rules: SmartRules, folder_id: Option<i64>, lib: State<'_, Library>) -> Result<i64, String> {
    with_conn!(lib, |c| create_smart(&c, &name, &rules, folder_id))
}

#[tauri::command]
pub fn smart_update(id: i64, name: String, rules: SmartRules, lib: State<'_, Library>) -> Result<(), String> {
    with_conn!(lib, |c| {
        c.execute("UPDATE playlists SET name = ?2 WHERE id = ?1", params![id, clean_name(&name, "Smart-Playlist")])
            .and_then(|_| save_rules(&c, id, &rules))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn setup() -> Connection {
        let conn = db::open_in_memory().unwrap();
        for i in 1..=5 {
            conn.execute(
                "INSERT INTO tracks (id, path, title, artist, album_artist, album, format, added_at, file_size, file_mtime)
                 VALUES (?1, ?2, ?2, 'A', 'A', 'B', 'MP3', 0, 0, 0)",
                params![i, format!("t{i}")],
            )
            .unwrap();
        }
        conn
    }

    fn track_ids(conn: &Connection, pl: i64) -> Vec<i64> {
        detail(conn, pl).unwrap().unwrap().tracks.iter().map(|t| t.track.id).collect()
    }

    #[test]
    fn reorder_moves_block_before_target() {
        assert_eq!(reorder(&[1, 2, 3, 4, 5], &[4, 2], Some(1)), vec![2, 4, 1, 3, 5]);
        assert_eq!(reorder(&[1, 2, 3, 4, 5], &[1], None), vec![2, 3, 4, 5, 1]);
        assert_eq!(reorder(&[1, 2, 3], &[3], Some(2)), vec![1, 3, 2]);
        assert_eq!(reorder(&[1, 2, 3], &[], Some(2)), vec![1, 2, 3]);
    }

    #[test]
    fn add_with_and_without_duplicates() {
        let conn = setup();
        let pl = create(&conn, "  ", None).unwrap();
        assert_eq!(detail(&conn, pl).unwrap().unwrap().name, "Neue Playlist");
        assert_eq!(add(&conn, pl, &[1, 2], true).unwrap(), AddResult { added: 2, skipped: 0 });
        assert_eq!(count_present(&conn, pl, &[2, 3, 1]).unwrap(), 2);
        assert_eq!(add(&conn, pl, &[2, 3, 3], true).unwrap(), AddResult { added: 1, skipped: 2 });
        assert_eq!(add(&conn, pl, &[1], false).unwrap(), AddResult { added: 1, skipped: 0 });
        assert_eq!(track_ids(&conn, pl), vec![1, 2, 3, 1]);
    }

    #[test]
    fn membership_counts_distinct_tracks_and_remove_tracks_drops_all_entries() {
        let conn = setup();
        let a = create(&conn, "A", None).unwrap();
        let b = create(&conn, "B", None).unwrap();
        add(&conn, a, &[1, 2, 2, 3], false).unwrap();
        add(&conn, b, &[4], false).unwrap();
        assert_eq!(membership(&conn, &[2, 3, 5]).unwrap(), vec![(a, 2)]);
        assert_eq!(membership(&conn, &[1, 4]).unwrap(), vec![(a, 1), (b, 1)]);
        assert_eq!(remove_tracks(&conn, a, &[2, 2]).unwrap(), 2);
        assert_eq!(track_ids(&conn, a), vec![1, 3]);
    }

    #[test]
    fn remove_and_move_items() {
        let conn = setup();
        let pl = create(&conn, "P", None).unwrap();
        add(&conn, pl, &[1, 2, 3, 4], false).unwrap();
        let items: Vec<i64> = detail(&conn, pl).unwrap().unwrap().tracks.iter().map(|t| t.item_id.unwrap()).collect();
        move_items(&conn, pl, &[items[3]], Some(items[0])).unwrap();
        assert_eq!(track_ids(&conn, pl), vec![4, 1, 2, 3]);
        remove_items(&conn, pl, &[items[1]]).unwrap();
        assert_eq!(track_ids(&conn, pl), vec![4, 1, 3]);
        // Deleting a track from the library removes it from playlists.
        conn.execute("DELETE FROM tracks WHERE id = 3", []).unwrap();
        assert_eq!(track_ids(&conn, pl), vec![4, 1]);
    }

    #[test]
    fn folders_keep_contents_and_reject_cycles() {
        let conn = setup();
        let outer = create_folder(&conn, "Outer", None).unwrap();
        let inner = create_folder(&conn, "Inner", Some(outer)).unwrap();
        let pl = create(&conn, "P", Some(inner)).unwrap();
        assert!(!move_folder(&conn, outer, Some(inner)).unwrap());
        delete_folder(&conn, inner).unwrap();
        let t = tree(&conn).unwrap();
        assert_eq!(t.folders.len(), 1);
        assert_eq!(t.playlists.iter().find(|p| p.id == pl).unwrap().folder_id, Some(outer));
    }

    #[test]
    fn move_playlist_between_folders() {
        let conn = setup();
        let f = create_folder(&conn, "F", None).unwrap();
        let a = create(&conn, "A", None).unwrap();
        let b = create(&conn, "B", None).unwrap();
        let c = create(&conn, "C", Some(f)).unwrap();
        move_playlist(&conn, b, Some(f), Some(c)).unwrap();
        let t = tree(&conn).unwrap();
        let in_f: Vec<i64> = t.playlists.iter().filter(|p| p.folder_id == Some(f)).map(|p| p.id).collect();
        assert_eq!(in_f, vec![b, c]);
        assert_eq!(t.playlists.iter().find(|p| p.id == a).unwrap().folder_id, None);
    }

    #[test]
    fn smart_playlists_list_matching_tracks_and_refuse_items() {
        use crate::library::smart::{Field, Group, Node, Op, Rule};
        let conn = setup();
        conn.execute("UPDATE tracks SET rating = 5 WHERE id IN (2, 4)", []).unwrap();
        let rules = SmartRules {
            root: Group { rules: vec![Node::Rule(Rule { field: Field::Rating, op: Op::Greater, value: "3".into(), value2: String::new() })], ..Default::default() },
            ..Default::default()
        };
        let id = create_smart(&conn, "Top", &rules, None).unwrap();
        let d = detail(&conn, id).unwrap().unwrap();
        assert!(d.rules.is_some());
        assert_eq!(d.tracks.iter().map(|t| t.track.id).collect::<Vec<_>>(), vec![2, 4]);
        assert_eq!(tree(&conn).unwrap().playlists[0].track_count, 2);
        assert_eq!(add(&conn, id, &[1], false).unwrap(), AddResult { added: 0, skipped: 1 });
        // Live: a new rating shows up without touching the playlist.
        conn.execute("UPDATE tracks SET rating = 4 WHERE id = 1", []).unwrap();
        assert_eq!(detail(&conn, id).unwrap().unwrap().tracks.len(), 3);
    }
}
