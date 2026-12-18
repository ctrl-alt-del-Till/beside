//! Library Doctor: finds tag problems and proposes fixes. Finding only reads the database; a fix
//! is written only after the user picked it in a comparison (old → new per file), one finding at
//! a time, through the safety net (`safety::Batch`: backup, audio check, undo).
//!
//! Checks: albums split by differing album artists/spelling/years in one folder, compilations
//! without "Various Artists", missing or duplicate track numbers (proposed from the file names),
//! broken umlauts (UTF-8 read as Latin-1, "Ã¤" → "ä"), albums without a cover.

use super::Library;
use super::tag_writer::{CoverChange, TagChanges, write_tags};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, State};

#[derive(Debug, Clone)]
struct Row {
    id: i64,
    path: String,
    title: String,
    artist: String,
    album_artist: String,
    album: String,
    album_id: Option<i64>,
    track_no: Option<i64>,
    disc_no: Option<i64>,
    year: Option<i64>,
    genre: String,
    comment: String,
    has_cover: bool,
}

/// One field change: what the file has now and what is proposed.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FieldFix {
    /// Field key as in `TagChanges` ("albumArtist", "trackNo" …).
    pub field: String,
    pub old: String,
    pub new: String,
    /// Fills an empty field (preselected in the dialog); changing a value never is.
    pub fills_empty: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackFix {
    pub track_id: i64,
    pub file: String,
    pub fixes: Vec<FieldFix>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    /// Stable id ("kind:key"), also used to ignore it.
    pub id: String,
    /// splitAlbum, compilation, years, trackNumbers, mojibake, noCover
    pub kind: String,
    /// Album (or file) the finding is about, for the list.
    pub title: String,
    pub subtitle: String,
    pub album_id: Option<i64>,
    /// Values shown in the explanation (e.g. the differing album artists).
    pub details: Vec<String>,
    /// Proposed changes; empty for findings fixed elsewhere (cover search).
    pub tracks: Vec<TrackFix>,
    /// All track ids involved (e.g. for the cover search).
    pub track_ids: Vec<i64>,
    /// Where it is on disk: the file for one track, else the folder the tracks share.
    pub path: String,
}

/// The file of a single track, else the deepest folder all tracks are in.
fn location(rows: &[&Row]) -> String {
    match rows {
        [] => String::new(),
        [one] => one.path.clone(),
        _ => {
            let mut common: Vec<std::path::Component> = Path::new(&rows[0].path).parent().map(|p| p.components().collect()).unwrap_or_default();
            for r in &rows[1..] {
                let other: Vec<std::path::Component> = Path::new(&r.path).parent().map(|p| p.components().collect()).unwrap_or_default();
                let same = common.iter().zip(&other).take_while(|(a, b)| a == b).count();
                common.truncate(same);
            }
            common.iter().collect::<PathBuf>().to_string_lossy().into_owned()
        }
    }
}

fn load(conn: &Connection) -> rusqlite::Result<Vec<Row>> {
    let mut stmt = conn.prepare(
        "SELECT t.id, t.path, t.title, t.artist, t.album_artist, COALESCE(t.album, ''), t.album_id, t.track_no, t.disc_no, t.year,
                COALESCE(t.genre, ''), COALESCE(t.comment, ''), COALESCE(a.cover_path, '') <> ''
         FROM tracks t LEFT JOIN albums a ON a.id = t.album_id
         WHERE t.path NOT LIKE 'navidrome:%'",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Row {
            id: r.get(0)?,
            path: r.get(1)?,
            title: r.get(2)?,
            artist: r.get(3)?,
            album_artist: r.get(4)?,
            album: r.get(5)?,
            album_id: r.get(6)?,
            track_no: r.get(7)?,
            disc_no: r.get(8)?,
            year: r.get(9)?,
            genre: r.get(10)?,
            comment: r.get(11)?,
            has_cover: r.get(12)?,
        })
    })?;
    rows.collect()
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string())
}

