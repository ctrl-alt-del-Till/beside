//! Brings the Navidrome songs into `tracks`. A song that also exists locally (same artist,
//! title, album, length ±2 s) gets no row of its own: the local track remembers it in
//! `remote_id` and falls back to it when its file cannot be read.

use super::{Config, PREFIX, call, song_id, song_path};
use crate::library::scanner::{AlbumCache, ScanPhase, ScanProgress, ScanSummary};
use crate::library::search::fold;
use crate::library::{compilations, covers, duplicates};
use rayon::prelude::*;
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const PAGE: usize = 500;
const TWIN_TOLERANCE_MS: i64 = 2000;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RemoteSong {
    pub id: String,
    pub album_id: String,
    pub title: String,
    pub artist: String,
    /// Single artist names (OpenSubsonic `artists`), for finding local twins: Navidrome joins
    /// several artists in `artist` ("A • B"), the local tag may name only the first.
    pub artists: Vec<String>,
    pub album_artist: String,
    pub album: String,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub duration_ms: i64,
    pub suffix: String,
    pub format: String,
    pub bitrate: Option<u32>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub bpm: Option<f64>,
    pub comment: Option<String>,
    pub rg_track_gain: Option<f64>,
    pub rg_track_peak: Option<f64>,
    pub rg_album_gain: Option<f64>,
    pub rg_album_peak: Option<f64>,
    pub explicit: bool,
    pub size: i64,
    pub cover_art: Option<String>,
}

/// Format name as BeSide shows it, from the file suffix.
fn format_name(suffix: &str, bit_depth: Option<u8>) -> String {
    match suffix.to_ascii_lowercase().as_str() {
        "m4a" | "mp4" | "m4b" => if bit_depth.unwrap_or(0) > 0 { "ALAC" } else { "AAC" }.to_string(),
        "alac" => "ALAC".into(),
        "aif" | "aiff" => "AIFF".into(),
        s => s.to_ascii_uppercase(),
    }
}

/// Navidrome's stand-ins for missing tags.
fn is_placeholder(s: &str) -> bool {
    matches!(s, "[Unknown Album]" | "[Unknown Artist]" | "[Unknown Genre]")
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty() && !is_placeholder(s)).map(String::from)
}
fn number(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}
fn positive(v: &Value, key: &str) -> Option<u32> {
    number(v, key).filter(|n| *n > 0.0).map(|n| n as u32)
}

/// One song of a `search3` result. None without id or title.
pub fn parse_song(v: &Value) -> Option<RemoteSong> {
    let id = text(v, "id")?;
    let title = text(v, "title")?;
    let artist = text(v, "artist").unwrap_or_default();
    let artists: Vec<String> = v
        .get("artists")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| text(x, "name")).collect())
        .unwrap_or_default();
    // OpenSubsonic (Navidrome): `displayAlbumArtist`, else the first of `albumArtists`.
    let album_artist = text(v, "displayAlbumArtist")
        .or_else(|| v.pointer("/albumArtists/0/name").and_then(Value::as_str).map(String::from))
        .unwrap_or_else(|| artist.clone());
    let suffix = text(v, "suffix").unwrap_or_default();
    let bit_depth = positive(v, "bitDepth").map(|b| b.min(255) as u8);
    let rg = v.get("replayGain");
    let rg_value = |k: &str| rg.and_then(|r| number(r, k));
    Some(RemoteSong {
        album_id: text(v, "albumId").or_else(|| text(v, "parent")).unwrap_or_else(|| "_".into()),
        album: text(v, "album").unwrap_or_default(),
        track_no: positive(v, "track"),
        disc_no: positive(v, "discNumber"),
        year: positive(v, "year"),
        genre: text(v, "genre"),
        duration_ms: number(v, "duration").unwrap_or(0.0).max(0.0) as i64 * 1000,
        format: format_name(&suffix, bit_depth),
        bitrate: positive(v, "bitRate"),
        sample_rate: positive(v, "samplingRate"),
        bit_depth,
        bpm: number(v, "bpm").filter(|b| *b > 0.0),
        comment: text(v, "comment"),
        rg_track_gain: rg_value("trackGain"),
        rg_track_peak: rg_value("trackPeak"),
        rg_album_gain: rg_value("albumGain"),
        rg_album_peak: rg_value("albumPeak"),
        explicit: text(v, "explicitStatus").is_some_and(|s| s.eq_ignore_ascii_case("explicit")),
        size: number(v, "size").unwrap_or(0.0) as i64,
        cover_art: text(v, "coverArt"),
        suffix,
        id,
        title,
        artist,
        artists,
        album_artist,
    })
}

