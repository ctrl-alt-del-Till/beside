//! Playlists as files: M3U/M3U8 import and export, Serato crate export.

use super::Library;
use super::playlists::{self, AddResult};
use super::search::fold;
use super::views::TrackRow;
use crate::errors::{err, err0};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf, Prefix};
use tauri::State;

// ---------- M3U ----------

/// One entry of an M3U file: the path as written plus what `#EXTINF` says about it.
#[derive(Debug, Clone, PartialEq)]
pub struct M3uEntry {
    pub path: PathBuf,
    /// "Artist - Title" from `#EXTINF`, if any.
    pub info: Option<String>,
    pub duration_s: Option<i64>,
}

/// Decodes UTF-8 (with or without BOM); anything else is read as Windows-1252/Latin-1,
/// which is what older `.m3u` files from Windows players use.
pub fn decode_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// Parses an M3U/M3U8 playlist. Relative paths are resolved against `base` (the playlist's folder).
pub fn parse_m3u(text: &str, base: &Path) -> Vec<M3uEntry> {
    let mut out = Vec::new();
    let mut info: Option<(Option<i64>, Option<String>)> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let (dur, title) = rest.split_once(',').unwrap_or((rest, ""));
            let dur = dur.split_whitespace().next().and_then(|d| d.parse::<i64>().ok()).filter(|&d| d > 0);
            let title = title.trim();
            info = Some((dur, (!title.is_empty()).then(|| title.to_string())));
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let Some(path) = entry_path(line, base) else {
            info = None;
            continue;
        };
        let (duration_s, info_text) = info.take().unwrap_or((None, None));
        out.push(M3uEntry { path, info: info_text, duration_s });
    }
    out
}

fn entry_path(line: &str, base: &Path) -> Option<PathBuf> {
    let raw = if let Some(url) = line.strip_prefix("file://") {
        let decoded = percent_decode(url.strip_prefix("localhost").unwrap_or(url));
        // file:///C:/Musik/x.mp3 → C:/Musik/x.mp3
        if decoded.len() > 2 && decoded.as_bytes()[0] == b'/' && decoded.as_bytes()[2] == b':' {
            decoded[1..].to_string()
        } else {
            decoded
        }
    } else if line.contains("://") {
        return None; // Streams and other URLs.
    } else {
        line.to_string()
    };
    let path = PathBuf::from(&raw);
    Some(if is_absolute_any(&raw) { path } else { base.join(path) })
}

/// Absolute on this system, or a Windows drive path (`C:\…`) in a file made elsewhere.
fn is_absolute_any(s: &str) -> bool {
    let b = s.as_bytes();
    Path::new(s).is_absolute() || s.starts_with('/') || s.starts_with('\\') || (b.len() > 2 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Comparable form of a path: lowercase, one kind of separator, `.`/`..` resolved.
fn path_key(p: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for c in p.to_string_lossy().replace('\\', "/").split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c.to_lowercase()),
        }
    }
    parts.join("/")
}

fn file_name_key(p: &str) -> String {
    p.rsplit(['/', '\\']).next().unwrap_or(p).to_lowercase()
}

/// Splits "Artist - Title" (from `#EXTINF` or a file name) into folded artist and title.
fn artist_title(s: &str) -> Option<(String, String)> {
    let s = s.trim();
    let s = s.rsplit_once('.').filter(|(_, ext)| ext.len() <= 4 && !ext.contains(' ')).map_or(s, |(stem, _)| stem);
    let (artist, title) = s.split_once(" - ")?;
    // "01 - Artist - Title": drop a leading track number.
    let (artist, title) = match title.split_once(" - ") {
        Some((a, t)) if artist.trim().chars().all(|c| c.is_ascii_digit()) => (a, t),
        _ => (artist, title),
    };
    Some((fold(artist.trim()), fold(title.trim())))
}

struct LibraryIndex {
    by_path: HashMap<String, i64>,
    /// File name → ids; only used when it is unique.
    by_name: HashMap<String, Vec<i64>>,
    by_meta: HashMap<(String, String), Vec<(i64, u64)>>,
}

