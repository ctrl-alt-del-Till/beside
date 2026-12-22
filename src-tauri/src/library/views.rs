//! Queries and edits behind the library views (album view, track lists).

use super::Library;
use super::rating::{AlbumRating, album_rating, next_rating};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use tauri::State;

/// One row of a track list.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackRow {
    pub id: i64,
    pub disc_no: Option<u32>,
    pub track_no: Option<u32>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_id: Option<i64>,
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub duration_ms: u64,
    pub rating: u8,
    pub comment: Option<String>,
    pub format: String,
    pub bitrate: Option<u32>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub bpm: Option<f64>,
    pub musical_key: Option<String>,
    /// Camelot code of the key ("3A"), if it could be read.
    pub camelot: Option<String>,
    pub play_count: u32,
    pub path: String,
    pub album_artist: String,
    pub last_played: Option<i64>,
    pub added_at: i64,
    pub explicit: bool,
    /// Dynamic range (DR meter), after the quality check.
    pub dr: Option<u8>,
    /// "ok", "lossy", "upsampled", "padded" or "na"; None while not checked.
    pub quality_verdict: Option<String>,
    /// Hz of a hard cut in the spectrum.
    pub quality_cutoff: Option<u32>,
    /// 0–100 from the audio analysis, or set by hand.
    pub danceability: Option<u8>,
    /// `danceability` was set by hand (the analysis leaves it alone).
    pub danceability_manual: bool,
    /// Times skipped with "Next" before the play counted.
    pub skip_count: u32,
}

pub(crate) const TRACK_COLUMNS: &str = "id, disc_no, track_no, title, artist, album, album_id, year, genre, duration_ms, rating,
     comment, format, bitrate, sample_rate, bit_depth, bpm, musical_key, play_count, path, album_artist, last_played, added_at, explicit, dr, quality_verdict, quality_cutoff, danceability, danceability_manual, skip_count";

pub(crate) fn track_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<TrackRow> {
    track_from_row_at(r, 0)
}

/// Reads `TRACK_COLUMNS` starting at column `o` (for queries that select other columns first).
pub(crate) fn track_from_row_at(r: &rusqlite::Row<'_>, o: usize) -> rusqlite::Result<TrackRow> {
    Ok(TrackRow {
        id: r.get(o)?,
        disc_no: r.get(o + 1)?,
        track_no: r.get(o + 2)?,
        title: r.get(o + 3)?,
        artist: r.get(o + 4)?,
        album: r.get(o + 5)?,
        album_id: r.get(o + 6)?,
        year: r.get(o + 7)?,
        genre: r.get(o + 8)?,
        duration_ms: r.get::<_, i64>(o + 9)?.max(0) as u64,
        rating: r.get(o + 10)?,
        comment: r.get(o + 11)?,
        format: r.get(o + 12)?,
        bitrate: r.get(o + 13)?,
        sample_rate: r.get(o + 14)?,
        bit_depth: r.get(o + 15)?,
        bpm: r.get(o + 16)?,
        camelot: r.get::<_, Option<String>>(o + 17)?.as_deref().and_then(super::camelot::code),
        musical_key: r.get(o + 17)?,
        play_count: r.get(o + 18)?,
        path: r.get(o + 19)?,
        album_artist: r.get(o + 20)?,
        last_played: r.get(o + 21)?,
        added_at: r.get(o + 22)?,
        explicit: r.get(o + 23)?,
        dr: r.get(o + 24)?,
        quality_verdict: r.get(o + 25)?,
        quality_cutoff: r.get(o + 26)?,
        danceability: r.get(o + 27)?,
        danceability_manual: r.get(o + 28)?,
        skip_count: r.get(o + 29)?,
    })
}

fn track_by_id(conn: &Connection, id: i64) -> rusqlite::Result<Option<TrackRow>> {
    conn.query_row(&format!("SELECT {TRACK_COLUMNS} FROM tracks WHERE id = ?1"), [id], track_from_row).optional()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDetail {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub year: Option<i64>,
    pub cover: Option<String>,
    pub duration_ms: u64,
    pub rating: AlbumRating,
    pub tracks: Vec<TrackRow>,
}

fn album_tracks(conn: &Connection, album_id: i64) -> rusqlite::Result<Vec<TrackRow>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {TRACK_COLUMNS} FROM tracks WHERE album_id = ?1
         ORDER BY COALESCE(disc_no, 1), COALESCE(track_no, 9999), path"
    ))?;
    let rows = stmt.query_map([album_id], track_from_row)?;
    rows.collect()
}

