//! AutoMix: when the queue reaches its last track, similar tracks from the library follow.
//! Chosen in Rust over the whole library (a few ms for 50,000 tracks) from what was just played:
//! same genre, nearby years, compatible tempo, shared playlists and what usually follows in the
//! listening history. Recently played and poorly rated tracks stay out; variety is enforced.

use rusqlite::{Connection, params_from_iter};
use std::collections::{HashMap, HashSet};

pub const SETTING: &str = "player.automix";
/// Tracks appended per round.
pub const BATCH: usize = 5;
/// Recently played (seconds) tracks are left out.
const RECENT_S: i64 = 24 * 3600;
const MAX_PER_ARTIST: usize = 2;
const MAX_PER_ALBUM: usize = 1;

#[derive(Debug, Clone)]
struct Feat {
    id: i64,
    artist: String,
    album_id: Option<i64>,
    genre: String,
    year: Option<i64>,
    bpm: Option<f64>,
    rating: i64,
    plays: i64,
    skips: i64,
}

fn norm(s: &str) -> String {
    super::search::fold(s.trim())
}

/// Tempo fits: within 6 %, half or double tempo included.
fn bpm_fits(a: f64, b: f64) -> bool {
    [b, b * 2.0, b / 2.0].iter().any(|&x| (a - x).abs() <= a * 0.06)
}

/// Often skipped tracks come up less: up to 3 points off, by the share of skips among all the
/// times the track was skipped or played (one skip among ten plays costs little).
fn skip_penalty(skips: i64, plays: i64) -> f64 {
    3.0 * skips as f64 / (skips + plays + 2) as f64
}

/// Small deterministic generator, so results vary between rounds without a crate.
struct Jitter(u64);
impl Jitter {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn load(conn: &Connection, where_sql: &str, ids: &[i64]) -> rusqlite::Result<Vec<Feat>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id, COALESCE(NULLIF(artist, ''), album_artist), album_id, COALESCE(genre, ''), year, bpm, rating, play_count, skip_count
         FROM tracks WHERE {where_sql}"
    ))?;
    let rows = stmt.query_map(params_from_iter(ids.iter()), |r| {
        Ok(Feat {
            id: r.get(0)?,
            artist: norm(&r.get::<_, String>(1)?),
            album_id: r.get(2)?,
            genre: norm(&r.get::<_, String>(3)?),
            year: r.get(4)?,
            bpm: r.get::<_, Option<f64>>(5)?.filter(|b| *b > 0.0),
            rating: r.get(6)?,
            plays: r.get(7)?,
            skips: r.get(8)?,
        })
    })?;
    rows.collect()
}

fn placeholders(n: usize) -> String {
    vec!["?"; n].join(",")
}