/// All songs of the server, page by page.
pub fn fetch_songs(config: &Config, cancel: &AtomicBool, mut progress: impl FnMut(usize)) -> Result<Vec<RemoteSong>, String> {
    let mut songs = Vec::new();
    let page = PAGE.to_string();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let offset = songs.len().to_string();
        let resp = call(
            config,
            "search3",
            &[("query", ""), ("artistCount", "0"), ("albumCount", "0"), ("songCount", &page), ("songOffset", &offset)],
        )?;
        let list = resp.pointer("/searchResult3/song").and_then(Value::as_array).cloned().unwrap_or_default();
        let n = list.len();
        songs.extend(list.iter().filter_map(parse_song));
        progress(songs.len());
        if n < PAGE {
            return Ok(songs);
        }
    }
}

type TwinKey = (String, String, String);

/// Folded and without spaces and punctuation: "1980 / 2020" and "- 1980/2020" are the same.
fn loose(s: &str) -> String {
    fold(s).chars().filter(|c| c.is_alphanumeric()).collect()
}

fn twin_key(artist: &str, title: &str, album: &str) -> TwinKey {
    (loose(artist), loose(title), loose(album))
}

/// Local tracks by artist/title/album: (id, length).
fn local_index(conn: &Connection) -> rusqlite::Result<HashMap<TwinKey, Vec<(i64, i64)>>> {
    let mut stmt = conn.prepare("SELECT id, artist, title, album, duration_ms FROM tracks WHERE path NOT LIKE 'navidrome:%'")?;
    let mut index: HashMap<TwinKey, Vec<(i64, i64)>> = HashMap::new();
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?)))?;
    for row in rows {
        let (id, artist, title, album, duration) = row?;
        index.entry(twin_key(&artist, &title, &album)).or_default().push((id, duration));
    }
    Ok(index)
}

fn find_twin(index: &HashMap<TwinKey, Vec<(i64, i64)>>, artist: &str, title: &str, album: &str, duration_ms: i64) -> Option<i64> {
    index.get(&twin_key(artist, title, album))?.iter().find(|(_, d)| (d - duration_ms).abs() <= TWIN_TOLERANCE_MS).map(|(id, _)| *id)
}

/// Artist names to try: as shown, each single artist, and the first of "A • B" / "A; B".
fn artist_candidates<'a>(artist: &'a str, artists: &'a [String]) -> Vec<&'a str> {
    let mut out = vec![artist];
    out.extend(artists.iter().map(String::as_str));
    for sep in [" • ", "; ", " / ", ", ", " & ", " feat. ", " ft. "] {
        if let Some((first, _)) = artist.split_once(sep) {
            out.push(first);
        }
    }
    out
}

fn find_twin_any(index: &HashMap<TwinKey, Vec<(i64, i64)>>, artist: &str, artists: &[String], title: &str, album: &str, duration_ms: i64) -> Option<i64> {
    artist_candidates(artist, artists).into_iter().find_map(|a| find_twin(index, a, title, album, duration_ms))
}