impl LibraryIndex {
    fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let mut idx = LibraryIndex { by_path: HashMap::new(), by_name: HashMap::new(), by_meta: HashMap::new() };
        let mut stmt = conn.prepare("SELECT id, path, artist, title, duration_ms FROM tracks")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let (id, path, artist, title, dur): (i64, String, String, String, i64) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?);
            let dur = dur.max(0) as u64;
            idx.by_path.insert(path_key(Path::new(&path)), id);
            idx.by_name.entry(file_name_key(&path)).or_default().push(id);
            idx.by_meta.entry((fold(&artist), fold(&title))).or_default().push((id, dur));
        }
        Ok(idx)
    }

    /// Path first, then a unique file name, then artist + title (duration within 5 s if known).
    fn find(&self, e: &M3uEntry) -> Option<i64> {
        if let Some(&id) = self.by_path.get(&path_key(&e.path)) {
            return Some(id);
        }
        let name = file_name_key(&e.path.to_string_lossy());
        if let Some([id]) = self.by_name.get(&name).map(Vec::as_slice) {
            return Some(*id);
        }
        let meta = e.info.as_deref().and_then(artist_title).or_else(|| artist_title(&name))?;
        let candidates = self.by_meta.get(&meta)?;
        match e.duration_s {
            Some(d) => candidates.iter().find(|(_, ms)| (*ms as i64 / 1000 - d).abs() <= 5).map(|(id, _)| *id),
            None => candidates.first().map(|(id, _)| *id),
        }
    }
}

/// Library track ids for the entries, in order, and the entries that were not found.
pub fn match_entries(conn: &Connection, entries: &[M3uEntry]) -> rusqlite::Result<(Vec<i64>, Vec<String>)> {
    let idx = LibraryIndex::load(conn)?;
    let mut ids = Vec::new();
    let mut missing = Vec::new();
    for e in entries {
        match idx.find(e) {
            Some(id) => ids.push(id),
            None => missing.push(e.info.clone().unwrap_or_else(|| e.path.to_string_lossy().into_owned())),
        }
    }
    Ok((ids, missing))
}

/// Writes an extended M3U. Paths below the playlist's folder are relative, others absolute.
pub fn write_m3u(tracks: &[TrackRow], target: &Path) -> String {
    let dir = target.parent().unwrap_or(Path::new(""));
    let mut out = String::from("#EXTM3U\n");
    // Navidrome songs have no file path another program could open.
    for t in tracks.iter().filter(|t| !crate::navidrome::is_remote(&t.path)) {
        let secs = t.duration_ms.div_ceil(1000);
        let label = if t.artist.is_empty() { t.title.clone() } else { format!("{} - {}", t.artist, t.title) };
        let path = Path::new(&t.path);
        let shown = path.strip_prefix(dir).ok().filter(|_| !dir.as_os_str().is_empty()).unwrap_or(path);
        out.push_str(&format!("#EXTINF:{secs},{}\n{}\n", label.replace(['\r', '\n'], " "), shown.display()));
    }
    out
}

// ---------- Serato ----------

/// A tagged field: 4-byte ASCII tag, 4-byte big-endian length, payload.
fn serato_field(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(tag);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
}

fn utf16be(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

/// The path as Serato stores it: relative to the root of its volume, with forward slashes.
/// `None` when the track lies on a different volume than the `_Serato_` folder.
pub fn serato_track_path(track: &Path, serato_volume: &Path) -> Option<String> {
    let rel = track.strip_prefix(serato_volume).ok()?;
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The volume a `_Serato_` folder belongs to: the drive root on Windows, `/Volumes/<name>` for
/// external disks on macOS, otherwise `/`. (Serato keeps the library of the system disk in the
/// music folder, but its paths are still relative to the disk's root.)
pub fn volume_root(path: &Path) -> PathBuf {
    let mut comps = path.components();
    match comps.next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) => PathBuf::from(format!("{}\\", p.as_os_str().to_string_lossy())),
            _ => PathBuf::from(p.as_os_str()),
        },
        Some(Component::RootDir) => {
            let rest: Vec<_> = comps.take(2).collect();
            match rest.as_slice() {
                [Component::Normal(v), Component::Normal(name)] if *v == "Volumes" => Path::new("/Volumes").join(name),
                _ => PathBuf::from("/"),
            }
        }
        _ => PathBuf::new(),
    }
}