fn folder(path: &str) -> String {
    Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Most common value (ties: the first seen).
fn majority<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for v in values {
        match counts.iter_mut().find(|(x, _)| *x == v) {
            Some(c) => c.1 += 1,
            None => counts.push((v, 1)),
        }
    }
    counts.iter().max_by(|a, b| a.1.cmp(&b.1).then(std::cmp::Ordering::Greater)).map(|c| c.0)
}

// ---------- mojibake ----------

/// Windows-1252 bytes 0x80–0x9F as Unicode (the rest of Latin-1 maps 1:1).
const CP1252: [(char, u8); 27] = [
    ('€', 0x80), ('‚', 0x82), ('ƒ', 0x83), ('„', 0x84), ('…', 0x85), ('†', 0x86), ('‡', 0x87), ('ˆ', 0x88), ('‰', 0x89),
    ('Š', 0x8A), ('‹', 0x8B), ('Œ', 0x8C), ('Ž', 0x8E), ('‘', 0x91), ('’', 0x92), ('“', 0x93), ('”', 0x94), ('•', 0x95),
    ('–', 0x96), ('—', 0x97), ('˜', 0x98), ('™', 0x99), ('š', 0x9A), ('›', 0x9B), ('œ', 0x9C), ('ž', 0x9E), ('Ÿ', 0x9F),
];

/// Undoes UTF-8 that was read as Latin-1/Windows-1252 ("BjÃ¶rk" → "Björk"). None if the text
/// is fine: then it does not turn into valid UTF-8 with fewer characters.
pub fn fix_mojibake(s: &str) -> Option<String> {
    if s.is_ascii() {
        return None;
    }
    let mut bytes = Vec::with_capacity(s.len());
    for c in s.chars() {
        let b = match c as u32 {
            0..=0x7F | 0xA0..=0xFF => c as u32 as u8,
            _ => CP1252.iter().find(|(x, _)| *x == c)?.1,
        };
        bytes.push(b);
    }
    let fixed = String::from_utf8(bytes).ok()?;
    (fixed != s && !fixed.is_ascii() && fixed.chars().count() < s.chars().count()).then_some(fixed)
}

// ---------- track numbers ----------

/// Track number (and disc) from a file name: "03 - X", "03. X", "1-03 X", "103 X" is not taken.
pub fn number_from_name(file: &str) -> Option<(Option<i64>, i64)> {
    let stem = Path::new(file).file_stem()?.to_string_lossy().into_owned();
    let digits = |s: &str| s.chars().take_while(char::is_ascii_digit).collect::<String>();
    let first = digits(&stem);
    if first.is_empty() || first.len() > 2 {
        return None;
    }
    let rest = &stem[first.len()..];
    // "1-03" / "1.03": disc and track.
    if let Some(after) = rest.strip_prefix('-').or_else(|| rest.strip_prefix('.')) {
        let second = digits(after);
        if (2..=3).contains(&second.len()) && after[second.len()..].starts_with([' ', '-', '.', '_']) {
            return Some((first.parse().ok(), second.parse().ok()?));
        }
    }
    if !rest.is_empty() && !rest.starts_with([' ', '-', '.', '_', ')']) {
        return None;
    }
    let n: i64 = first.parse().ok()?;
    (n > 0).then_some((None, n))
}

/// Disc number from a folder name ("CD2", "Disc 2", "Disk 02").
pub fn disc_from_folder(path: &str) -> Option<i64> {
    let name = Path::new(path).parent()?.file_name()?.to_string_lossy().to_lowercase();
    let rest = ["cd", "disc", "disk"].iter().find_map(|p| name.strip_prefix(p))?;
    let digits: String = rest.trim_start_matches([' ', '-', '_', '.']).chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|&n: &i64| (1..=50).contains(&n))
}

// ---------- checks ----------

fn finding(kind: &str, key: &str, title: &str, subtitle: &str, album_id: Option<i64>, rows: &[&Row]) -> Finding {
    Finding {
        id: format!("{kind}:{key}"),
        kind: kind.into(),
        title: title.into(),
        subtitle: subtitle.into(),
        album_id,
        details: Vec::new(),
        tracks: Vec::new(),
        track_ids: rows.iter().map(|r| r.id).collect(),
        path: location(rows),
    }
}