/// Navidrome rows that have a local twin by now (a file was added): the local track takes over
/// rating, play count, history and playlist entries, remembers the song and the row goes.
/// Returns how many were merged.
pub fn reconcile(conn: &Connection) -> rusqlite::Result<usize> {
    let remote: Vec<(i64, String, String, String, String, i64)> = {
        let mut stmt = conn.prepare("SELECT id, path, artist, title, album, duration_ms FROM tracks WHERE path LIKE 'navidrome:%'")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    if remote.is_empty() {
        return Ok(0);
    }
    let index = local_index(conn)?;
    let mut merged = 0;
    for (id, path, artist, title, album, duration) in remote {
        let Some(local) = find_twin_any(&index, &artist, &[], &title, &album, duration) else { continue };
        duplicates::merge_into(conn, local, &[id])?;
        conn.execute("UPDATE tracks SET remote_id = ?2 WHERE id = ?1", params![local, song_id(&path)])?;
        conn.execute("DELETE FROM tracks WHERE id = ?1", [id])?;
        merged += 1;
    }
    if merged > 0 {
        conn.execute("DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks WHERE album_id IS NOT NULL)", [])?;
    }
    Ok(merged)
}

/// Writes `songs` into the library (see module docs). Rows of songs that are gone are removed.
pub fn apply(conn: &mut Connection, songs: &[RemoteSong]) -> rusqlite::Result<(ScanSummary, HashMap<i64, String>)> {
    let mut summary = ScanSummary::default();
    let index = local_index(conn)?;
    let existing: HashMap<String, (i64, String)> = {
        let mut stmt = conn.prepare("SELECT id, path FROM tracks WHERE path LIKE 'navidrome:%'")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        rows.filter_map(Result::ok).filter_map(|(id, path)| Some((song_id(&path)?.to_string(), (id, path)))).collect()
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let mut albums = AlbumCache::default();
    // Album id in the library → a cover of that album on the server.
    let mut album_covers: HashMap<i64, String> = HashMap::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut takeovers: Vec<(i64, i64)> = Vec::new();

    let tx = conn.transaction()?;
    tx.execute("UPDATE tracks SET remote_id = NULL WHERE remote_id IS NOT NULL", [])?;
    for s in songs {
        seen.insert(&s.id);
        if let Some(local) = find_twin_any(&index, &s.artist, &s.artists, &s.title, &s.album, s.duration_ms) {
            tx.prepare_cached("UPDATE tracks SET remote_id = ?2 WHERE id = ?1")?.execute(params![local, s.id])?;
            // A row from an earlier sync (matched only now): the local track takes it over.
            if let Some((rid, _)) = existing.get(&s.id) {
                takeovers.push((local, *rid));
            }
            continue;
        }
        let path = song_path(&s.album_id, &s.id, &s.suffix);
        let known = existing.get(&s.id);
        if let Some((id, old)) = known
            && *old != path
        {
            tx.prepare_cached("UPDATE tracks SET path = ?2 WHERE id = ?1")?.execute(params![id, path])?;
        }
        let album_id = albums.id_for(&tx, &s.album_artist, &s.album, s.year)?;
        if let (Some(a), Some(c)) = (album_id, &s.cover_art) {
            album_covers.entry(a).or_insert_with(|| c.clone());
        }
        tx.prepare_cached(
            "INSERT INTO tracks (
                path, title, artist, album_artist, album, album_id, track_no, disc_no, year, genre,
                duration_ms, format, bitrate, sample_rate, bit_depth, bpm, comment,
                rg_track_gain, rg_track_peak, rg_album_gain, rg_album_peak,
                added_at, file_size, file_mtime, explicit
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, 0, ?24)
            ON CONFLICT(path) DO UPDATE SET
                title = excluded.title, artist = excluded.artist, album_artist = excluded.album_artist,
                album = excluded.album, album_id = excluded.album_id, track_no = excluded.track_no,
                disc_no = excluded.disc_no, year = excluded.year, genre = excluded.genre,
                duration_ms = excluded.duration_ms, format = excluded.format, bitrate = excluded.bitrate,
                sample_rate = excluded.sample_rate, bit_depth = excluded.bit_depth,
                bpm = COALESCE(excluded.bpm, tracks.analyzed_bpm), comment = excluded.comment,
                rg_track_gain = excluded.rg_track_gain, rg_track_peak = excluded.rg_track_peak,
                rg_album_gain = excluded.rg_album_gain, rg_album_peak = excluded.rg_album_peak,
                file_size = excluded.file_size, explicit = excluded.explicit",
        )?
        .execute(params![
            path, s.title, s.artist, s.album_artist, s.album, album_id, s.track_no, s.disc_no, s.year, s.genre,
            s.duration_ms, s.format, s.bitrate, s.sample_rate, s.bit_depth, s.bpm, s.comment,
            s.rg_track_gain, s.rg_track_peak, s.rg_album_gain, s.rg_album_peak, now, s.size, s.explicit,
        ])?;
        if known.is_some() { summary.updated += 1 } else { summary.added += 1 }
    }
    {
        let mut del = tx.prepare_cached("DELETE FROM tracks WHERE id = ?1")?;
        for (song, (id, _)) in &existing {
            if !seen.contains(song.as_str()) {
                del.execute([id])?;
                summary.removed += 1;
            }
        }
    }
    compilations::join_split_albums(&tx, &mut albums)?;
    tx.execute("DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks WHERE album_id IS NOT NULL)", [])?;
    tx.commit()?;
    for (local, rid) in takeovers {
        duplicates::merge_into(conn, local, &[rid])?;
        conn.execute("DELETE FROM tracks WHERE id = ?1", [rid])?;
        summary.removed += 1;
    }
    reconcile(conn)?;
    conn.execute("DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks WHERE album_id IS NOT NULL)", [])?;
    Ok((summary, album_covers))
}

/// Fetches covers for Navidrome albums that have none yet. Returns true if cancelled.
fn update_covers(
    conn: &mut Connection,
    config: &Config,
    cover_dir: &Path,
    album_covers: &HashMap<i64, String>,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(&ScanProgress),
) -> rusqlite::Result<bool> {
    let pending: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT a.id FROM albums a WHERE a.cover_path IS NULL
               AND EXISTS (SELECT 1 FROM tracks t WHERE t.album_id = a.id AND t.path LIKE 'navidrome:%')",
        )?;
        let ids = stmt.query_map([], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        ids.into_iter().map(|id| (id, album_covers.get(&id).cloned().unwrap_or_default())).collect()
    };
    let total = pending.len();
    let mut done = 0;
    for chunk in pending.chunks(8) {
        if cancel.load(Ordering::Relaxed) {
            return Ok(true);
        }
        let keys: Vec<(i64, String)> = chunk
            .par_iter()
            .map(|(id, cover)| {
                let key = (!cover.is_empty())
                    .then(|| super::cover(config, cover).ok())
                    .flatten()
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
    Ok(false)
}

/// Full sync with the connected server. Without a server, Navidrome rows are left alone.
pub fn sync(
    conn: &mut Connection,
    config: &Config,
    cover_dir: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(&ScanProgress),
) -> Result<ScanSummary, String> {
    let started = std::time::Instant::now();
    let songs = fetch_songs(config, cancel, |n| progress(&ScanProgress { phase: ScanPhase::Remote, done: n, total: 0 }))?;
    let (mut summary, album_covers) = apply(conn, &songs).map_err(|e| e.to_string())?;
    summary.cancelled = update_covers(conn, config, cover_dir, &album_covers, cancel, &mut progress).map_err(|e| e.to_string())?;
    summary.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(summary)
}

/// Removes all Navidrome rows (after disconnecting); local tracks forget their fallback.
pub fn remove_all(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute("UPDATE tracks SET remote_id = NULL WHERE remote_id IS NOT NULL", [])?;
    let n = conn.execute(&format!("DELETE FROM tracks WHERE path LIKE '{PREFIX}%'"), [])?;
    conn.execute("DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks WHERE album_id IS NOT NULL)", [])?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn song(id: &str, title: &str, duration_s: i64) -> RemoteSong {
        RemoteSong {
            id: id.into(),
            album_id: "al1".into(),
            title: title.into(),
            artist: "Björk".into(),
            album_artist: "Björk".into(),
            album: "Post".into(),
            duration_ms: duration_s * 1000,
            suffix: "flac".into(),
            format: "FLAC".into(),
            ..Default::default()
        }
    }

    fn insert_local(conn: &Connection, path: &str, title: &str, duration_ms: i64) -> i64 {
        conn.execute(
            "INSERT INTO tracks (path, title, artist, album_artist, album, duration_ms, format, added_at, file_size, file_mtime)
             VALUES (?1, ?2, 'Bjoerk', 'Bjoerk', 'Post', ?3, 'FLAC', 0, 1, 1)",
            params![path, title, duration_ms],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn paths(conn: &Connection) -> Vec<String> {
        let mut stmt = conn.prepare("SELECT path FROM tracks ORDER BY path").unwrap();
        stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }

    #[test]
    fn parses_navidrome_song() {
        let v: Value = serde_json::from_str(
            r#"{"id":"s1","parent":"p","title":"Army of Me","album":"Post","artist":"Björk","albumId":"a1",
                "displayAlbumArtist":"Björk","track":1,"discNumber":1,"year":1995,"genre":"Pop","coverArt":"al-a1",
                "size":1234,"suffix":"m4a","duration":234,"bitRate":900,"samplingRate":44100,"bitDepth":16,
                "replayGain":{"trackGain":-6.5,"trackPeak":0.98},"explicitStatus":"explicit","bpm":0}"#,
        )
        .unwrap();
        let s = parse_song(&v).unwrap();
        assert_eq!((s.id.as_str(), s.album_id.as_str(), s.format.as_str()), ("s1", "a1", "ALAC"));
        assert_eq!((s.duration_ms, s.track_no, s.bpm, s.explicit), (234_000, Some(1), None, true));
        assert_eq!(s.rg_track_gain, Some(-6.5));
        assert_eq!(s.cover_art.as_deref(), Some("al-a1"));

        let v: Value = serde_json::from_str(r#"{"id":"s2","title":"Badewanne","album":"[Unknown Album]","artist":"A • B","artists":[{"name":"A"},{"name":"B"}]}"#).unwrap();
        let s = parse_song(&v).unwrap();
        assert_eq!((s.album.as_str(), s.artists.len()), ("", 2));
    }

    #[test]
    fn twins_despite_joined_artists_and_punctuation() {
        let mut conn = db::open_in_memory().unwrap();
        insert_local(&conn, "D:/a.flac", "Army of Me", 234_000);
        conn.execute("UPDATE tracks SET artist = 'Schicksal', album = 'Absolute Body Control - 1980/2020'", []).unwrap();
        let mut s = song("s1", "Army of Me", 234);
        s.artist = "Schicksal • Rudi Huybrechts".into();
        s.album = "Absolute Body Control 1980 / 2020".into();
        let (summary, _) = apply(&mut conn, &[s]).unwrap();
        assert_eq!(summary.added, 0);
        assert_eq!(paths(&conn), vec!["D:/a.flac"]);
    }

    #[test]
    fn local_twins_win_and_fall_back() {
        let mut conn = db::open_in_memory().unwrap();
        let local = insert_local(&conn, "D:/Musik/Post/01.flac", "Army of Me", 234_500);
        let songs = vec![song("s1", "Army of Me", 234), song("s2", "Hyperballad", 321)];
        let (summary, _) = apply(&mut conn, &songs).unwrap();
        assert_eq!(summary.added, 1);
        assert_eq!(paths(&conn), vec!["D:/Musik/Post/01.flac", "navidrome:al1/s2.flac"]);
        let remote: Option<String> = conn.query_row("SELECT remote_id FROM tracks WHERE id = ?1", [local], |r| r.get(0)).unwrap();
        assert_eq!(remote.as_deref(), Some("s1"));

        // Same again: nothing new; a song gone on the server goes here too.
        let (summary, _) = apply(&mut conn, &songs[..1]).unwrap();
        assert_eq!((summary.added, summary.removed), (0, 1));
        assert_eq!(paths(&conn), vec!["D:/Musik/Post/01.flac"]);
    }

    #[test]
    fn local_file_added_later_takes_over_the_remote_row() {
        let mut conn = db::open_in_memory().unwrap();
        apply(&mut conn, &[song("s2", "Hyperballad", 321)]).unwrap();
        conn.execute("UPDATE tracks SET rating = 5, play_count = 3", []).unwrap();
        let local = insert_local(&conn, "D:/Musik/Post/03.flac", "Hyperballad", 321_000);
        assert_eq!(reconcile(&conn).unwrap(), 1);
        let (rating, plays, remote): (u8, i64, String) =
            conn.query_row("SELECT rating, play_count, remote_id FROM tracks WHERE id = ?1", [local], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!((rating, plays, remote.as_str()), (5, 3, "s2"));
        assert_eq!(paths(&conn), vec!["D:/Musik/Post/03.flac"]);
    }
}
