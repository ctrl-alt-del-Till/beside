//! Duplicate tracks: same artist and title (normalised) and nearly the same length.
//! Only copies within the same album count as duplicates; the same song on another edition of
//! the album or on another album is reported apart (the UI hides it unless asked).
//! Nothing is deleted here on its own: files only go to the recycle bin through
//! `duplicates_resolve`, which the UI calls after the user confirmed it.

use super::Library;
use super::search::fold;
use super::views::{TRACK_COLUMNS, TrackRow, track_from_row_at};
use rusqlite::{Connection, params, params_from_iter};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::State;

/// Lengths may differ this much (encoders pad or trim a little).
const MAX_DURATION_DIFF_MS: i64 = 2_000;

/// Words in brackets that mark another version, not the same recording.
const VERSION_WORDS: &[&str] = &[
    "live", "remix", "mix", "edit", "version", "acoustic", "demo", "instrumental", "dub", "rework", "reprise", "unplugged",
    "karaoke", "a cappella", "acapella", "session", "rehearsal", "orchestral", "cover", "vip", "bootleg",
    "revamped", "re recorded", "rerecorded", "redux", "reimagined", "extended",
];

/// Words in album titles that name an edition of the same album ("Deluxe Edition", "2011 Remaster").
const EDITION_WORDS: &[&str] = &[
    "deluxe", "edition", "remaster", "remastered", "expanded", "anniversary", "special", "bonus", "tracks", "reissue",
    "version", "limited", "collector", "collectors", "super", "legacy", "definitive", "cd", "disc", "mono", "stereo",
    "hd", "hi", "res", "digital", "mp3", "flac", "bit", "khz",
];

/// How the tracks of a group relate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DupKind {
    /// The same album twice (e.g. FLAC and MP3 copy): real duplicates.
    SameAlbum,
    /// Another edition of the album (deluxe, remaster, …).
    Edition,
    /// Different albums (studio album and best-of, live album, sampler, …).
    OtherAlbums,
}

/// Album title without edition notes: "Violator (Deluxe Edition)" and "Violator - 2006 Remaster" → "violator".
fn album_base(album: &str) -> String {
    let folded = fold(album);
    let mut out = String::new();
    let mut depth = 0;
    for c in folded.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let head = out.split(" - ").next().unwrap_or("");
    words(head)
        .split(' ')
        .filter(|w| !EDITION_WORDS.contains(w) && !is_year(w) && !is_ordinal(w))
        .collect::<Vec<_>>()
        .join(" ")
}

/// "2011" in "2011 Remaster"; small numbers stay ("Vol. 2" is another album).
fn is_year(w: &str) -> bool {
    w.len() == 4 && w.chars().all(|c| c.is_ascii_digit()) && (w.starts_with("19") || w.starts_with("20"))
}

fn is_ordinal(w: &str) -> bool {
    ["st", "nd", "rd", "th"].iter().any(|s| w.strip_suffix(s).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())))
}

/// Kind of a group from its tracks' (album artist, album).
pub fn classify(albums: &[(&str, &str)]) -> DupKind {
    let key = |s: &str| s.trim().to_lowercase();
    let first = albums[0];
    let artist = super::scanner::album_artist_key(first.0);
    if albums.iter().all(|a| key(a.1) == key(first.1) && super::scanner::album_artist_key(a.0) == artist) {
        return DupKind::SameAlbum;
    }
    let base = album_base(first.1);
    if !base.is_empty() && albums.iter().all(|a| album_base(a.1) == base && super::scanner::album_artist_key(a.0) == artist) {
        return DupKind::Edition;
    }
    DupKind::OtherAlbums
}

/// Comparable title: folded, without bracketed or dashed additions like "(Remastered 2011)" or
/// "- 2009 Remaster", but keeping those that name a different version ("(Live)", "(Radio Edit)").
pub fn title_key(title: &str) -> String {
    let folded = fold(title);
    let mut kept = String::new();
    let mut rest = folded.as_str();
    // Bracketed parts.
    while let Some(open) = rest.find(['(', '[']) {
        kept.push_str(&rest[..open]);
        let close_char = if rest.as_bytes()[open] == b'(' { ')' } else { ']' };
        let Some(len) = rest[open + 1..].find(close_char) else {
            rest = &rest[open + 1..];
            continue;
        };
        let inner = &rest[open + 1..open + 1 + len];
        if is_version(inner) {
            kept.push(' ');
            kept.push_str(inner);
        }
        rest = &rest[open + 2 + len..];
    }
    kept.push_str(rest);
    // " - Remastered 2011" and the like.
    let base = match kept.split_once(" - ") {
        Some((head, tail)) if !is_version(tail) => head.to_string(),
        _ => kept,
    };
    words(&base)
}