fn add_fix(tracks: &mut Vec<TrackFix>, row: &Row, field: &str, old: &str, new: &str) {
    if old == new {
        return;
    }
    let fix = FieldFix { field: field.into(), old: old.into(), new: new.into(), fills_empty: old.trim().is_empty() };
    match tracks.iter_mut().find(|t| t.track_id == row.id) {
        Some(t) => t.fixes.push(fix),
        None => tracks.push(TrackFix { track_id: row.id, file: file_name(&row.path), fixes: vec![fix] }),
    }
}

/// Tracks of one album in one folder (folder + album title, ignoring case/umlaut spelling).
fn folder_albums(rows: &[Row]) -> BTreeMap<(String, String), Vec<&Row>> {
    let mut groups: BTreeMap<(String, String), Vec<&Row>> = BTreeMap::new();
    for r in rows.iter().filter(|r| !r.album.trim().is_empty()) {
        groups.entry((folder(&r.path), super::search::fold(r.album.trim()))).or_default().push(r);
    }
    groups
}

fn check_split_albums(rows: &[Row], out: &mut Vec<Finding>) {
    for ((dir, key), group) in folder_albums(rows) {
        if group.len() < 2 {
            continue;
        }
        let album_artists: HashSet<&str> = group.iter().map(|r| r.album_artist.trim()).collect();
        let artists: HashSet<&str> = group.iter().map(|r| r.artist.trim()).collect();
        let spellings: HashSet<&str> = group.iter().map(|r| r.album.trim()).collect();
        let album = majority(group.iter().map(|r| r.album.trim())).unwrap_or_default();
        let fkey = format!("{dir}|{key}");

        // Many artists and each track is its own album artist: an unmarked compilation.
        let own = group.iter().filter(|r| r.album_artist.trim() == r.artist.trim()).count();
        let is_compilation = artists.len() >= 3 && album_artists.len() >= 3 && own * 2 > group.len();
        if is_compilation {
            let mut f = finding("compilation", &fkey, album, "", group[0].album_id, &group);
            f.details = vec![artists.len().to_string()];
            for r in &group {
                add_fix(&mut f.tracks, r, "albumArtist", r.album_artist.trim(), super::compilations::VARIOUS_ARTISTS);
            }
            out.push(f);
        } else if album_artists.len() > 1 || spellings.len() > 1 {
            let target_artist = majority(group.iter().map(|r| r.album_artist.trim()).filter(|a| !a.is_empty()))
                .or_else(|| majority(group.iter().map(|r| r.artist.trim())))
                .unwrap_or_default();
            let mut f = finding("splitAlbum", &fkey, album, target_artist, group[0].album_id, &group);
            let mut details: Vec<&str> = album_artists.iter().copied().chain(spellings.iter().copied()).collect();
            details.sort_unstable();
            details.dedup();
            f.details = details.into_iter().map(|d| if d.is_empty() { "–".into() } else { d.to_string() }).collect();
            for r in &group {
                add_fix(&mut f.tracks, r, "albumArtist", r.album_artist.trim(), target_artist);
                add_fix(&mut f.tracks, r, "album", r.album.trim(), album);
            }
            if !f.tracks.is_empty() {
                out.push(f);
            }
        }

        // Years within one album should agree.
        let years: HashSet<Option<i64>> = group.iter().map(|r| r.year).collect();
        if years.len() > 1 {
            let texts: Vec<String> = group.iter().map(|r| r.year.map(|y| y.to_string()).unwrap_or_default()).collect();
            let target = majority(texts.iter().map(String::as_str).filter(|y| !y.is_empty())).unwrap_or_default().to_string();
            let artist = majority(group.iter().map(|r| r.album_artist.trim())).unwrap_or_default();
            let mut f = finding("years", &fkey, album, artist, group[0].album_id, &group);
            let mut d: Vec<String> = years.iter().map(|y| y.map(|y| y.to_string()).unwrap_or_else(|| "–".into())).collect();
            d.sort();
            f.details = d;
            for (r, old) in group.iter().zip(&texts) {
                add_fix(&mut f.tracks, r, "year", old, &target);
            }
            if !f.tracks.is_empty() {
                out.push(f);
            }
        }
    }
}