/// The bytes of a `.crate` file for these track paths (already in Serato form).
pub fn crate_bytes(paths: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    serato_field(&mut out, b"vrsn", &utf16be("1.0/Serato ScratchLive Crate"));
    let mut sort = Vec::new();
    serato_field(&mut sort, b"tvcn", &utf16be("song"));
    serato_field(&mut sort, b"brev", &[0]);
    serato_field(&mut out, b"osrt", &sort);
    for column in ["song", "artist", "album", "length", "bpm", "key"] {
        let mut col = Vec::new();
        serato_field(&mut col, b"tvcn", &utf16be(column));
        serato_field(&mut col, b"tvcw", &utf16be("0"));
        serato_field(&mut out, b"ovct", &col);
    }
    for p in paths {
        let mut track = Vec::new();
        serato_field(&mut track, b"ptrk", &utf16be(p));
        serato_field(&mut out, b"otrk", &track);
    }
    out
}

/// File name of a crate: playlist folders become Serato sub-crates ("Folder%%Playlist.crate").
pub fn crate_file_name(folders: &[String], name: &str) -> String {
    let clean = |s: &str| -> String {
        let s: String = s.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) || c.is_control() { '_' } else { c }).collect();
        s.replace("%%", "%").trim().trim_end_matches('.').to_string()
    };
    let mut parts: Vec<String> = folders.iter().map(|f| clean(f)).filter(|f| !f.is_empty()).collect();
    let n = clean(name);
    parts.push(if n.is_empty() { "Playlist".into() } else { n });
    format!("{}.crate", parts.join("%%"))
}

/// The `_Serato_` folder for a chosen folder: itself, or a `_Serato_` folder inside it.
fn find_serato_dir(chosen: &Path) -> Option<PathBuf> {
    if chosen.file_name().is_some_and(|n| n.eq_ignore_ascii_case("_Serato_")) {
        return Some(chosen.to_path_buf());
    }
    let inner = chosen.join("_Serato_");
    inner.is_dir().then_some(inner)
}

fn folder_names(conn: &Connection, mut folder: Option<i64>) -> rusqlite::Result<Vec<String>> {
    let mut names = Vec::new();
    // Bounded: folders cannot form a cycle, but a broken database should not hang us.
    for _ in 0..64 {
        let Some(id) = folder else { break };
        let (name, parent): (String, Option<i64>) =
            conn.query_row("SELECT name, parent_id FROM playlist_folders WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        names.insert(0, name);
        folder = parent;
    }
    Ok(names)
}

// ---------- Commands ----------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub playlist_id: i64,
    pub name: String,
    pub added: usize,
    /// Entries not found in the library ("Artist - Title" or the path).
    pub missing: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub written: usize,
    /// Tracks left out (Serato: on another drive than the `_Serato_` folder).
    pub skipped: Vec<String>,
    pub file: String,
}

#[tauri::command]
pub fn playlist_import_m3u(path: String, folder_id: Option<i64>, lib: State<'_, Library>) -> Result<ImportResult, String> {
    let file = Path::new(&path);
    let bytes = std::fs::read(file).map_err(|e| err("playlists.file_read", e))?;
    let base = file.parent().unwrap_or(Path::new(""));
    let entries = parse_m3u(&decode_text(&bytes), base);
    let name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Playlist".into());
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    let (ids, missing) = match_entries(&conn, &entries).map_err(|e| e.to_string())?;
    let playlist_id = playlists::create(&conn, &name, folder_id).map_err(|e| e.to_string())?;
    let AddResult { added, .. } = playlists::add(&conn, playlist_id, &ids, false).map_err(|e| e.to_string())?;
    Ok(ImportResult { playlist_id, name, added, missing })
}

