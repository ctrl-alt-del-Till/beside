//! DJ helpers: tracks that mix well with a given one (compatible key on the Camelot wheel and a
//! tempo within ±6 %, half and double time included).

use super::Library;
use super::camelot::{self, Relation};
use super::views::{TRACK_COLUMNS, TrackRow, track_from_row};
use rusqlite::{Connection, OptionalExtension, ToSql};
use serde::Serialize;
use tauri::State;

/// Tempo window in percent.
pub const BPM_PCT: f64 = 6.0;
const LIMIT: usize = 100;

/// A track that mixes with the reference track.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    pub track: TrackRow,
    /// How the keys go together; `None` if the reference track has no readable key.
    pub relation: Option<Relation>,
    /// Tempo factor that fits: 1, 2 (this track runs at half speed) or 0.5 (double speed).
    pub tempo: Option<f64>,
    /// Difference in percent after the tempo factor, e.g. +2.5.
    pub bpm_diff: Option<f64>,
}

/// The tempo factor of `b` that lies closest to `a` and its difference in percent.
fn tempo_fit(a: f64, b: f64) -> Option<(f64, f64)> {
    if !camelot::bpm_fits(a, b, BPM_PCT) {
        return None;
    }
    [1.0, 2.0, 0.5]
        .into_iter()
        .map(|f| (f, (b * f - a) / a * 100.0))
        .min_by(|x, y| x.1.abs().total_cmp(&y.1.abs()))
}

fn rank(r: Option<Relation>) -> u8 {
    match r {
        Some(Relation::Same) => 0,
        Some(Relation::Adjacent) => 1,
        Some(Relation::Relative) => 2,
        None => 3,
    }
}

/// Tracks that mix with `track_id`. With key and BPM both must fit; with only one of them, that
/// one decides. A track with neither has no matches.
pub fn matching(conn: &Connection, track_id: i64) -> rusqlite::Result<Vec<Match>> {
    let source: Option<(Option<String>, Option<f64>)> = conn
        .query_row("SELECT musical_key, bpm FROM tracks WHERE id = ?1", [track_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((key, bpm)) = source else { return Ok(Vec::new()) };
    let key = key.as_deref().and_then(camelot::parse);
    let bpm = bpm.filter(|b| *b > 0.0);
    if key.is_none() && bpm.is_none() {
        return Ok(Vec::new());
    }

    // Narrow down in SQL, decide exactly below.
    let mut cond = vec!["id <> ?".to_string()];
    let mut params: Vec<Box<dyn ToSql>> = vec![Box::new(track_id)];
    if let Some(k) = key {
        cond.push("camelot(musical_key) IN (?, ?, ?, ?)".into());
        params.extend(camelot::compatible(k).iter().map(|c| Box::new(c.code()) as Box<dyn ToSql>));
    }
    if let Some(a) = bpm {
        let (lo, hi) = (a * (1.0 - BPM_PCT / 100.0) - 0.01, a * (1.0 + BPM_PCT / 100.0) + 0.01);
        cond.push("(bpm BETWEEN ? AND ? OR bpm BETWEEN ? AND ? OR bpm BETWEEN ? AND ?)".into());
        for (l, h) in [(lo, hi), (lo / 2.0, hi / 2.0), (lo * 2.0, hi * 2.0)] {
            params.push(Box::new(l));
            params.push(Box::new(h));
        }
    }
    let sql = format!("SELECT {TRACK_COLUMNS} FROM tracks WHERE {}", cond.join(" AND "));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(params.iter().map(|p| p.as_ref())), track_from_row)?;

    let mut out = Vec::new();
    for row in rows {
        let track = row?;
        let relation = match key {
            Some(k) => match track.camelot.as_deref().and_then(camelot::parse).and_then(|c| camelot::relation(k, c)) {
                Some(r) => Some(r),
                None => continue,
            },
            None => None,
        };
        let fit = match bpm {
            Some(a) => match track.bpm.and_then(|b| tempo_fit(a, b)) {
                Some(f) => Some(f),
                None => continue,
            },
            None => None,
        };
        out.push(Match { track, relation, tempo: fit.map(|f| f.0), bpm_diff: fit.map(|f| f.1) });
    }
    out.sort_by(|a, b| {
        rank(a.relation)
            .cmp(&rank(b.relation))
            .then(a.bpm_diff.unwrap_or(0.0).abs().total_cmp(&b.bpm_diff.unwrap_or(0.0).abs()))
            .then_with(|| a.track.artist.cmp(&b.track.artist))
            .then_with(|| a.track.title.cmp(&b.track.title))
    });
    out.truncate(LIMIT);
    Ok(out)
}

#[tauri::command]
pub async fn matching_tracks(track_id: i64, lib: State<'_, Library>) -> Result<Vec<Match>, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    matching(&conn, track_id).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use rusqlite::params;

    fn library(rows: &[(&str, Option<&str>, Option<f64>)]) -> Connection {
        let conn = db::open_in_memory().unwrap();
        for (i, (title, key, bpm)) in rows.iter().enumerate() {
            conn.execute(
                "INSERT INTO tracks (path, title, artist, album_artist, album, format, musical_key, bpm, added_at, file_size, file_mtime)
                 VALUES (?1, ?2, 'X', 'X', '', 'FLAC', ?3, ?4, 0, 0, 0)",
                params![format!("/m/{i}"), title, key, bpm],
            )
            .unwrap();
        }
        conn
    }

    fn titles(m: &[Match]) -> Vec<&str> {
        m.iter().map(|m| m.track.title.as_str()).collect()
    }

    #[test]
    fn key_and_bpm_must_both_fit() {
        let conn = library(&[
            ("ref", Some("Am"), Some(124.0)),
            ("same key", Some("8A"), Some(125.0)),
            ("adjacent", Some("Em"), Some(124.0)),
            ("relative", Some("C"), Some(122.0)),
            ("half time", Some("8A"), Some(62.0)),
            ("too fast", Some("8A"), Some(133.0)),
            ("wrong key", Some("10A"), Some(124.0)),
            ("no key", None, Some(124.0)),
            ("no bpm", Some("8A"), None),
        ]);
        let m = matching(&conn, 1).unwrap();
        // Same key first (closest tempo first), then adjacent, then relative.
        assert_eq!(titles(&m), vec!["half time", "same key", "adjacent", "relative"]);
        assert_eq!(m[0].relation, Some(Relation::Same));
        assert_eq!(m[0].tempo, Some(2.0));
        assert_eq!(m[2].relation, Some(Relation::Adjacent));
        assert_eq!(m[3].relation, Some(Relation::Relative));
        assert!((m[1].bpm_diff.unwrap() - 0.806).abs() < 0.01);
    }

    #[test]
    fn only_key_or_only_bpm() {
        let conn = library(&[
            ("key only", Some("8A"), None),
            ("bpm only", None, Some(120.0)),
            ("a", Some("9A"), Some(200.0)),
            ("b", Some("1B"), Some(240.0)),
        ]);
        assert_eq!(titles(&matching(&conn, 1).unwrap()), vec!["a"]);
        let m = matching(&conn, 2).unwrap();
        assert_eq!(titles(&m), vec!["b"]);
        assert_eq!(m[0].relation, None);
        assert_eq!(m[0].tempo, Some(0.5));
    }

    #[test]
    fn nothing_to_match_by() {
        let conn = library(&[("ref", Some("energy 7"), None), ("x", Some("8A"), Some(120.0))]);
        assert!(matching(&conn, 1).unwrap().is_empty());
        assert!(matching(&conn, 99).unwrap().is_empty());
    }
}