/// Folder that holds one copy of an album: the parent, or above it for "CD2"-style disc folders.
fn album_folder(path: &str) -> String {
    let dir = Path::new(path).parent();
    let dir = if disc_from_folder(path).is_some() { dir.and_then(Path::parent) } else { dir };
    dir.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

fn check_track_numbers(rows: &[Row], out: &mut Vec<Finding>) {
    // Per album and folder: two copies of one album (e.g. FLAC and MP3 folder) share every number
    // without either of them being wrong.
    let mut by_album: BTreeMap<(i64, String), Vec<&Row>> = BTreeMap::new();
    for r in rows {
        if let Some(a) = r.album_id {
            by_album.entry((a, album_folder(&r.path))).or_default().push(r);
        }
    }
    let mut copies: HashMap<i64, usize> = HashMap::new();
    for (a, _) in by_album.keys() {
        *copies.entry(*a).or_default() += 1;
    }
    for ((album_id, dir), group) in by_album {
        if group.len() < 2 {
            continue;
        }
        let missing = group.iter().filter(|r| r.track_no.is_none()).count();
        let mut seen: HashMap<(i64, i64), usize> = HashMap::new();
        for r in &group {
            if let Some(n) = r.track_no {
                *seen.entry((r.disc_no.unwrap_or(1), n)).or_default() += 1;
            }
        }
        let duplicates = seen.values().filter(|&&c| c > 1).count();
        if missing == 0 && duplicates == 0 {
            continue;
        }
        // Proposals from the file names, only if they give every track its own number.
        let parsed: Vec<Option<(Option<i64>, i64)>> = group.iter().map(|r| number_from_name(&file_name(&r.path))).collect();
        let discs: Vec<Option<i64>> = group.iter().zip(&parsed).map(|(r, p)| p.and_then(|p| p.0).or_else(|| disc_from_folder(&r.path)).or(r.disc_no)).collect();
        let keys: Vec<Option<(i64, i64)>> = parsed.iter().zip(&discs).map(|(p, d)| p.map(|p| (d.unwrap_or(1), p.1))).collect();
        let unique = keys.iter().all(Option::is_some) && keys.iter().collect::<HashSet<_>>().len() == keys.len();
        let album = group[0].album.trim();
        // The key stays the album id when there is only one copy, so earlier "no problem" marks hold.
        let key = if copies[&album_id] > 1 { format!("{album_id}|{dir}") } else { album_id.to_string() };
        let mut f = finding("trackNumbers", &key, album, &group[0].album_artist, Some(album_id), &group);
        f.details = vec![missing.to_string(), duplicates.to_string()];
        if unique {
            let multi_disc = discs.iter().flatten().collect::<HashSet<_>>().len() > 1;
            for ((r, key), disc) in group.iter().zip(&keys).zip(&discs) {
                let (_, n) = key.expect("unique");
                add_fix(&mut f.tracks, r, "trackNo", &r.track_no.map(|n| n.to_string()).unwrap_or_default(), &n.to_string());
                if multi_disc && let Some(d) = disc {
                    add_fix(&mut f.tracks, r, "discNo", &r.disc_no.map(|n| n.to_string()).unwrap_or_default(), &d.to_string());
                }
            }
        }
        out.push(f);
    }
}

fn check_mojibake(rows: &[Row], out: &mut Vec<Finding>) {
    // One finding per album (or per file without album).
    let mut groups: BTreeMap<String, (Vec<&Row>, Vec<TrackFix>)> = BTreeMap::new();
    for r in rows {
        let fields = [
            ("title", &r.title),
            ("artist", &r.artist),
            ("albumArtist", &r.album_artist),
            ("album", &r.album),
            ("genre", &r.genre),
            ("comment", &r.comment),
        ];
        let fixes: Vec<(&str, String, String)> = fields.iter().filter_map(|(k, v)| fix_mojibake(v).map(|n| (*k, v.to_string(), n))).collect();
        if fixes.is_empty() {
            continue;
        }
        let key = r.album_id.map(|a| a.to_string()).unwrap_or_else(|| r.path.clone());
        let entry = groups.entry(key).or_default();
        entry.0.push(r);
        for (k, old, new) in fixes {
            add_fix(&mut entry.1, r, k, &old, &new);
        }
    }
    for (key, (group, tracks)) in groups {
        let title = fix_mojibake(&group[0].album).unwrap_or_else(|| group[0].album.clone());
        let title = if title.is_empty() { file_name(&group[0].path) } else { title };
        let artist = fix_mojibake(&group[0].album_artist).unwrap_or_else(|| group[0].album_artist.clone());
        let mut f = finding("mojibake", &key, &title, &artist, group[0].album_id, &group);
        f.tracks = tracks;
        out.push(f);
    }
}

fn check_covers(rows: &[Row], out: &mut Vec<Finding>) {
    let mut by_album: BTreeMap<i64, Vec<&Row>> = BTreeMap::new();
    for r in rows.iter().filter(|r| !r.has_cover) {
        if let Some(a) = r.album_id {
            by_album.entry(a).or_default().push(r);
        }
    }
    for (album_id, group) in by_album {
        out.push(finding("noCover", &album_id.to_string(), group[0].album.trim(), &group[0].album_artist, Some(album_id), &group));
    }
}

/// All findings that are not ignored, most important kinds first.
pub fn examine(conn: &Connection) -> rusqlite::Result<Vec<Finding>> {
    let rows = load(conn)?;
    let ignored: HashSet<String> = conn.prepare("SELECT finding FROM doctor_ignores")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    check_mojibake(&rows, &mut out);
    check_split_albums(&rows, &mut out);
    check_track_numbers(&rows, &mut out);
    check_covers(&rows, &mut out);
    out.retain(|f| !ignored.contains(&f.id));
    Ok(out)
}

// ---------- commands ----------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorReport {
    pub findings: Vec<Finding>,
    pub ignored: i64,
}