fn album_rating_of(conn: &Connection, album_id: i64) -> rusqlite::Result<AlbumRating> {
    let mut stmt = conn.prepare_cached("SELECT rating FROM tracks WHERE album_id = ?1")?;
    let ratings = stmt.query_map([album_id], |r| r.get::<_, u8>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(album_rating(ratings))
}

pub fn album_detail(conn: &Connection, album_id: i64) -> rusqlite::Result<Option<AlbumDetail>> {
    let head = conn
        .query_row(
            "SELECT id, title, artist, year, NULLIF(cover_path, '') FROM albums WHERE id = ?1",
            [album_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((id, title, artist, year, cover)) = head else { return Ok(None) };
    let tracks = album_tracks(conn, album_id)?;
    let rating = album_rating(tracks.iter().map(|t| t.rating));
    let duration_ms = tracks.iter().map(|t| t.duration_ms).sum();
    Ok(Some(AlbumDetail { id, title, artist, year, cover, duration_ms, rating, tracks }))
}

/// Result of a rating change: the track's new value and its album's new average.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingChange {
    pub rating: u8,
    pub previous: u8,
    pub album_id: Option<i64>,
    pub album_rating: Option<AlbumRating>,
}

/// Applies a star click (clicking the set star clears it).
pub fn click_rating(conn: &Connection, track_id: i64, stars: u8) -> rusqlite::Result<RatingChange> {
    let (current, album_id): (u8, Option<i64>) =
        conn.query_row("SELECT rating, album_id FROM tracks WHERE id = ?1", [track_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let rating = next_rating(current, stars);
    conn.execute("UPDATE tracks SET rating = ?2 WHERE id = ?1", params![track_id, rating])?;
    let album_rating = album_id.map(|a| album_rating_of(conn, a)).transpose()?;
    Ok(RatingChange { rating, previous: current, album_id, album_rating })
}

/// Stores a comment; blank text removes it.
pub fn set_comment(conn: &Connection, track_id: i64, comment: &str) -> rusqlite::Result<Option<String>> {
    let trimmed = comment.trim_end();
    let value = (!trimmed.trim().is_empty()).then(|| trimmed.to_string());
    conn.execute("UPDATE tracks SET comment = ?2 WHERE id = ?1", params![track_id, value])?;
    Ok(value)
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DanceChange {
    pub danceability: Option<u8>,
    pub manual: bool,
}

/// Sets the danceability by hand (0–100); None goes back to the estimate of the analysis.
pub fn set_danceability(conn: &Connection, track_id: i64, value: Option<u8>) -> rusqlite::Result<DanceChange> {
    match value {
        Some(v) => conn.execute("UPDATE tracks SET danceability = ?2, danceability_manual = 1 WHERE id = ?1", params![track_id, v.min(100)])?,
        None => conn.execute("UPDATE tracks SET danceability = analyzed_dance, danceability_manual = 0 WHERE id = ?1", [track_id])?,
    };
    conn.query_row("SELECT danceability, danceability_manual FROM tracks WHERE id = ?1", [track_id], |r| {
        Ok(DanceChange { danceability: r.get(0)?, manual: r.get(1)? })
    })
}

const LIST_ORDER: &str = "album_artist COLLATE NOCASE, album COLLATE NOCASE, COALESCE(disc_no, 1), COALESCE(track_no, 9999), path";

fn tracks_where(conn: &Connection, condition: &str, params: impl rusqlite::Params) -> rusqlite::Result<Vec<TrackRow>> {
    let mut stmt = conn.prepare_cached(&format!("SELECT {TRACK_COLUMNS} FROM tracks WHERE {condition} ORDER BY {LIST_ORDER}"))?;
    let rows = stmt.query_map(params, track_from_row)?;
    rows.collect()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistSummary {
    pub name: String,
    pub album_count: i64,
    pub track_count: i64,
    /// Cover of one of the artist's albums.
    pub cover: Option<String>,
}

/// Artists as album artists, so compilations do not split into hundreds of entries.
pub fn list_artists(conn: &Connection) -> rusqlite::Result<Vec<ArtistSummary>> {
    let mut stmt = conn.prepare_cached(
        "SELECT MIN(t.album_artist), COUNT(DISTINCT t.album_id), COUNT(*),
                (SELECT NULLIF(a.cover_path, '') FROM albums a
                 WHERE a.artist_key = LOWER(TRIM(t.album_artist)) AND a.cover_path <> ''
                 ORDER BY a.year DESC LIMIT 1)
         FROM tracks t
         WHERE t.album_artist <> ''
         GROUP BY LOWER(TRIM(t.album_artist))
         ORDER BY LOWER(TRIM(t.album_artist))",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(ArtistSummary { name: r.get(0)?, album_count: r.get(1)?, track_count: r.get(2)?, cover: r.get(3)? })
    })?;
    rows.collect()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDetail {
    pub name: String,
    pub albums: Vec<super::AlbumSummary>,
    /// The artist's albums by release type (albums, EPs, singles, live, compilations), each
    /// newest first; only types that occur.
    pub releases: Vec<ReleaseGroup>,
    /// Other artists' albums (compilations, features) with tracks by this artist.
    pub appears_on: Vec<super::AlbumSummary>,
    /// Tracks where the artist is album artist or track artist (features on other albums).
    pub tracks: Vec<TrackRow>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseGroup {
    pub kind: super::release_type::ReleaseKind,
    pub albums: Vec<super::AlbumSummary>,
}

fn album_summary(r: &rusqlite::Row) -> rusqlite::Result<super::AlbumSummary> {
    Ok(super::AlbumSummary {
        id: r.get(0)?,
        title: r.get(1)?,
        artist: r.get(2)?,
        year: r.get(3)?,
        track_count: r.get(4)?,
        cover: r.get(5)?,
    })
}

/// Track artist is the artist, alone or with others ("A feat. B", "A & B", "B, A").
const TRACK_BY_ARTIST: &str = "(LOWER(TRIM(t.artist)) = ?1
     OR LOWER(t.artist) LIKE ?1 || ' feat%' OR LOWER(t.artist) LIKE ?1 || ' ft.%' OR LOWER(t.artist) LIKE ?1 || ' & %'
     OR LOWER(t.artist) LIKE ?1 || ', %' OR LOWER(t.artist) LIKE '% & ' || ?1 OR LOWER(t.artist) LIKE '%, ' || ?1
     OR LOWER(t.artist) LIKE '% feat. ' || ?1 OR LOWER(t.artist) LIKE '% feat ' || ?1 OR LOWER(t.artist) LIKE '% ft. ' || ?1)";

pub fn artist_detail(conn: &Connection, name: &str) -> rusqlite::Result<ArtistDetail> {
    use super::release_type::{classify, ReleaseKind};
    let key = super::scanner::album_key(name);
    let mut stmt = conn.prepare_cached(
        "SELECT a.id, a.title, a.artist, a.year, COUNT(t.id), NULLIF(a.cover_path, ''),
                GROUP_CONCAT(COALESCE(t.release_type, ''), '|')
         FROM albums a JOIN tracks t ON t.album_id = a.id
         WHERE a.artist_key = ?1
         GROUP BY a.id ORDER BY a.year DESC, a.title_key",
    )?;
    let rows = stmt
        .query_map([&key], |r| Ok((album_summary(r)?, r.get::<_, Option<String>>(6)?.unwrap_or_default())))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut by_kind: std::collections::BTreeMap<ReleaseKind, Vec<super::AlbumSummary>> = Default::default();
    let mut albums = Vec::with_capacity(rows.len());
    for (album, types) in rows {
        let kind = classify(types.split('|').map(|t| Some(t).filter(|t| !t.is_empty())), &album.title);
        by_kind.entry(kind).or_default().push(album.clone());
        albums.push(album);
    }
    let releases = by_kind.into_iter().map(|(kind, albums)| ReleaseGroup { kind, albums }).collect();

    let appears_on = conn
        .prepare_cached(&format!(
            "SELECT a.id, a.title, a.artist, a.year, COUNT(t.id), NULLIF(a.cover_path, '')
             FROM albums a JOIN tracks t ON t.album_id = a.id
             WHERE a.artist_key <> ?1 AND {TRACK_BY_ARTIST}
             GROUP BY a.id ORDER BY a.year DESC, a.title_key"
        ))?
        .query_map([&key], album_summary)?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let tracks = tracks_where(conn, "LOWER(TRIM(album_artist)) = ?1 OR LOWER(TRIM(artist)) = ?1", [&key])?;
    Ok(ArtistDetail { name: name.to_string(), albums, releases, appears_on, tracks })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenreSummary {
    pub name: String,
    pub track_count: i64,
    pub album_count: i64,
}

pub fn list_genres(conn: &Connection) -> rusqlite::Result<Vec<GenreSummary>> {
    let mut stmt = conn.prepare_cached(
        "SELECT MIN(genre), COUNT(*), COUNT(DISTINCT album_id) FROM tracks
         WHERE genre IS NOT NULL AND TRIM(genre) <> ''
         GROUP BY LOWER(TRIM(genre)) ORDER BY LOWER(TRIM(genre))",
    )?;
    let rows = stmt.query_map([], |r| Ok(GenreSummary { name: r.get(0)?, track_count: r.get(1)?, album_count: r.get(2)? }))?;
    rows.collect()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub name: String,
    pub path: String,
    pub track_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderListing {
    /// `None` at the top level (the music folders themselves).
    pub path: Option<String>,
    /// Parent inside the library, `None` if the parent is the top level.
    pub parent: Option<String>,
    pub folders: Vec<FolderEntry>,
    /// From the music folder down to this folder, for breadcrumbs.
    pub crumbs: Vec<FolderEntry>,
    /// Tracks directly in this folder.
    pub tracks: Vec<TrackRow>,
}

/// Groups `paths` below `dir` by their next path component. Returns (sub folders, files directly in dir).
pub fn split_folder<'a>(dir: &str, paths: impl Iterator<Item = &'a str>) -> (Vec<FolderEntry>, Vec<&'a str>) {
    let sep = if dir.contains('\\') { '\\' } else { '/' };
    let prefix = format!("{}{sep}", dir.trim_end_matches(['/', '\\']));
    let mut folders: std::collections::BTreeMap<String, usize> = Default::default();
    let mut direct = Vec::new();
    for p in paths {
        let Some(rest) = p.strip_prefix(&prefix) else { continue };
        match rest.find(['/', '\\']) {
            Some(i) => *folders.entry(rest[..i].to_string()).or_default() += 1,
            None => direct.push(p),
        }
    }
    let mut entries: Vec<FolderEntry> = folders
        .into_iter()
        .map(|(name, track_count)| FolderEntry { path: format!("{prefix}{name}"), name, track_count })
        .collect();
    entries.sort_by_key(|e| e.name.to_lowercase());
    (entries, direct)
}

pub fn folder_listing(conn: &Connection, path: Option<&str>) -> rusqlite::Result<FolderListing> {
    let roots = super::folders(conn)?;
    let Some(path) = path else {
        let mut folders = Vec::new();
        for root in &roots {
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM tracks WHERE substr(path, 1, length(?1) + 1) IN (?1 || '\\', ?1 || '/')",
                [root],
                |r| r.get(0),
            )?;
            let name = std::path::Path::new(root).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(root.clone());
            folders.push(FolderEntry { name, path: root.clone(), track_count: count as usize });
        }
        return Ok(FolderListing { path: None, parent: None, folders, crumbs: Vec::new(), tracks: Vec::new() });
    };

    let dir = path.trim_end_matches(['/', '\\']);
    let mut stmt = conn.prepare_cached(
        "SELECT path FROM tracks WHERE substr(path, 1, length(?1) + 1) IN (?1 || '\\', ?1 || '/')",
    )?;
    let paths: Vec<String> = stmt.query_map([dir], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let (folders, direct) = split_folder(dir, paths.iter().map(String::as_str));
    let direct: std::collections::HashSet<&str> = direct.into_iter().collect();
    let tracks = tracks_where(conn, "substr(path, 1, length(?1) + 1) IN (?1 || '\\', ?1 || '/')", [dir])?
        .into_iter()
        .filter(|t| direct.contains(t.path.as_str()))
        .collect();
    let parent = std::path::Path::new(dir)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|p| roots.iter().any(|r| std::path::Path::new(p).starts_with(r)));
    let crumbs = roots
        .iter()
        .find(|r| std::path::Path::new(dir).starts_with(r.as_str()))
        .map(|root| crumbs_below(root, dir))
        .unwrap_or_default();
    Ok(FolderListing { path: Some(dir.to_string()), parent, folders, crumbs, tracks })
}

/// The music folder and every folder between it and `dir`.
fn crumbs_below(root: &str, dir: &str) -> Vec<FolderEntry> {
    let root_path = std::path::Path::new(root);
    let mut out = vec![FolderEntry {
        name: root_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(root.to_string()),
        path: root.to_string(),
        track_count: 0,
    }];
    let mut acc = root_path.to_path_buf();
    if let Ok(rest) = std::path::Path::new(dir).strip_prefix(root_path) {
        for part in rest.components() {
            acc.push(part);
            out.push(FolderEntry {
                name: part.as_os_str().to_string_lossy().into_owned(),
                path: acc.to_string_lossy().into_owned(),
                track_count: 0,
            });
        }
    }
    out
}

// ---- Tauri commands ----

#[tauri::command]
pub fn get_album(album_id: i64, lib: State<'_, Library>) -> Result<Option<AlbumDetail>, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    album_detail(&conn, album_id).map_err(|e| e.to_string())
}

/// One track; None if it is not in the library (files opened from outside have negative ids).
#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Credit {
    /// "lyricist", "producer", … (see `tags::CREDIT_ROLES`).
    pub role: String,
    pub name: String,
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackCredits {
    pub composer: Option<String>,
    pub credits: Vec<Credit>,
}

pub(crate) fn track_credits(conn: &Connection, track_id: i64) -> rusqlite::Result<TrackCredits> {
    let (composer, json): (Option<String>, Option<String>) = conn
        .query_row("SELECT composer, credits FROM tracks WHERE id = ?1", [track_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .unwrap_or_default();
    let pairs: Vec<(String, String)> = json.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
    Ok(TrackCredits { composer, credits: pairs.into_iter().map(|(role, name)| Credit { role, name }).collect() })
}

/// Composer and other credits from the tags (for the detail area and the info window).
#[tauri::command]
pub fn get_track_credits(track_id: i64, lib: State<'_, Library>) -> Result<TrackCredits, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    track_credits(&conn, track_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_track(track_id: i64, lib: State<'_, Library>) -> Result<Option<TrackRow>, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    track_by_id(&conn, track_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn rate_track(
    track_id: i64,
    stars: u8,
    lib: State<'_, Library>,
    lfm: State<'_, crate::scrobble::Scrobbler>,
) -> Result<RatingChange, String> {
    let change = {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        click_rating(&conn, track_id, stars).map_err(|e| e.to_string())?
    };
    if let Some(path) = lib.write_back_path(track_id) {
        let stars = change.rating;
        std::thread::spawn(move || {
            if let Err(e) = super::tag_writer::write_rating(&path, stars) {
                eprintln!("could not write rating to {}: {e}", path.display());
            }
        });
    }
    // 5 stars = loved on Last.fm (if enabled; the Last.fm worker checks the setting).
    if (change.rating == 5) != (change.previous == 5)
        && let Some(info) = lib.track_info(track_id)
    {
        lfm.love(info, change.rating == 5);
    }
    Ok(change)
}

#[tauri::command]
pub fn set_track_comment(track_id: i64, comment: String, lib: State<'_, Library>) -> Result<Option<String>, String> {
    let saved = {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        set_comment(&conn, track_id, &comment).map_err(|e| e.to_string())?
    };
    if let Some(path) = lib.write_back_path(track_id) {
        let value = saved.clone();
        std::thread::spawn(move || {
            if let Err(e) = super::tag_writer::write_comment(&path, value.as_deref()) {
                eprintln!("could not write comment to {}: {e}", path.display());
            }
        });
    }
    Ok(saved)
}

#[tauri::command]
pub fn set_track_danceability(track_id: i64, value: Option<u8>, lib: State<'_, Library>) -> Result<DanceChange, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    set_danceability(&conn, track_id, value).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_all_tracks(lib: State<'_, Library>) -> Result<Vec<TrackRow>, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    tracks_where(&conn, "1", []).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_artists(lib: State<'_, Library>) -> Result<Vec<ArtistSummary>, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    list_artists(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_artist(name: String, lib: State<'_, Library>) -> Result<ArtistDetail, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    artist_detail(&conn, &name).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_genres(lib: State<'_, Library>) -> Result<Vec<GenreSummary>, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    list_genres(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_genre_tracks(name: String, lib: State<'_, Library>) -> Result<Vec<TrackRow>, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    tracks_where(&conn, "LOWER(TRIM(genre)) = LOWER(TRIM(?1))", [&name]).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_folder(path: Option<String>, lib: State<'_, Library>) -> Result<FolderListing, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    folder_listing(&conn, path.as_deref()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn setup() -> Connection {
        let conn = db::open_in_memory().unwrap();
        conn.execute("INSERT INTO albums (id, artist, title, artist_key, title_key, year) VALUES (1, 'A', 'B', 'a', 'b', 2021)", []).unwrap();
        for (i, rating) in [4, 0, 5, 0].iter().enumerate() {
            conn.execute(
                "INSERT INTO tracks (path, title, artist, album_artist, album, album_id, track_no, duration_ms, rating, format, added_at, file_size, file_mtime)
                 VALUES (?1, ?1, 'A', 'A', 'B', 1, ?2, 60000, ?3, 'FLAC', 0, 0, 0)",
                params![format!("t{i}"), i as i64 + 1, rating],
            )
            .unwrap();
        }
        conn
    }

    #[test]
    fn album_detail_includes_rating_and_duration() {
        let conn = setup();
        let a = album_detail(&conn, 1).unwrap().unwrap();
        assert_eq!(a.tracks.len(), 4);
        assert_eq!(a.duration_ms, 240_000);
        assert_eq!((a.rating.rated, a.rating.total, a.rating.stars), (2, 4, 4.5));
        assert!(album_detail(&conn, 99).unwrap().is_none());
    }

    #[test]
    fn single_track_or_none_outside_the_library() {
        let conn = setup();
        assert_eq!(track_by_id(&conn, 3).unwrap().unwrap().rating, 5);
        assert!(track_by_id(&conn, -1).unwrap().is_none());
    }

    #[test]
    fn rating_click_updates_album_average() {
        let conn = setup();
        let change = click_rating(&conn, 2, 3).unwrap();
        assert_eq!(change.rating, 3);
        assert_eq!(change.album_rating.unwrap().rated, 3);
        // Same star again clears it.
        let change = click_rating(&conn, 2, 3).unwrap();
        assert_eq!(change.rating, 0);
        assert_eq!(change.album_rating.unwrap().rated, 2);
    }

    #[test]
    fn blank_comment_is_removed() {
        let conn = setup();
        assert_eq!(set_comment(&conn, 1, "Zeile 1\nZeile 2\n").unwrap().as_deref(), Some("Zeile 1\nZeile 2"));
        assert_eq!(set_comment(&conn, 1, "  \n ").unwrap(), None);
        let stored: Option<String> = conn.query_row("SELECT comment FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(stored, None);
    }

    fn insert(conn: &Connection, path: &str, artist: &str, album_artist: &str, genre: Option<&str>) {
        conn.execute(
            "INSERT INTO tracks (path, title, artist, album_artist, album, genre, format, added_at, file_size, file_mtime)
             VALUES (?1, ?1, ?2, ?3, 'X', ?4, 'MP3', 0, 0, 0)",
            params![path, artist, album_artist, genre],
        )
        .unwrap();
    }

    #[test]
    fn artists_group_case_insensitively_and_include_features() {
        let conn = db::open_in_memory().unwrap();
        insert(&conn, "/m/1", "Daft Punk", "Daft Punk", None);
        insert(&conn, "/m/2", "daft punk ", "daft punk ", None);
        insert(&conn, "/m/3", "Daft Punk", "Various Artists", None);
        let artists = list_artists(&conn).unwrap();
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[0].track_count, 2);
        // The feature on the compilation shows up on the artist page.
        assert_eq!(artist_detail(&conn, "Daft Punk").unwrap().tracks.len(), 3);
    }

    #[test]
    fn genres_are_counted_and_blank_ones_skipped() {
        let conn = db::open_in_memory().unwrap();
        insert(&conn, "/m/1", "A", "A", Some("House"));
        insert(&conn, "/m/2", "A", "A", Some("house"));
        insert(&conn, "/m/3", "A", "A", Some(" "));
        insert(&conn, "/m/4", "A", "A", None);
        let g = list_genres(&conn).unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].track_count, 2);
    }

    #[test]
    fn folder_split_by_next_component() {
        let paths = ["D:\\Musik\\A\\1.flac", "D:\\Musik\\A\\B\\2.flac", "D:\\Musik\\top.mp3", "D:\\Musikalisch\\x.mp3"];
        let (folders, direct) = split_folder("D:\\Musik", paths.iter().copied());
        assert_eq!(folders.len(), 1);
        assert_eq!((folders[0].name.as_str(), folders[0].track_count), ("A", 2));
        assert_eq!(folders[0].path, "D:\\Musik\\A");
        assert_eq!(direct, vec!["D:\\Musik\\top.mp3"]);
    }

    #[test]
    fn folder_listing_walks_the_tree() {
        let conn = db::open_in_memory().unwrap();
        conn.execute("INSERT INTO music_folders (path, added_at) VALUES ('/m', 0)", []).unwrap();
        insert(&conn, "/m/a/1.mp3", "A", "A", None);
        insert(&conn, "/m/a/b/2.mp3", "A", "A", None);
        insert(&conn, "/m/3.mp3", "A", "A", None);
        let top = folder_listing(&conn, None).unwrap();
        assert_eq!((top.folders.len(), top.folders[0].track_count), (1, 3));
        let root = folder_listing(&conn, Some("/m")).unwrap();
        assert_eq!((root.folders.len(), root.tracks.len(), root.parent.as_deref()), (1, 1, None));
        let a = folder_listing(&conn, Some("/m/a")).unwrap();
        assert_eq!((a.folders.len(), a.tracks.len(), a.parent.as_deref()), (1, 1, Some("/m")));
        let names: Vec<&str> = a.crumbs.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["m", "a"]);
    }

    /// Timing for big libraries: `cargo test --release -- --ignored list_50k --nocapture`
    #[test]
    #[ignore]
    fn list_50k_tracks_timing() {
        let conn = db::open_in_memory().unwrap();
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..50_000 {
            tx.execute(
                "INSERT INTO tracks (path, title, artist, album_artist, album, genre, comment, format, bitrate, sample_rate, added_at, file_size, file_mtime)
                 VALUES (?1, ?2, ?3, ?3, ?4, 'House', 'Ein Kommentar', 'FLAC', 900, 44100, 0, 0, 0)",
                params![format!("D:\\Musik\\Artist {}\\Album {}\\{i:05} Track.flac", i / 200, i / 12), format!("Track {i}"), format!("Artist {}", i / 200), format!("Album {}", i / 12)],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let started = std::time::Instant::now();
        let rows = tracks_where(&conn, "1", []).unwrap();
        let query = started.elapsed();
        let json = serde_json::to_string(&rows).unwrap();
        println!("{} rows: query {:?}, json {:?} total, {} KB", rows.len(), query, started.elapsed(), json.len() / 1024);
    }

    #[test]
    fn artist_detail_groups_releases_and_finds_appearances() {
        let conn = db::open_in_memory().unwrap();
        for (id, artist, title, year) in [(1, "A", "First", 2020), (2, "A", "Small - EP", 2021), (3, "A", "Live", 2022), (4, "Various Artists", "Hits", 2023), (5, "C", "Other", 2019)] {
            conn.execute(
                "INSERT INTO albums (id, artist, title, artist_key, title_key, year) VALUES (?1, ?2, ?3, LOWER(?2), LOWER(?3), ?4)",
                params![id, artist, title, year],
            )
            .unwrap();
        }
        let tracks: [(i64, &str, &str, Option<&str>); 6] = [
            (1, "A", "A", Some("album")),
            (2, "A", "A", None),
            (3, "A", "A", Some("album; live")),
            (4, "A feat. B", "Various Artists", Some("compilation")),
            (5, "C & A", "C", None),
            (5, "Ca", "C", None),
        ];
        for (i, (album, artist, album_artist, kind)) in tracks.iter().enumerate() {
            conn.execute(
                "INSERT INTO tracks (path, title, artist, album_artist, album, album_id, release_type, format, added_at, file_size, file_mtime)
                 VALUES (?1, ?1, ?2, ?3, 'x', ?4, ?5, 'MP3', 0, 0, 0)",
                params![format!("t{i}"), artist, album_artist, album, kind],
            )
            .unwrap();
        }
        let d = artist_detail(&conn, "a").unwrap();
        let groups: Vec<_> = d.releases.iter().map(|g| (g.kind, g.albums.iter().map(|a| a.id).collect::<Vec<_>>())).collect();
        use crate::library::release_type::ReleaseKind::*;
        assert_eq!(groups, vec![(Album, vec![1]), (Ep, vec![2]), (Live, vec![3])]);
        assert_eq!(d.appears_on.iter().map(|a| a.id).collect::<Vec<_>>(), vec![4, 5]);
    }
}