/// Up to `count` track ids to follow `seeds` (most recent last), none of `exclude`.
pub fn pick(conn: &Connection, seeds: &[i64], exclude: &HashSet<i64>, now: i64, count: usize, salt: u64) -> rusqlite::Result<Vec<i64>> {
    let seeds: Vec<i64> = seeds.iter().copied().filter(|&id| id > 0).collect();
    if seeds.is_empty() {
        return Ok(Vec::new());
    }
    let seed_feats = load(conn, &format!("id IN ({})", placeholders(seeds.len())), &seeds)?;
    let genres: HashSet<&str> = seed_feats.iter().map(|f| f.genre.as_str()).filter(|g| !g.is_empty()).collect();
    let artists: HashSet<&str> = seed_feats.iter().map(|f| f.artist.as_str()).collect();
    let years: Vec<i64> = seed_feats.iter().filter_map(|f| f.year).collect();
    let bpms: Vec<f64> = seed_feats.iter().filter_map(|f| f.bpm).collect();
    let seed_albums: HashSet<i64> = seed_feats.iter().filter_map(|f| f.album_id).collect();

    // What followed the seeds within 30 minutes in the listening history.
    let mut follows: HashMap<i64, i64> = HashMap::new();
    {
        let mut stmt = conn.prepare(&format!(
            "SELECT h2.track_id, COUNT(*) FROM play_history h1
             JOIN play_history h2 ON h2.played_at > h1.played_at AND h2.played_at <= h1.played_at + 1800
             WHERE h1.track_id IN ({}) GROUP BY h2.track_id",
            placeholders(seeds.len())
        ))?;
        for row in stmt.query_map(params_from_iter(seeds.iter()), |r| Ok((r.get(0)?, r.get(1)?)))? {
            let (id, n) = row?;
            follows.insert(id, n);
        }
    }
    // Tracks sharing a (normal) playlist with a seed.
    let shared: HashSet<i64> = conn
        .prepare(&format!(
            "SELECT DISTINCT i2.track_id FROM playlist_items i1 JOIN playlist_items i2 ON i2.playlist_id = i1.playlist_id
             WHERE i1.track_id IN ({})",
            placeholders(seeds.len())
        ))?
        .query_map(params_from_iter(seeds.iter()), |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;

    let candidates = load(
        conn,
        "(last_played IS NULL OR last_played < ?) AND (rating = 0 OR rating >= 3) AND duration_ms >= 60000",
        &[now - RECENT_S],
    )?;
    let mut jitter = Jitter(salt | 1);
    let mut scored: Vec<(f64, &Feat)> = candidates
        .iter()
        .filter(|c| !exclude.contains(&c.id) && !seeds.contains(&c.id))
        .map(|c| {
            let mut s = 0.0;
            if !c.genre.is_empty() && genres.contains(c.genre.as_str()) {
                s += 3.0;
            }
            if artists.contains(c.artist.as_str()) {
                s += 1.5;
            }
            if c.year.is_some_and(|y| years.iter().any(|&sy| (sy - y).abs() <= 5)) {
                s += 1.0;
            }
            if c.bpm.is_some_and(|b| bpms.iter().any(|&sb| bpm_fits(sb, b))) {
                s += 1.0;
            }
            s += (*follows.get(&c.id).unwrap_or(&0)).min(3) as f64;
            if shared.contains(&c.id) {
                s += 1.5;
            }
            if c.rating >= 4 {
                s += 0.5;
            }
            s -= skip_penalty(c.skips, c.plays);
            // Not just more of the album that was playing.
            if c.album_id.is_some_and(|a| seed_albums.contains(&a)) {
                s -= 2.0;
            }
            (s + jitter.next() * 1.5, c)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut per_artist: HashMap<&str, usize> = HashMap::new();
    let mut per_album: HashMap<i64, usize> = HashMap::new();
    // The artist just playing does not come again right away.
    let last_artist = seed_feats.iter().find(|f| Some(&f.id) == seeds.last()).map(|f| f.artist.as_str());
    let mut out = Vec::with_capacity(count);
    for (_, c) in scored {
        if out.len() >= count {
            break;
        }
        if out.is_empty() && Some(c.artist.as_str()) == last_artist {
            continue;
        }
        let a = per_artist.entry(c.artist.as_str()).or_default();
        if *a >= MAX_PER_ARTIST {
            continue;
        }
        if let Some(album) = c.album_id {
            let n = per_album.entry(album).or_default();
            if *n >= MAX_PER_ALBUM {
                continue;
            }
            *n += 1;
        }
        *per_artist.get_mut(c.artist.as_str()).expect("entry") += 1;
        out.push(c.id);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use rusqlite::params;

    #[allow(clippy::too_many_arguments)]
    fn add(conn: &Connection, id: i64, artist: &str, album: i64, genre: &str, year: i64, rating: i64, last_played: Option<i64>) {
        conn.execute(
            "INSERT OR IGNORE INTO albums (id, artist, title, artist_key, title_key) VALUES (?1, 'a', ?2, 'a', ?2)",
            params![album, format!("album{album}")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks (id, path, title, artist, album_artist, album, album_id, genre, year, rating, last_played, duration_ms, format, added_at, file_size, file_mtime)
             VALUES (?1, ?2, ?2, ?3, ?3, 'x', ?4, ?5, ?6, ?7, ?8, 200000, 'MP3', 0, 0, 0)",
            params![id, format!("t{id}"), artist, album, genre, year, rating, last_played],
        )
        .unwrap();
    }

    fn library() -> Connection {
        let conn = db::open_in_memory().unwrap();
        add(&conn, 1, "Seed", 1, "EBM", 1990, 0, None);
        for i in 0..6 {
            add(&conn, 10 + i, "Same Artist", 10 + i, "EBM", 1991, 0, None); // one artist, many albums
        }
        for i in 0..6 {
            add(&conn, 20 + i, &format!("Other {i}"), 20 + i, "EBM", 1989, 0, None);
        }
        add(&conn, 30, "Pop", 30, "Pop", 2020, 0, None);
        add(&conn, 31, "Bad", 31, "EBM", 1990, 2, None); // rated 2 stars
        add(&conn, 32, "Recent", 32, "EBM", 1990, 0, Some(1_000_000 - 60)); // played a minute ago
        add(&conn, 33, "Seed", 1, "EBM", 1990, 0, None); // same album as the seed
        conn
    }

    #[test]
    fn picks_similar_with_variety_and_exclusions() {
        let conn = library();
        let picked = pick(&conn, &[1], &HashSet::from([20]), 1_000_000, 5, 42).unwrap();
        assert_eq!(picked.len(), 5);
        assert!(!picked.contains(&20), "excluded (already queued)");
        assert!(!picked.contains(&30), "other genre ranks below five matching tracks");
        assert!(!picked.contains(&31) && !picked.contains(&32), "poorly rated / recently played");
        assert!(!picked.contains(&1), "not the seed itself");
        assert!(picked.iter().filter(|id| (10..16).contains(*id)).count() <= MAX_PER_ARTIST);
    }

    #[test]
    fn history_and_playlists_beat_genre_only_matches() {
        let conn = db::open_in_memory().unwrap();
        add(&conn, 1, "Seed", 1, "EBM", 1990, 0, None);
        add(&conn, 30, "Pop", 30, "Pop", 2020, 5, None);
        for i in 0..8 {
            add(&conn, 40 + i, &format!("Other {i}"), 40 + i, "EBM", 2015, 0, None); // genre only: 3 + jitter ≤ 4.5
        }
        // Pop followed the seed three times and shares a playlist with it: 3 + 1.5 + 0.5 ≥ 5.
        for at in [100, 5000, 9000] {
            conn.execute("INSERT INTO play_history (track_id, played_at) VALUES (1, ?1), (30, ?2)", params![at, at + 300]).unwrap();
        }
        let pl = crate::library::playlists::create(&conn, "P", None).unwrap();
        crate::library::playlists::add(&conn, pl, &[1, 30], false).unwrap();
        for salt in 1..20 {
            let picked = pick(&conn, &[1], &HashSet::new(), 1_000_000, 1, salt).unwrap();
            assert_eq!(picked, vec![30], "salt {salt}");
        }
    }

    #[test]
    fn often_skipped_tracks_come_up_less() {
        let conn = db::open_in_memory().unwrap();
        add(&conn, 1, "Seed", 1, "EBM", 1990, 0, None);
        add(&conn, 50, "Skipped", 50, "EBM", 1990, 0, None);
        add(&conn, 51, "Kept", 51, "EBM", 1990, 0, None);
        conn.execute("UPDATE tracks SET skip_count = 6 WHERE id = 50", []).unwrap();
        // Without the skips both score the same apart from jitter (≤ 1.5); six skips cost 2.25.
        for salt in 1..20 {
            assert_eq!(pick(&conn, &[1], &HashSet::new(), 1_000_000, 1, salt).unwrap(), vec![51], "salt {salt}");
        }
        assert!(skip_penalty(1, 10) < 0.3);
        assert_eq!(skip_penalty(0, 0), 0.0);
    }

    #[test]
    fn no_seeds_no_picks_and_tempo() {
        let conn = library();
        assert!(pick(&conn, &[-3], &HashSet::new(), 0, 5, 1).unwrap().is_empty());
        assert!(bpm_fits(128.0, 125.0));
        assert!(bpm_fits(128.0, 64.0));
        assert!(!bpm_fits(128.0, 110.0));
    }
}