#[tauri::command]
pub async fn doctor_examine(lib: State<'_, Library>) -> Result<DoctorReport, String> {
    let db = lib.db_path_for_threads();
    tauri::async_runtime::spawn_blocking(move || {
        let c = crate::db::open(&db).map_err(|e| e.to_string())?;
        let findings = examine(&c).map_err(|e| e.to_string())?;
        let ignored = c.query_row("SELECT COUNT(*) FROM doctor_ignores", [], |r| r.get(0)).map_err(|e| e.to_string())?;
        Ok(DoctorReport { findings, ignored })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Number of findings (the sidebar shows the doctor only when there are some).
#[tauri::command]
pub async fn doctor_count(lib: State<'_, Library>) -> Result<usize, String> {
    doctor_examine(lib).await.map(|r| r.findings.iter().filter(|f| f.kind != "noCover").count())
}

#[tauri::command]
pub fn doctor_ignore(finding: String, lib: State<'_, Library>) -> Result<(), String> {
    lib.with_conn(|c| {
        c.execute("INSERT OR IGNORE INTO doctor_ignores (finding, created_at) VALUES (?1, strftime('%s','now'))", [finding]).map(|_| ())
    })
}

#[tauri::command]
pub fn doctor_unignore_all(lib: State<'_, Library>) -> Result<(), String> {
    lib.with_conn(|c| c.execute("DELETE FROM doctor_ignores", []).map(|_| ()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyItem {
    pub track_id: i64,
    pub changes: TagChanges,
}

/// Writes the chosen fixes of one finding, through the safety net (undo in the write history).
#[tauri::command]
pub async fn doctor_apply(label: String, items: Vec<ApplyItem>, app: AppHandle, lib: State<'_, Library>) -> Result<super::edit::EditResult, String> {
    let items: Vec<ApplyItem> = items.into_iter().filter(|i| !i.changes.is_empty()).collect();
    let paths: HashMap<i64, PathBuf> = lib.with_conn(|c| {
        let mut stmt = c.prepare_cached("SELECT path FROM tracks WHERE id = ?1")?;
        let mut m = HashMap::new();
        for i in &items {
            if let Ok(p) = stmt.query_row(params![i.track_id], |r| r.get::<_, String>(0)) {
                m.insert(i.track_id, PathBuf::from(p));
            }
        }
        Ok(m)
    })?;
    super::safety::run(&app, "doctor", &label, move |w| {
        for item in &items {
            let Some(path) = paths.get(&item.track_id) else { continue };
            let summary = item.changes.summary(&CoverChange::Keep);
            w.write(Some(item.track_id), path, &summary, |p| write_tags(p, &item.changes, &CoverChange::Keep));
        }
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mojibake_is_repaired_but_good_text_left_alone() {
        assert_eq!(fix_mojibake("BjÃ¶rk").as_deref(), Some("Björk"));
        assert_eq!(fix_mojibake("Die Ã„rzte").as_deref(), Some("Die Ärzte"));
        assert_eq!(fix_mojibake("Donâ€™t Stop").as_deref(), Some("Don’t Stop"));
        assert_eq!(fix_mojibake("StraÃŸe").as_deref(), Some("Straße"));
        assert_eq!(fix_mojibake("Björk"), None);
        assert_eq!(fix_mojibake("Café"), None);
        assert_eq!(fix_mojibake("plain"), None);
        assert_eq!(fix_mojibake("Sigur Rós – Ágætis byrjun"), None);
    }

    #[test]
    fn numbers_from_file_names() {
        assert_eq!(number_from_name("03 - Song.flac"), Some((None, 3)));
        assert_eq!(number_from_name("03. Song.mp3"), Some((None, 3)));
        assert_eq!(number_from_name("1-03 Song.flac"), Some((Some(1), 3)));
        assert_eq!(number_from_name("2.11 Song.flac"), Some((Some(2), 11)));
        assert_eq!(number_from_name("7_Song.mp3"), Some((None, 7)));
        assert_eq!(number_from_name("1999 - Song.mp3"), None);
        assert_eq!(number_from_name("2Pac - Song.mp3"), None);
        assert_eq!(number_from_name("Song.mp3"), None);
        assert_eq!(disc_from_folder("/m/Album/CD2/01.flac"), Some(2));
        assert_eq!(disc_from_folder("/m/Album/Disc 02/01.flac"), Some(2));
        assert_eq!(disc_from_folder("/m/Album/01.flac"), None);
    }

    #[allow(clippy::too_many_arguments)]
    fn row(id: i64, path: &str, artist: &str, album_artist: &str, album: &str, album_id: i64, track: Option<i64>, year: Option<i64>) -> Row {
        Row {
            id,
            path: path.into(),
            title: format!("T{id}"),
            artist: artist.into(),
            album_artist: album_artist.into(),
            album: album.into(),
            album_id: Some(album_id),
            track_no: track,
            disc_no: None,
            year,
            genre: String::new(),
            comment: String::new(),
            has_cover: true,
        }
    }

    #[test]
    fn split_album_and_years() {
        let rows = vec![
            row(1, "/m/A/01 a.flac", "X", "X", "Album", 1, Some(1), Some(1990)),
            row(2, "/m/A/02 b.flac", "X", "X", "Album", 1, Some(2), Some(1990)),
            row(3, "/m/A/03 c.flac", "X", "X feat. Y", "album", 2, Some(3), Some(1991)),
        ];
        let mut out = Vec::new();
        check_split_albums(&rows, &mut out);
        let split = out.iter().find(|f| f.kind == "splitAlbum").unwrap();
        assert_eq!(split.tracks.len(), 1);
        assert_eq!(split.tracks[0].fixes, vec![
            FieldFix { field: "albumArtist".into(), old: "X feat. Y".into(), new: "X".into(), fills_empty: false },
            FieldFix { field: "album".into(), old: "album".into(), new: "Album".into(), fills_empty: false },
        ]);
        let years = out.iter().find(|f| f.kind == "years").unwrap();
        assert_eq!(years.tracks[0].fixes[0].new, "1990");
    }

    #[test]
    fn unmarked_compilation() {
        let rows = vec![
            row(1, "/m/S/01.flac", "A", "A", "Hits", 1, Some(1), None),
            row(2, "/m/S/02.flac", "B", "B", "Hits", 2, Some(2), None),
            row(3, "/m/S/03.flac", "C", "C", "Hits", 3, Some(3), None),
        ];
        let mut out = Vec::new();
        check_split_albums(&rows, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].kind, "compilation");
        assert!(out[0].tracks.iter().all(|t| t.fixes[0].new == "Various Artists"));
    }

    #[test]
    fn track_numbers_from_names_only_when_unique() {
        let rows = vec![
            row(1, "/m/A/01 - a.flac", "X", "X", "A", 1, None, None),
            row(2, "/m/A/02 - b.flac", "X", "X", "A", 1, Some(2), None),
            row(3, "/m/A/03 - c.flac", "X", "X", "A", 1, Some(2), None),
        ];
        let mut out = Vec::new();
        check_track_numbers(&rows, &mut out);
        assert_eq!(out.len(), 1);
        let fixes: Vec<(i64, String, bool)> = out[0].tracks.iter().map(|t| (t.track_id, t.fixes[0].new.clone(), t.fixes[0].fills_empty)).collect();
        assert_eq!(fixes, vec![(1, "1".into(), true), (3, "3".into(), false)]);

        // Names without numbers: the finding stays, without a proposal.
        let rows = vec![row(1, "/m/A/a.flac", "X", "X", "A", 1, None, None), row(2, "/m/A/b.flac", "X", "X", "A", 1, None, None)];
        let mut out = Vec::new();
        check_track_numbers(&rows, &mut out);
        assert!(out[0].tracks.is_empty());
    }

    #[test]
    fn track_numbers_two_copies_of_one_album_are_fine() {
        let rows = vec![
            row(1, "/m/A/01 - a.flac", "X", "X", "A", 1, Some(1), None),
            row(2, "/m/A/02 - b.flac", "X", "X", "A", 1, Some(2), None),
            row(3, "/m/A (MP3)/01 - a.mp3", "X", "X", "A", 1, Some(1), None),
            row(4, "/m/A (MP3)/02 - b.mp3", "X", "X", "A", 1, Some(2), None),
        ];
        let mut out = Vec::new();
        check_track_numbers(&rows, &mut out);
        assert!(out.is_empty());

        // Disc folders belong to one copy: the same number on CD1 and CD2 without disc tags is found.
        let rows = vec![
            row(1, "/m/A/CD1/01 - a.flac", "X", "X", "A", 1, Some(1), None),
            row(2, "/m/A/CD2/01 - b.flac", "X", "X", "A", 1, Some(1), None),
        ];
        let mut out = Vec::new();
        check_track_numbers(&rows, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "trackNumbers:1");
    }

    #[test]
    fn examine_skips_ignored() {
        let conn = crate::db::open_in_memory().unwrap();
        conn.execute("INSERT INTO albums (id, artist, title, artist_key, title_key) VALUES (1, 'X', 'A', 'x', 'a')", []).unwrap();
        for (i, name) in ["a.flac", "b.flac"].iter().enumerate() {
            conn.execute(
                "INSERT INTO tracks (path, title, artist, album_artist, album, album_id, format, added_at, file_size, file_mtime)
                 VALUES (?1, 'BjÃ¶rk', 'X', 'X', 'A', 1, 'FLAC', 0, 0, 0)",
                params![format!("/m/A/{i}{name}")],
            )
            .unwrap();
        }
        let all = examine(&conn).unwrap();
        let kinds: Vec<&str> = all.iter().map(|f| f.kind.as_str()).collect();
        assert_eq!(kinds, vec!["mojibake", "trackNumbers", "noCover"]);
        conn.execute("INSERT INTO doctor_ignores (finding, created_at) VALUES (?1, 0)", [&all[0].id]).unwrap();
        assert_eq!(examine(&conn).unwrap().len(), 2);
    }

    #[test]
    fn location_is_file_or_shared_folder() {
        let a = row(1, "/m/A/CD1/01.flac", "X", "X", "A", 1, None, None);
        let b = row(2, "/m/A/CD2/01.flac", "X", "X", "A", 1, None, None);
        assert_eq!(location(&[&a]), "/m/A/CD1/01.flac");
        assert_eq!(PathBuf::from(location(&[&a, &b])), PathBuf::from("/m/A"));
    }
}
