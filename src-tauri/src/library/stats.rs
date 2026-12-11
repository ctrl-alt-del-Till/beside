//! Listening statistics from `play_history` (every counted play) and library figures from `tracks`.
//! Listening time is the sum of the durations of counted plays: a play counts once half the track
//! (or 4 minutes) was heard, so this is an estimate, not a stopwatch.

use super::Library;
use super::views::{TRACK_COLUMNS, TrackRow, track_from_row_at};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::State;

const LOSSLESS: &str = "('FLAC', 'ALAC', 'WAV', 'DSF', 'DFF')";

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Period {
    /// The last `days` days up to now.
    Days { days: i64 },
    /// A calendar year in local time.
    Year { year: i32 },
    All,
}

/// Bucket size of the timeline.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Bucket {
    Day,
    Month,
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub plays: i64,
    pub listen_ms: i64,
    pub tracks: i64,
    pub artists: i64,
    pub albums: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopArtist {
    pub name: String,
    pub plays: i64,
    pub listen_ms: i64,
    pub cover: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopAlbum {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
    pub plays: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopTrack {
    pub track: TrackRow,
    pub plays: i64,
    pub cover: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    /// "2026-12-10" (day) or "2026-12" (month), local time.
    pub key: String,
    pub listen_ms: i64,
    pub plays: i64,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GenreShare {
    pub genre: String,
    pub plays: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningStats {
    /// Unix seconds, `to` exclusive.
    pub from: i64,
    pub to: i64,
    pub totals: Totals,
    /// The period before, as long as this one (none for "all").
    pub previous: Option<Totals>,
    pub top_artists: Vec<TopArtist>,
    pub top_albums: Vec<TopAlbum>,
    pub top_tracks: Vec<TopTrack>,
    pub bucket: Bucket,
    pub timeline: Vec<Point>,
    /// `[weekday 0 = Sunday][hour]` → plays, local time.
    pub heatmap: Vec<Vec<i64>>,
    pub genres: Vec<GenreShare>,
    /// First recorded play (the history starts there).
    pub history_since: Option<i64>,
    /// Years with plays, newest first (for the yearly review).
    pub years: Vec<i32>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStats {
    pub tracks: i64,
    pub albums: i64,
    pub artists: i64,
    pub size_bytes: i64,
    pub duration_ms: i64,
    pub lossless: i64,
    pub never_played: i64,
    /// Sum of all play counts (includes plays from before the history started).
    pub total_plays: i64,
    /// Tracks with 0–5 stars.
    pub ratings: [i64; 6],
    /// Tracks added per month, the last 12 months, oldest first ("2026-12").
    pub added: Vec<Point>,
    pub formats: Vec<GenreShare>,
}

/// `[from, to)` in unix seconds for a period; `All` starts at the first play.
pub fn range(conn: &Connection, period: Period, now: i64) -> rusqlite::Result<(i64, i64)> {
    Ok(match period {
        Period::Days { days } => (now - days.max(1) * 86_400, now + 1),
        Period::Year { year } => {
            let bound = |y: i32| -> rusqlite::Result<i64> {
                conn.query_row("SELECT CAST(strftime('%s', ?1, 'utc') AS INTEGER)", [format!("{y:04}-01-01 00:00:00")], |r| r.get(0))
            };
            (bound(year)?, bound(year + 1)?)
        }
        Period::All => (0, now + 1),
    })
}

fn previous_range(period: Period, from: i64, to: i64) -> Option<(i64, i64)> {
    match period {
        Period::Days { .. } => Some((from - (to - 1 - from), from)),
        // Not exactly the previous calendar year with DST, but the caller re-queries by year.
        Period::Year { .. } | Period::All => None,
    }
}

const FROM_PLAYS: &str = "FROM play_history h JOIN tracks t ON t.id = h.track_id WHERE h.played_at >= ?1 AND h.played_at < ?2";

pub fn totals(conn: &Connection, from: i64, to: i64) -> rusqlite::Result<Totals> {
    conn.query_row(
        &format!(
            "SELECT COUNT(*), COALESCE(SUM(t.duration_ms), 0), COUNT(DISTINCT h.track_id),
                    COUNT(DISTINCT LOWER(TRIM(t.artist))), COUNT(DISTINCT t.album_id) {FROM_PLAYS}"
        ),
        params![from, to],
        |r| Ok(Totals { plays: r.get(0)?, listen_ms: r.get(1)?, tracks: r.get(2)?, artists: r.get(3)?, albums: r.get(4)? }),
    )
}

pub fn listening(conn: &Connection, period: Period, now: i64) -> rusqlite::Result<ListeningStats> {
    let (from, to) = range(conn, period, now)?;
    let totals_now = totals(conn, from, to)?;
    let previous = match period {
        Period::Year { year } => {
            let (pf, pt) = range(conn, Period::Year { year: year - 1 }, now)?;
            Some(totals(conn, pf, pt)?)
        }
        _ => previous_range(period, from, to).map(|(pf, pt)| totals(conn, pf, pt)).transpose()?,
    };

    let top_artists = conn
        .prepare(
            "SELECT TRIM(t.artist), COUNT(*) AS n, SUM(t.duration_ms), MAX(NULLIF(a.cover_path, ''))
             FROM play_history h JOIN tracks t ON t.id = h.track_id LEFT JOIN albums a ON a.id = t.album_id
             WHERE h.played_at >= ?1 AND h.played_at < ?2 AND TRIM(t.artist) <> ''
             GROUP BY LOWER(TRIM(t.artist)) ORDER BY n DESC, 1 LIMIT 10",
        )?
        .query_map(params![from, to], |r| Ok(TopArtist { name: r.get(0)?, plays: r.get(1)?, listen_ms: r.get(2)?, cover: r.get(3)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let top_albums = conn
        .prepare(
            "SELECT a.id, a.title, a.artist, NULLIF(a.cover_path, ''), COUNT(*) AS n
             FROM play_history h JOIN tracks t ON t.id = h.track_id JOIN albums a ON a.id = t.album_id
             WHERE h.played_at >= ?1 AND h.played_at < ?2
             GROUP BY a.id ORDER BY n DESC, a.title LIMIT 12",
        )?
        .query_map(params![from, to], |r| Ok(TopAlbum { id: r.get(0)?, title: r.get(1)?, artist: r.get(2)?, cover: r.get(3)?, plays: r.get(4)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let cols: String = TRACK_COLUMNS.split(',').map(|c| format!("t.{}", c.trim())).collect::<Vec<_>>().join(", ");
    let top_tracks = conn
        .prepare(&format!(
            "SELECT COUNT(*) AS n, NULLIF(a.cover_path, ''), {cols}
             FROM play_history h JOIN tracks t ON t.id = h.track_id LEFT JOIN albums a ON a.id = t.album_id
             WHERE h.played_at >= ?1 AND h.played_at < ?2
             GROUP BY t.id ORDER BY n DESC, t.title LIMIT 50"
        ))?
        .query_map(params![from, to], |r| Ok(TopTrack { plays: r.get(0)?, cover: r.get(1)?, track: track_from_row_at(r, 2)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let bucket = match period {
        Period::Days { days } if days <= 92 => Bucket::Day,
        _ => Bucket::Month,
    };
    let fmt = if bucket == Bucket::Day { "%Y-%m-%d" } else { "%Y-%m" };
    let timeline = conn
        .prepare(&format!(
            "SELECT strftime('{fmt}', h.played_at, 'unixepoch', 'localtime') AS k, SUM(t.duration_ms), COUNT(*)
             {FROM_PLAYS} GROUP BY k ORDER BY k"
        ))?
        .query_map(params![from, to], |r| Ok(Point { key: r.get(0)?, listen_ms: r.get(1)?, plays: r.get(2)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut heatmap = vec![vec![0i64; 24]; 7];
    let mut stmt = conn.prepare(
        "SELECT CAST(strftime('%w', played_at, 'unixepoch', 'localtime') AS INTEGER),
                CAST(strftime('%H', played_at, 'unixepoch', 'localtime') AS INTEGER), COUNT(*)
         FROM play_history WHERE played_at >= ?1 AND played_at < ?2 GROUP BY 1, 2",
    )?;
    for row in stmt.query_map(params![from, to], |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, i64>(1)? as usize, r.get::<_, i64>(2)?)))? {
        let (d, h, n) = row?;
        if d < 7 && h < 24 {
            heatmap[d][h] = n;
        }
    }

    let genres = conn
        .prepare(&format!(
            "SELECT MIN(TRIM(t.genre)), COUNT(*) AS n {FROM_PLAYS} AND TRIM(COALESCE(t.genre, '')) <> ''
             GROUP BY LOWER(TRIM(t.genre)) ORDER BY n DESC LIMIT 10"
        ))?
        .query_map(params![from, to], |r| Ok(GenreShare { genre: r.get(0)?, plays: r.get(1)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let history_since: Option<i64> = conn.query_row("SELECT MIN(played_at) FROM play_history", [], |r| r.get(0))?;
    let years = conn
        .prepare("SELECT DISTINCT CAST(strftime('%Y', played_at, 'unixepoch', 'localtime') AS INTEGER) AS y FROM play_history ORDER BY y DESC")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<i32>>>()?;

    let from = if period == Period::All { history_since.unwrap_or(now) } else { from };
    Ok(ListeningStats { from, to, totals: totals_now, previous, top_artists, top_albums, top_tracks, bucket, timeline, heatmap, genres, history_since, years })
}

pub fn library(conn: &Connection, now: i64) -> rusqlite::Result<LibraryStats> {
    let mut s = conn.query_row(
        &format!(
            "SELECT COUNT(*), COALESCE(SUM(file_size), 0), COALESCE(SUM(duration_ms), 0),
                    COALESCE(SUM(format IN {LOSSLESS}), 0), COALESCE(SUM(play_count = 0), 0), COALESCE(SUM(play_count), 0),
                    COUNT(DISTINCT album_id), COUNT(DISTINCT LOWER(TRIM(artist)))
             FROM tracks"
        ),
        [],
        |r| {
            Ok(LibraryStats {
                tracks: r.get(0)?,
                size_bytes: r.get(1)?,
                duration_ms: r.get(2)?,
                lossless: r.get(3)?,
                never_played: r.get(4)?,
                total_plays: r.get(5)?,
                albums: r.get(6)?,
                artists: r.get(7)?,
                ..Default::default()
            })
        },
    )?;
    let mut stmt = conn.prepare("SELECT rating, COUNT(*) FROM tracks GROUP BY rating")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?.max(0) as usize, r.get::<_, i64>(1)?)))? {
        let (stars, n) = row?;
        if stars <= 5 {
            s.ratings[stars] = n;
        }
    }
    s.added = conn
        .prepare(
            "SELECT strftime('%Y-%m', added_at, 'unixepoch', 'localtime') AS k, 0, COUNT(*) FROM tracks
             WHERE added_at >= ?1 GROUP BY k ORDER BY k",
        )?
        .query_map([now - 366 * 86_400], |r| Ok(Point { key: r.get(0)?, listen_ms: r.get(1)?, plays: r.get(2)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    s.formats = conn
        .prepare("SELECT format, COUNT(*) AS n FROM tracks GROUP BY format ORDER BY n DESC")?
        .query_map([], |r| Ok(GenreShare { genre: r.get(0)?, plays: r.get(1)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(s)
}

/// Often played once, not for a year: worth hearing again.
pub fn rediscover(conn: &Connection, now: i64) -> rusqlite::Result<Vec<TrackRow>> {
    conn.prepare(&format!(
        "SELECT {TRACK_COLUMNS} FROM tracks WHERE play_count >= 3 AND last_played IS NOT NULL AND last_played < ?1
         ORDER BY play_count DESC, last_played LIMIT 20"
    ))?
    .query_map([now - 365 * 86_400], |r| track_from_row_at(r, 0))?
    .collect()
}

// ---------- Commands ----------

#[tauri::command]
pub fn stats_listening(period: Period, lib: State<'_, Library>) -> Result<ListeningStats, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    listening(&conn, period, now()).map_err(|e| e.to_string())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOverview {
    pub library: LibraryStats,
    pub rediscover: Vec<TrackRow>,
}

#[tauri::command]
pub fn stats_library(lib: State<'_, Library>) -> Result<LibraryOverview, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    let n = now();
    Ok(LibraryOverview { library: library(&conn, n).map_err(|e| e.to_string())?, rediscover: rediscover(&conn, n).map_err(|e| e.to_string())? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    const DAY: i64 = 86_400;
    const NOW: i64 = 1_800_000_000;

    fn track(conn: &Connection, artist: &str, title: &str, genre: &str, ms: i64, format: &str) -> i64 {
        conn.execute(
            "INSERT INTO tracks (path, title, artist, album_artist, album, genre, duration_ms, format, added_at, file_size, file_mtime)
             VALUES (?1, ?2, ?3, ?3, 'A', ?4, ?5, ?6, ?7, 1000, 0)",
            params![format!("/{artist}/{title}"), title, artist, genre, ms, format, NOW - 10 * DAY],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn play(conn: &Connection, id: i64, at: i64) {
        conn.execute("INSERT INTO play_history (track_id, played_at) VALUES (?1, ?2)", params![id, at]).unwrap();
        conn.execute("UPDATE tracks SET play_count = play_count + 1, last_played = MAX(COALESCE(last_played, 0), ?2) WHERE id = ?1", params![id, at]).unwrap();
    }

    #[test]
    fn totals_tops_and_previous_period() {
        let conn = db::open_in_memory().unwrap();
        let a = track(&conn, "Air", "La femme", "Electronic", 240_000, "FLAC");
        let b = track(&conn, "air ", "Kelly", "electronic", 180_000, "MP3");
        let c = track(&conn, "Moderat", "Bad Kingdom", "", 300_000, "FLAC");
        for d in 1..=3 {
            play(&conn, a, NOW - d * DAY);
        }
        play(&conn, b, NOW - 2 * DAY);
        play(&conn, c, NOW - 10 * DAY); // previous 7 days
        let s = listening(&conn, Period::Days { days: 7 }, NOW).unwrap();
        assert_eq!(s.totals, Totals { plays: 4, listen_ms: 3 * 240_000 + 180_000, tracks: 2, artists: 1, albums: 0 });
        assert_eq!(s.previous.as_ref().map(|p| p.plays), Some(1));
        assert_eq!(s.top_artists.len(), 1, "artist names are grouped ignoring case and spaces");
        assert_eq!(s.top_artists[0].plays, 4);
        assert_eq!(s.top_tracks[0].track.id, a);
        assert_eq!(s.top_tracks[0].plays, 3);
        assert_eq!(s.genres, vec![GenreShare { genre: "Electronic".into(), plays: 4 }]);
        assert_eq!(s.bucket, Bucket::Day);
        assert_eq!(s.timeline.iter().map(|p| p.plays).sum::<i64>(), 4);
        assert_eq!(s.heatmap.iter().flatten().sum::<i64>(), 4);
        assert_eq!(s.history_since, Some(NOW - 10 * DAY));

        let all = listening(&conn, Period::All, NOW).unwrap();
        assert_eq!(all.totals.plays, 5);
        assert!(all.previous.is_none());
        assert_eq!(all.from, NOW - 10 * DAY);
    }

    #[test]
    fn year_range_is_a_calendar_year() {
        let conn = db::open_in_memory().unwrap();
        let (from, to) = range(&conn, Period::Year { year: 2026 }, NOW).unwrap();
        let span = to - from;
        // 365 days, ± one hour if the local time zone has DST.
        assert!((span - 365 * DAY).abs() <= 3600, "{span}");
    }

    #[test]
    fn library_figures_and_rediscover() {
        let conn = db::open_in_memory().unwrap();
        let a = track(&conn, "Air", "La femme", "", 240_000, "FLAC");
        let _b = track(&conn, "Bonobo", "Kerala", "", 200_000, "MP3");
        conn.execute("UPDATE tracks SET rating = 5 WHERE id = ?1", [a]).unwrap();
        for i in 0..4 {
            play(&conn, a, NOW - 400 * DAY - i);
        }
        let s = library(&conn, NOW).unwrap();
        assert_eq!((s.tracks, s.lossless, s.never_played, s.total_plays, s.size_bytes), (2, 1, 1, 4, 2000));
        assert_eq!(s.ratings, [1, 0, 0, 0, 0, 1]);
        assert_eq!(s.added.iter().map(|p| p.plays).sum::<i64>(), 2);
        let r = rediscover(&conn, NOW).unwrap();
        assert_eq!(r.iter().map(|t| t.id).collect::<Vec<_>>(), vec![a]);
    }
}