#[tauri::command]
pub fn playlist_export_m3u(id: i64, path: String, lib: State<'_, Library>) -> Result<ExportResult, String> {
    let detail = {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        playlists::detail(&conn, id).map_err(|e| e.to_string())?.ok_or_else(|| err0("playlists.not_found"))?
    };
    let target = Path::new(&path);
    let tracks: Vec<TrackRow> = detail.tracks.into_iter().map(|t| t.track).collect();
    std::fs::write(target, write_m3u(&tracks, target)).map_err(|e| err("playlists.file_write", e))?;
    Ok(ExportResult { written: tracks.len(), skipped: Vec::new(), file: path })
}

#[tauri::command]
pub fn playlist_export_serato(id: i64, serato_dir: String, lib: State<'_, Library>) -> Result<ExportResult, String> {
    let dir = find_serato_dir(Path::new(&serato_dir)).ok_or_else(|| err("playlists.no_serato", &serato_dir))?;
    let (detail, folders) = {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        let detail = playlists::detail(&conn, id).map_err(|e| e.to_string())?.ok_or_else(|| err0("playlists.not_found"))?;
        let folder: Option<i64> = conn
            .query_row("SELECT folder_id FROM playlists WHERE id = ?1", [id], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        (detail, folder_names(&conn, folder).map_err(|e| e.to_string())?)
    };
    let volume = volume_root(&dir);
    let mut paths = Vec::new();
    let mut skipped = Vec::new();
    for t in detail.tracks.iter().map(|t| &t.track) {
        match serato_track_path(Path::new(&t.path), &volume) {
            Some(p) => paths.push(p),
            None => skipped.push(if t.artist.is_empty() { t.title.clone() } else { format!("{} - {}", t.artist, t.title) }),
        }
    }
    let subcrates = dir.join("Subcrates");
    std::fs::create_dir_all(&subcrates).map_err(|e| err("playlists.file_write", e))?;
    let file = subcrates.join(crate_file_name(&folders, &detail.name));
    std::fs::write(&file, crate_bytes(&paths)).map_err(|e| err("playlists.file_write", e))?;
    Ok(ExportResult { written: paths.len(), skipped, file: file.to_string_lossy().into_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn parses_extended_m3u_with_relative_and_url_paths() {
        let text = "#EXTM3U\r\n#EXTINF:215,Daft Punk - One More Time\r\nDaft Punk/01.flac\r\n\r\n#EXTINF:-1,Stream\r\nhttp://radio/x\r\nfile:///C:/Musik/a%20b.mp3\r\n";
        let e = parse_m3u(text, Path::new("/lists"));
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].path, Path::new("/lists").join("Daft Punk/01.flac"));
        assert_eq!(e[0].info.as_deref(), Some("Daft Punk - One More Time"));
        assert_eq!(e[0].duration_s, Some(215));
        // The stream's #EXTINF does not stick to the next entry.
        assert_eq!(e[1].path, PathBuf::from("C:/Musik/a b.mp3"));
        assert_eq!(e[1].info, None);
    }

    #[test]
    fn decodes_latin1_and_utf8_bom() {
        assert_eq!(decode_text(b"\xEF\xBB\xBFR\xC3\xB6yksopp"), "Röyksopp");
        assert_eq!(decode_text(b"R\xF6yksopp"), "Röyksopp");
    }

    #[test]
    fn artist_title_from_names() {
        assert_eq!(artist_title("Röyksopp - Eple.mp3"), Some(("roeyksopp".into(), "eple".into())));
        assert_eq!(artist_title("03 - Air - La femme d'argent.flac"), Some(("air".into(), "la femme d'argent".into())));
        assert_eq!(artist_title("Untitled"), None);
    }

    fn insert(conn: &Connection, path: &str, artist: &str, title: &str, ms: i64) -> i64 {
        conn.execute(
            "INSERT INTO tracks (path, title, artist, album_artist, album, duration_ms, format, file_size, file_mtime, added_at)
             VALUES (?1, ?2, ?3, ?3, 'A', ?4, 'FLAC', 1, 0, 0)",
            rusqlite::params![path, title, artist, ms],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    #[test]
    fn matches_by_path_then_name_then_metadata() {
        let conn = db::open_in_memory().unwrap();
        let a = insert(&conn, r"D:\Musik\Air\01 La femme.flac", "Air", "La femme d'argent", 431_000);
        let b = insert(&conn, r"D:\Musik\Moderat\Bad Kingdom.flac", "Moderat", "Bad Kingdom", 238_000);
        let c = insert(&conn, r"D:\Musik\Bonobo\Kerala.flac", "Bonobo", "Kerala", 246_000);
        let entries = vec![
            // Same file, other case and separators.
            M3uEntry { path: "d:/musik/air/01 la femme.flac".into(), info: None, duration_s: None },
            // Moved, same file name.
            M3uEntry { path: r"E:\old\Bad Kingdom.flac".into(), info: None, duration_s: None },
            // Re-encoded: found by #EXTINF.
            M3uEntry { path: r"E:\mp3\kerala.mp3".into(), info: Some("Bonobo - Kerala".into()), duration_s: Some(247) },
            // Duration far off: not the same track.
            M3uEntry { path: r"E:\mp3\x.mp3".into(), info: Some("Bonobo - Kerala".into()), duration_s: Some(400) },
        ];
        let (ids, missing) = match_entries(&conn, &entries).unwrap();
        assert_eq!(ids, vec![a, b, c]);
        assert_eq!(missing, vec!["Bonobo - Kerala".to_string()]);
    }

    #[test]
    fn writes_relative_paths_below_the_playlist() {
        let row = |path: &str, artist: &str| TrackRow { path: path.into(), artist: artist.into(), title: "T".into(), duration_ms: 61_200, ..TrackRow::default() };
        let base = std::env::temp_dir();
        let inside = base.join("Air").join("t.flac");
        let outside = if cfg!(windows) { PathBuf::from(r"Z:\x\t.flac") } else { PathBuf::from("/zzz/t.flac") };
        let text = write_m3u(&[row(&inside.to_string_lossy(), "Air"), row(&outside.to_string_lossy(), "")], &base.join("list.m3u8"));
        let rel = Path::new("Air").join("t.flac");
        assert_eq!(text, format!("#EXTM3U\n#EXTINF:62,Air - T\n{}\n#EXTINF:62,T\n{}\n", rel.display(), outside.display()));
    }

    #[test]
    fn serato_paths_and_volumes() {
        if cfg!(windows) {
            assert_eq!(volume_root(Path::new(r"C:\Users\till\Music\_Serato_")), PathBuf::from(r"C:\"));
            assert_eq!(serato_track_path(Path::new(r"C:\Users\till\Music\a.mp3"), Path::new(r"C:\")).as_deref(), Some("Users/till/Music/a.mp3"));
            assert_eq!(serato_track_path(Path::new(r"D:\Musik\a.mp3"), Path::new(r"C:\")), None);
        } else {
            assert_eq!(volume_root(Path::new("/Volumes/USB/_Serato_")), PathBuf::from("/Volumes/USB"));
            assert_eq!(volume_root(Path::new("/Users/till/Music/_Serato_")), PathBuf::from("/"));
            assert_eq!(serato_track_path(Path::new("/Volumes/USB/Musik/a.mp3"), Path::new("/Volumes/USB")).as_deref(), Some("Musik/a.mp3"));
            assert_eq!(serato_track_path(Path::new("/Users/till/a.mp3"), Path::new("/Volumes/USB")), None);
        }
    }

    #[test]
    fn crate_layout() {
        let bytes = crate_bytes(&["Musik/a.mp3".into()]);
        assert_eq!(&bytes[..4], b"vrsn");
        let len = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
        assert_eq!(len, "1.0/Serato ScratchLive Crate".len() * 2);
        // The track comes last: otrk { ptrk "Musik/a.mp3" }.
        let path = utf16be("Musik/a.mp3");
        let tail = &bytes[bytes.len() - (16 + path.len())..];
        assert_eq!(&tail[..4], b"otrk");
        assert_eq!(&tail[8..12], b"ptrk");
        assert_eq!(&tail[16..], &path[..]);
    }

    #[test]
    fn crate_names() {
        assert_eq!(crate_file_name(&[], "House: 124"), "House_ 124.crate");
        assert_eq!(crate_file_name(&["DJ".into(), "Sets".into()], "Fr 12.12."), "DJ%%Sets%%Fr 12.12.crate");
        assert_eq!(crate_file_name(&[], "  "), "Playlist.crate");
    }
}