fn is_version(s: &str) -> bool {
    let w = format!(" {} ", words(s));
    VERSION_WORDS.iter().any(|v| w.contains(&format!(" {v} ")))
}

/// Comparable artist: folded, main artist only ("A feat. B" → "a"; "A & B" stays).
pub fn artist_key(artist: &str) -> String {
    let f = fold(artist);
    let main = [" feat. ", " feat ", " ft. ", " featuring ", " (feat"]
        .iter()
        .filter_map(|sep| f.find(sep))
        .min()
        .map_or(f.as_str(), |i| &f[..i]);
    words(main.strip_prefix("the ").unwrap_or(main))
}

/// Letters and digits only, single spaces.
fn words(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Ids of tracks that are duplicates of each other, from (id, artist, title, duration).
pub fn find_groups(tracks: &[(i64, String, String, i64)]) -> Vec<Vec<i64>> {
    let mut by_key: HashMap<(String, String), Vec<(i64, i64)>> = HashMap::new();
    for (id, artist, title, ms) in tracks {
        let key = (artist_key(artist), title_key(title));
        if key.0.is_empty() || key.1.is_empty() {
            continue;
        }
        by_key.entry(key).or_default().push((*id, *ms));
    }
    let mut groups: Vec<Vec<i64>> = Vec::new();
    for mut items in by_key.into_values().filter(|v| v.len() > 1) {
        items.sort_by_key(|&(id, ms)| (ms, id));
        // Chain tracks whose lengths are close to the previous one.
        let mut current: Vec<(i64, i64)> = Vec::new();
        for item in items {
            if current.last().is_some_and(|&(_, ms)| item.1 - ms > MAX_DURATION_DIFF_MS) {
                if current.len() > 1 {
                    groups.push(current.iter().map(|x| x.0).collect());
                }
                current.clear();
            }
            current.push(item);
        }
        if current.len() > 1 {
            groups.push(current.iter().map(|x| x.0).collect());
        }
    }
    for g in &mut groups {
        g.sort_unstable();
    }
    groups.sort();
    groups
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DupTrack {
    pub track: TrackRow,
    pub cover: Option<String>,
    pub file_size: i64,
    pub playlists: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DupGroup {
    /// Sorted ids, comma-separated (also what "not a duplicate" stores).
    pub signature: String,
    pub kind: DupKind,
    pub tracks: Vec<DupTrack>,
    /// The suggested version to keep.
    pub keep: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DupAlbum {
    /// Album titles with their artist, as shown ("Album · Artist").
    pub albums: Vec<String>,
    /// Indexes into `DuplicateReport::groups`.
    pub groups: Vec<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateReport {
    pub groups: Vec<DupGroup>,
    /// Albums that are (mostly) in the library twice, e.g. as FLAC and as MP3.
    pub albums: Vec<DupAlbum>,
}

fn is_lossless(format: &str) -> bool {
    matches!(format, "FLAC" | "ALAC" | "WAV" | "DSF" | "DFF")
}

/// Which version to keep: lossless, then bitrate, sample rate and bit depth, then cover and
/// tags, then the one that was played and rated more.
pub fn best(tracks: &[DupTrack]) -> Option<i64> {
    tracks
        .iter()
        .max_by_key(|d| {
            let t = &d.track;
            let tags = [t.year.is_some(), t.genre.is_some(), t.track_no.is_some(), d.cover.is_some()].iter().filter(|x| **x).count();
            (is_lossless(&t.format), t.bitrate.unwrap_or(0), t.sample_rate.unwrap_or(0), t.bit_depth.unwrap_or(0), tags, t.play_count, t.rating, -t.id)
        })
        .map(|d| d.track.id)
}

fn signature(ids: &[i64]) -> String {
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}

fn ignored(conn: &Connection) -> rusqlite::Result<HashSet<String>> {
    conn.prepare("SELECT signature FROM duplicate_ignores")?.query_map([], |r| r.get(0))?.collect()
}

/// Groups without the ones marked "not a duplicate", with their kind.
fn current_groups(conn: &Connection) -> rusqlite::Result<Vec<(Vec<i64>, DupKind)>> {
    let mut albums: HashMap<i64, (String, String)> = HashMap::new();
    let tracks = conn
        .prepare("SELECT id, artist, title, duration_ms, album_artist, album FROM tracks")?
        .query_map([], |r| Ok(((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?), (r.get(4)?, r.get(5)?))))?
        .map(|row| {
            row.map(|(t, album): ((i64, String, String, i64), (String, String))| {
                albums.insert(t.0, album);
                t
            })
        })
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let ignored = ignored(conn)?;
    Ok(find_groups(&tracks)
        .into_iter()
        .filter(|g| !ignored.contains(&signature(g)))
        .map(|g| {
            let of: Vec<(&str, &str)> =
                g.iter().filter_map(|id| albums.get(id)).map(|(a, b)| (a.as_str(), b.as_str())).collect();
            let kind = classify(&of);
            (g, kind)
        })
        .collect())
}

pub fn report(conn: &Connection) -> rusqlite::Result<DuplicateReport> {
    let groups = current_groups(conn)?;
    let cols: String = TRACK_COLUMNS.split(',').map(|c| format!("t.{}", c.trim())).collect::<Vec<_>>().join(", ");
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT NULLIF(a.cover_path, ''), t.file_size, (SELECT COUNT(*) FROM playlist_items i WHERE i.track_id = t.id), {cols}
         FROM tracks t LEFT JOIN albums a ON a.id = t.album_id WHERE t.id = ?1"
    ))?;
    let mut out = Vec::with_capacity(groups.len());
    for (ids, kind) in groups {
        let mut tracks = Vec::with_capacity(ids.len());
        for id in &ids {
            tracks.push(stmt.query_row([id], |r| {
                Ok(DupTrack { cover: r.get(0)?, file_size: r.get(1)?, playlists: r.get(2)?, track: track_from_row_at(r, 3)? })
            })?);
        }
        let keep = best(&tracks).unwrap_or(ids[0]);
        tracks.sort_by_key(|d| (d.track.id != keep, d.track.id));
        out.push(DupGroup { signature: signature(&ids), kind, tracks, keep });
    }
    let albums = album_pairs(&out);
    Ok(DuplicateReport { groups: out, albums })
}

/// Pairs of albums that share at least three duplicate groups.
fn album_pairs(groups: &[DupGroup]) -> Vec<DupAlbum> {
    let mut pairs: HashMap<Vec<i64>, Vec<usize>> = HashMap::new();
    let mut names: HashMap<i64, String> = HashMap::new();
    for (i, g) in groups.iter().enumerate() {
        let mut ids: Vec<i64> = g.tracks.iter().filter_map(|d| d.track.album_id).collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.len() < 2 {
            continue;
        }
        for d in &g.tracks {
            if let Some(id) = d.track.album_id {
                names.entry(id).or_insert_with(|| format!("{} · {}", d.track.album, d.track.album_artist));
            }
        }
        pairs.entry(ids).or_default().push(i);
    }
    let mut out: Vec<DupAlbum> = pairs
        .into_iter()
        .filter(|(_, g)| g.len() >= 3)
        .map(|(ids, groups)| DupAlbum { albums: ids.iter().map(|id| names.get(id).cloned().unwrap_or_default()).collect(), groups })
        .collect();
    out.sort_by(|a, b| a.albums.cmp(&b.albums));
    out
}

pub fn ignore(conn: &Connection, ids: &[i64]) -> rusqlite::Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    conn.execute("INSERT OR IGNORE INTO duplicate_ignores (signature, created_at) VALUES (?1, ?2)", params![signature(ids), now])?;
    Ok(())
}

/// Moves rating, comment, play count, history and playlist entries of `others` over to `keep`.
/// Returns whether rating or comment of `keep` changed (to write them into its file).
pub fn merge_into(conn: &Connection, keep: i64, others: &[i64]) -> rusqlite::Result<(Option<u8>, Option<String>)> {
    let tx = conn.unchecked_transaction()?;
    let marks = vec!["?"; others.len()].join(",");
    let (rating, comment): (u8, Option<String>) =
        tx.query_row("SELECT rating, NULLIF(TRIM(COALESCE(comment, '')), '') FROM tracks WHERE id = ?1", [keep], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let (best_rating, other_comment, plays, last, skips): (u8, Option<String>, i64, Option<i64>, i64) = tx.query_row(
        &format!(
            "SELECT COALESCE(MAX(rating), 0), (SELECT NULLIF(TRIM(COALESCE(comment, '')), '') FROM tracks WHERE id IN ({marks}) AND TRIM(COALESCE(comment, '')) <> '' LIMIT 1),
                    COALESCE(SUM(play_count), 0), MAX(last_played), COALESCE(SUM(skip_count), 0)
             FROM tracks WHERE id IN ({marks})"
        ),
        params_from_iter(others.iter().chain(others.iter())),
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    let new_rating = (rating == 0 && best_rating > 0).then_some(best_rating);
    let new_comment = if comment.is_none() { other_comment } else { None };
    tx.execute(
        "UPDATE tracks SET rating = COALESCE(?2, rating), comment = COALESCE(?3, comment),
                play_count = play_count + ?4, last_played = MAX(COALESCE(last_played, 0), COALESCE(?5, 0)),
                skip_count = skip_count + ?6
         WHERE id = ?1",
        params![keep, new_rating, new_comment, plays, last, skips],
    )?;
    tx.execute("UPDATE tracks SET last_played = NULL WHERE id = ?1 AND last_played = 0", [keep])?;
    // A danceability set by hand belongs to the song, not to the file.
    tx.execute(
        &format!(
            "UPDATE tracks SET danceability_manual = 1,
                    danceability = (SELECT danceability FROM tracks WHERE id IN ({}) AND danceability_manual = 1 LIMIT 1)
             WHERE id = ?1 AND danceability_manual = 0
               AND EXISTS (SELECT 1 FROM tracks WHERE id IN ({0}) AND danceability_manual = 1)",
            (0..others.len()).map(|i| format!("?{}", i + 2)).collect::<Vec<_>>().join(",")
        ),
        params_from_iter(std::iter::once(&keep).chain(others.iter())),
    )?;
    renumbered(&tx, "UPDATE play_history SET track_id = ?1 WHERE track_id", keep, others)?;
    // Playlist entries point to the kept version from now on.
    renumbered(&tx, "UPDATE playlist_items SET track_id = ?1 WHERE track_id", keep, others)?;
    tx.commit()?;
    Ok((new_rating, new_comment))
}

/// Runs `<sql> IN (?2, ?3, …)` with `keep` as ?1.
fn renumbered(conn: &Connection, sql: &str, keep: i64, others: &[i64]) -> rusqlite::Result<usize> {
    let marks: Vec<String> = (0..others.len()).map(|i| format!("?{}", i + 2)).collect();
    let mut p: Vec<i64> = vec![keep];
    p.extend_from_slice(others);
    conn.execute(&format!("{sql} IN ({})", marks.join(",")), params_from_iter(p.iter()))
}

// ---------- Commands ----------

#[tauri::command]
pub async fn duplicates_find(lib: State<'_, Library>) -> Result<DuplicateReport, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    report(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn duplicates_count(lib: State<'_, Library>) -> Result<usize, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    // Only real duplicates (same album) make the sidebar entry appear.
    current_groups(&conn).map(|g| g.iter().filter(|(_, k)| *k == DupKind::SameAlbum).count()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn duplicates_ignore(track_ids: Vec<i64>, lib: State<'_, Library>) -> Result<(), String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    ignore(&conn, &track_ids).map_err(|e| e.to_string())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveResult {
    pub trashed: usize,
    /// Files that could not be moved to the recycle bin; they stay in the library.
    pub failed: Vec<String>,
}

/// The user chose `keep` and confirmed: merge the others into it, then move their files to the
/// recycle bin (never deleted for good). A file that cannot be moved stays, with its track.
#[tauri::command]
pub async fn duplicates_resolve(keep: i64, remove: Vec<i64>, lib: State<'_, Library>) -> Result<ResolveResult, String> {
    let remove: Vec<i64> = remove.into_iter().filter(|&id| id != keep).collect();
    if remove.is_empty() {
        return Ok(ResolveResult { trashed: 0, failed: Vec::new() });
    }
    let paths: Vec<(i64, PathBuf)> = {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn.prepare_cached("SELECT path FROM tracks WHERE id = ?1").map_err(|e| e.to_string())?;
        remove.iter().filter_map(|&id| stmt.query_row([id], |r| r.get::<_, String>(0)).ok().map(|p| (id, PathBuf::from(p)))).collect()
    };
    // Recycle bin first: only what really went there leaves the library.
    let mut trashed = Vec::new();
    let mut failed = Vec::new();
    for (id, path) in paths {
        if crate::navidrome::is_remote(&path.to_string_lossy()) {
            failed.push(format!("{}: Navidrome", path.display()));
            continue;
        }
        match trash::delete(&path) {
            Ok(()) => trashed.push(id),
            Err(e) => failed.push(format!("{}: {e}", path.display())),
        }
    }
    if trashed.is_empty() {
        return Ok(ResolveResult { trashed: 0, failed });
    }
    let (rating, comment) = {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        let changed = merge_into(&conn, keep, &trashed).map_err(|e| e.to_string())?;
        let marks: Vec<String> = (1..=trashed.len()).map(|i| format!("?{i}")).collect();
        conn.execute(&format!("DELETE FROM tracks WHERE id IN ({})", marks.join(",")), params_from_iter(trashed.iter())).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks WHERE album_id IS NOT NULL)", [])
            .map_err(|e| e.to_string())?;
        changed
    };
    if let Some(path) = lib.write_back_path(keep) {
        std::thread::spawn(move || {
            if let Some(stars) = rating
                && let Err(e) = super::tag_writer::write_rating(&path, stars)
            {
                eprintln!("could not write rating to {}: {e}", path.display());
            }
            if let Some(text) = comment
                && let Err(e) = super::tag_writer::write_comment(&path, Some(&text))
            {
                eprintln!("could not write comment to {}: {e}", path.display());
            }
        });
    }
    Ok(ResolveResult { trashed: trashed.len(), failed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn kinds() {
        assert_eq!(classify(&[("Pink Floyd", "The Dark Side of the Moon"), ("PINK FLOYD", "the dark side of the moon")]), DupKind::SameAlbum);
        assert_eq!(classify(&[("Depeche Mode", "Violator"), ("Depeche Mode", "Violator (Deluxe Edition)")]), DupKind::Edition);
        assert_eq!(classify(&[("Depeche Mode", "Violator - 2006 Remaster"), ("Depeche Mode", "Violator [20th Anniversary]")]), DupKind::Edition);
        assert_eq!(classify(&[("Depeche Mode", "Violator"), ("Depeche Mode", "The Singles 86>98")]), DupKind::OtherAlbums);
        assert_eq!(classify(&[("Mass", "Mass II"), ("Mass", "Mass III")]), DupKind::OtherAlbums);
        assert_eq!(classify(&[("X", "Anatomy, Volume 1"), ("X", "Anatomy, Volume 2")]), DupKind::OtherAlbums);
        assert_eq!(classify(&[("VA", "Hits"), ("Various Artists", "Hits")]), DupKind::SameAlbum);
        assert_ne!(title_key("She Wolf (Revamped)"), title_key("She Wolf"));
    }

    #[test]
    fn titles_drop_remaster_notes_but_keep_versions() {
        assert_eq!(title_key("Enjoy the Silence (Remastered 2011)"), "enjoy the silence");
        assert_eq!(title_key("Enjoy the Silence - 2006 Remaster"), "enjoy the silence");
        assert_eq!(title_key("Enjoy The Silence [Deluxe]"), "enjoy the silence");
        assert_eq!(title_key("Enjoy the Silence (Live)"), "enjoy the silence live");
        assert_eq!(title_key("Enjoy the Silence - Hands and Feet Mix"), "enjoy the silence hands and feet mix");
        assert_ne!(title_key("Enjoy the Silence (Radio Edit)"), title_key("Enjoy the Silence"));
        assert_eq!(title_key("Über"), "ueber");
    }

    #[test]
    fn artists_compare_by_main_artist() {
        assert_eq!(artist_key("The Beatles"), artist_key("Beatles"));
        assert_eq!(artist_key("Moderat feat. Someone"), "moderat");
        assert_eq!(artist_key("Röyksopp"), artist_key("Roeyksopp"));
    }

    #[test]
    fn groups_need_close_lengths() {
        let t = |id, title: &str, ms| (id, "Depeche Mode".to_string(), title.to_string(), ms);
        let groups = find_groups(&[
            t(1, "Enjoy the Silence", 372_000),
            t(2, "Enjoy the Silence (Remastered)", 373_500),
            t(3, "Enjoy the Silence", 260_000), // single edit, other length
            t(4, "Enjoy the Silence (Live)", 372_000),
            t(5, "Policy of Truth", 295_000),
        ]);
        assert_eq!(groups, vec![vec![1, 2]]);
    }

    fn dup(id: i64, format: &str, bitrate: u32, plays: u32) -> DupTrack {
        DupTrack {
            track: TrackRow { id, format: format.into(), bitrate: Some(bitrate), play_count: plays, ..TrackRow::default() },
            cover: None,
            file_size: 0,
            playlists: 0,
        }
    }

    #[test]
    fn keeps_lossless_then_bitrate() {
        assert_eq!(best(&[dup(1, "MP3", 320, 50), dup(2, "FLAC", 900, 0)]), Some(2));
        assert_eq!(best(&[dup(1, "MP3", 192, 9), dup(2, "MP3", 320, 0)]), Some(2));
        assert_eq!(best(&[dup(1, "MP3", 320, 1), dup(2, "MP3", 320, 5)]), Some(2));
    }

    fn insert(conn: &Connection, path: &str, ms: i64) -> i64 {
        conn.execute(
            "INSERT INTO tracks (path, title, artist, album_artist, album, duration_ms, format, added_at, file_size, file_mtime)
             VALUES (?1, 'Kerala', 'Bonobo', 'Bonobo', 'Migration', ?2, 'MP3', 0, 1, 0)",
            params![path, ms],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    #[test]
    fn report_ignore_and_merge() {
        let conn = db::open_in_memory().unwrap();
        let a = insert(&conn, "/a.flac", 246_000);
        let b = insert(&conn, "/b.mp3", 245_500);
        conn.execute(
            "UPDATE tracks SET rating = 4, comment = 'tanzbar', play_count = 3, last_played = 500, danceability = 88, danceability_manual = 1 WHERE id = ?1",
            [b],
        )
        .unwrap();
        conn.execute("UPDATE tracks SET danceability = 40, analyzed_dance = 40 WHERE id = ?1", [a]).unwrap();
        conn.execute("UPDATE tracks SET play_count = 2, last_played = 100 WHERE id = ?1", [a]).unwrap();
        conn.execute("INSERT INTO play_history (track_id, played_at) VALUES (?1, 500)", [b]).unwrap();
        conn.execute("INSERT INTO playlists (name, created_at) VALUES ('P', 0)", []).unwrap();
        conn.execute("INSERT INTO playlist_items (playlist_id, track_id, position) VALUES (1, ?1, 0)", [b]).unwrap();

        let r = report(&conn).unwrap();
        assert_eq!(r.groups.len(), 1);
        assert_eq!(r.groups[0].signature, format!("{a},{b}"));
        assert_eq!(r.groups[0].tracks[0].track.id, r.groups[0].keep, "suggestion comes first");

        let (rating, comment) = merge_into(&conn, a, &[b]).unwrap();
        assert_eq!((rating, comment.as_deref()), (Some(4), Some("tanzbar")));
        let dance: (i64, bool) = conn.query_row("SELECT danceability, danceability_manual FROM tracks WHERE id = ?1", [a], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(dance, (88, true), "hand-set danceability moves to the kept version");
        let row: (u8, String, i64, i64) = conn
            .query_row("SELECT rating, comment, play_count, last_played FROM tracks WHERE id = ?1", [a], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap();
        assert_eq!(row, (4, "tanzbar".into(), 5, 500));
        let moved: i64 = conn.query_row("SELECT COUNT(*) FROM playlist_items WHERE track_id = ?1", [a], |r| r.get(0)).unwrap();
        let history: i64 = conn.query_row("SELECT COUNT(*) FROM play_history WHERE track_id = ?1", [a], |r| r.get(0)).unwrap();
        assert_eq!((moved, history), (1, 1));

        ignore(&conn, &[b, a]).unwrap();
        assert!(report(&conn).unwrap().groups.is_empty());
    }
}
