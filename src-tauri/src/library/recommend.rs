//! "You might also like": albums from the library that fit an album or an artist (computed
//! locally), and similar artists from ListenBrainz (also ones not in the library).
//!
//! Local score per candidate album, all parts 0..1 and weighted:
//! genres (3) and comment tokens such as "EBM;" (2) as IDF-weighted overlap, so values that
//! almost every album has count little; shared playlists (1.5); played close together (2);
//! similar years (1) and BPM (0.5). Years and BPM alone never make a recommendation.

use super::{AlbumSummary, Library};
use crate::errors::{err, err0};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

const MAX_LOCAL: usize = 12;
const MAX_DISCOVER: usize = 16;
/// Plays this close together count as "listened together".
const TOGETHER_S: i64 = 30 * 60;
const SIMILAR_MAX_AGE_S: i64 = 14 * 86400;
const LB_SIMILAR: &str = "https://labs.api.listenbrainz.org/similar-artists/json";
const LB_ALGORITHM: &str = "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30";

// ---------- Features and scoring (pure, tested) ----------

#[derive(Debug, Clone, Default)]
pub struct Features {
    pub artist_key: String,
    pub genres: HashSet<String>,
    pub tokens: HashSet<String>,
    pub year: Option<f64>,
    pub bpm: Option<f64>,
}

impl Features {
    fn merge(&mut self, other: &Features) {
        self.genres.extend(other.genres.iter().cloned());
        self.tokens.extend(other.tokens.iter().cloned());
        self.year = avg(self.year, other.year);
        self.bpm = avg(self.bpm, other.bpm);
    }
}

fn avg(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some((x + y) / 2.0),
        (x, None) => x,
        (None, y) => y,
    }
}

/// Comment tokens: "DJ; DJ-EBM; SW;" → {"dj", "dj-ebm", "sw"}. Long free text is not split.
pub fn comment_tokens(comment: &str) -> Vec<String> {
    if !comment.contains(';') {
        return Vec::new();
    }
    comment
        .split(';')
        .map(|t| super::search::fold(t.trim()))
        .filter(|t| !t.is_empty() && t.chars().count() <= 30)
        .collect()
}

/// How rare each value is: ln(N / df). Values on (nearly) every album weigh ~0.
pub fn idf<'a>(sets: impl Iterator<Item = &'a HashSet<String>>) -> HashMap<String, f64> {
    let mut df: HashMap<String, f64> = HashMap::new();
    let mut n = 0.0;
    for s in sets {
        n += 1.0;
        for v in s {
            *df.entry(v.clone()).or_default() += 1.0;
        }
    }
    df.into_iter().map(|(k, d)| (k, (n / d).ln().max(0.0))).collect()
}

/// IDF-weighted Jaccard overlap, plus the most telling shared value.
fn overlap(a: &HashSet<String>, b: &HashSet<String>, w: &HashMap<String, f64>) -> (f64, Option<String>) {
    let weight = |v: &String| w.get(v).copied().unwrap_or(0.0);
    let union: f64 = a.union(b).map(weight).sum();
    if union <= 0.0 {
        return (0.0, None);
    }
    let shared: Vec<&String> = a.intersection(b).collect();
    let best = shared.iter().max_by(|x, y| weight(x).total_cmp(&weight(y))).filter(|v| weight(v) > 0.0).map(|v| (*v).clone());
    (shared.into_iter().map(weight).sum::<f64>() / union, best)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum Reason {
    Genre(String),
    Style(String),
    Playlists(u32),
    Together(u32),
}

pub struct Signals {
    pub playlists: u32,
    pub together: u32,
}

/// Score of a candidate album for the target, `None` if it does not fit.
pub fn score(target: &Features, cand: &Features, sig: &Signals, genre_w: &HashMap<String, f64>, token_w: &HashMap<String, f64>) -> Option<(f64, Reason)> {
    let (g, g_best) = overlap(&target.genres, &cand.genres, genre_w);
    let (k, k_best) = overlap(&target.tokens, &cand.tokens, token_w);
    let pl = sig.playlists.min(3) as f64 / 3.0;
    let tg = sig.together.min(5) as f64 / 5.0;
    let year = match (target.year, cand.year) {
        (Some(a), Some(b)) if (a - b).abs() <= 2.0 => 1.0,
        (Some(a), Some(b)) if (a - b).abs() <= 5.0 => 0.5,
        _ => 0.0,
    };
    let bpm = match (target.bpm, cand.bpm) {
        (Some(a), Some(b)) if (a - b).abs() <= 6.0 => 1.0,
        _ => 0.0,
    };
    let parts = [(3.0 * g, 0), (2.0 * k, 1), (1.5 * pl, 2), (2.0 * tg, 3)];
    let core: f64 = parts.iter().map(|p| p.0).sum();
    if core < 0.6 {
        return None;
    }
    let total = core + year + 0.5 * bpm;
    let reason = match parts.iter().max_by(|a, b| a.0.total_cmp(&b.0)).map(|p| p.1) {
        Some(0) => Reason::Genre(g_best.unwrap_or_default()),
        Some(1) => Reason::Style(k_best.unwrap_or_default()),
        Some(2) => Reason::Playlists(sig.playlists),
        _ => Reason::Together(sig.together),
    };
    Some((total, reason))
}

// ---------- Loading from the database ----------

struct AlbumRow {
    summary: AlbumSummary,
    features: Features,
}

/// Every album with its features (one pass over the tracks), and the original spelling of
/// each normalized genre or comment token (for showing the reason).
fn load_albums(conn: &Connection) -> rusqlite::Result<(HashMap<i64, AlbumRow>, HashMap<String, String>)> {
    let mut out: HashMap<i64, AlbumRow> = HashMap::new();
    let mut display: HashMap<String, String> = HashMap::new();
    let mut years: HashMap<i64, (f64, f64)> = HashMap::new();
    let mut bpms: HashMap<i64, (f64, f64)> = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT a.id, a.title, a.artist, a.artist_key, a.year, NULLIF(a.cover_path, ''), t.genre, t.comment, t.year, t.bpm
         FROM tracks t JOIN albums a ON a.id = t.album_id",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let entry = match out.entry(id) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(AlbumRow {
                summary: AlbumSummary { id, title: r.get(1)?, artist: r.get(2)?, year: r.get(4)?, track_count: 0, cover: r.get(5)? },
                features: Features { artist_key: r.get(3)?, ..Default::default() },
            }),
        };
        entry.summary.track_count += 1;
        if let Some(g) = r.get::<_, Option<String>>(6)? {
            for part in g.split([';', '/', ',']) {
                let f = super::search::fold(part.trim());
                if !f.is_empty() {
                    display.entry(f.clone()).or_insert_with(|| part.trim().to_string());
                    entry.features.genres.insert(f);
                }
            }
        }
        if let Some(c) = r.get::<_, Option<String>>(7)? {
            let tokens = comment_tokens(&c);
            if !tokens.is_empty() {
                for part in c.split(';').map(str::trim).filter(|p| !p.is_empty()) {
                    display.entry(super::search::fold(part)).or_insert_with(|| part.to_string());
                }
            }
            entry.features.tokens.extend(tokens);
        }
        if let Some(y) = r.get::<_, Option<i64>>(8)? {
            let e = years.entry(id).or_default();
            e.0 += y as f64;
            e.1 += 1.0;
        }
        if let Some(b) = r.get::<_, Option<f64>>(9)?.filter(|b| *b > 0.0) {
            let e = bpms.entry(id).or_default();
            e.0 += b;
            e.1 += 1.0;
        }
    }
    for (id, row) in out.iter_mut() {
        row.features.year = years.get(id).map(|(s, n)| s / n).or(row.summary.year.map(|y| y as f64));
        row.features.bpm = bpms.get(id).map(|(s, n)| s / n);
    }
    Ok((out, display))
}

/// Albums sharing playlists with the target tracks: album id → number of shared playlists.
fn shared_playlists(conn: &Connection, target_where: &str, key: &dyn rusqlite::ToSql) -> rusqlite::Result<HashMap<i64, u32>> {
    let sql = format!(
        "SELECT t2.album_id, COUNT(DISTINCT p1.playlist_id)
         FROM tracks t1 JOIN playlist_items p1 ON p1.track_id = t1.id
         JOIN playlist_items p2 ON p2.playlist_id = p1.playlist_id
         JOIN tracks t2 ON t2.id = p2.track_id
         WHERE {target_where} AND t2.album_id IS NOT NULL
         GROUP BY t2.album_id"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([key], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

/// Albums played within 30 minutes of the target tracks: album id → number of such plays.
fn played_together(conn: &Connection, target_where: &str, key: &dyn rusqlite::ToSql) -> rusqlite::Result<HashMap<i64, u32>> {
    let sql = format!(
        "SELECT t2.album_id, COUNT(*)
         FROM tracks t1 JOIN play_history h1 ON h1.track_id = t1.id
         JOIN play_history h2 ON h2.played_at BETWEEN h1.played_at - {TOGETHER_S} AND h1.played_at + {TOGETHER_S} AND h2.id <> h1.id
         JOIN tracks t2 ON t2.id = h2.track_id
         WHERE {target_where} AND t2.album_id IS NOT NULL
         GROUP BY t2.album_id"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([key], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRec {
    pub album: AlbumSummary,
    pub reason: Reason,
}

pub enum Target<'a> {
    Album(i64),
    Artist(&'a str),
}

/// Library albums that fit the target, best first; never the target artist's own albums.
pub fn local(conn: &Connection, target: Target) -> rusqlite::Result<Vec<LocalRec>> {
    let (albums, display) = load_albums(conn)?;
    let shown = |v: String| display.get(&v).cloned().unwrap_or(v);
    let (feat, own_key, target_where, key): (Features, String, &str, Box<dyn rusqlite::ToSql>) = match target {
        Target::Album(id) => {
            let Some(a) = albums.get(&id) else { return Ok(Vec::new()) };
            (a.features.clone(), a.features.artist_key.clone(), "t1.album_id = ?1", Box::new(id))
        }
        Target::Artist(name) => {
            let k = super::scanner::album_key(name);
            let mut f = Features { artist_key: k.clone(), ..Default::default() };
            for a in albums.values().filter(|a| a.features.artist_key == k) {
                f.merge(&a.features);
            }
            (f, k.clone(), "LOWER(TRIM(t1.album_artist)) = ?1", Box::new(k))
        }
    };
    let playlists = shared_playlists(conn, target_where, key.as_ref())?;
    let together = played_together(conn, target_where, key.as_ref())?;
    let genre_w = idf(albums.values().map(|a| &a.features.genres));
    let token_w = idf(albums.values().map(|a| &a.features.tokens));

    let mut scored: Vec<(f64, &AlbumRow, Reason)> = albums
        .values()
        .filter(|a| a.features.artist_key != own_key)
        .filter_map(|a| {
            let sig = Signals { playlists: playlists.get(&a.summary.id).copied().unwrap_or(0), together: together.get(&a.summary.id).copied().unwrap_or(0) };
            score(&feat, &a.features, &sig, &genre_w, &token_w).map(|(s, r)| (s, a, r))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.summary.id.cmp(&b.1.summary.id)));
    // At most two albums per artist, so one artist does not fill the row.
    let mut per_artist: HashMap<&str, usize> = HashMap::new();
    Ok(scored
        .into_iter()
        .filter(|(_, a, _)| {
            let n = per_artist.entry(a.features.artist_key.as_str()).or_default();
            *n += 1;
            *n <= 2
        })
        .take(MAX_LOCAL)
        .map(|(_, a, reason)| {
            let reason = match reason {
                Reason::Genre(g) => Reason::Genre(shown(g)),
                Reason::Style(t) => Reason::Style(shown(t)),
                r => r,
            };
            LocalRec { album: a.summary.clone(), reason }
        })
        .collect())
}

// ---------- ListenBrainz similar artists ----------

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimilarArtist {
    pub mbid: String,
    pub name: String,
    pub comment: Option<String>,
    /// Name as it appears in the library, if the artist is there.
    #[serde(default)]
    pub in_library: Option<String>,
}

pub fn parse_similar(v: &Value) -> Vec<SimilarArtist> {
    v.as_array()
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    Some(SimilarArtist {
                        mbid: a.get("artist_mbid")?.as_str()?.to_string(),
                        name: a.get("name")?.as_str()?.trim().to_string(),
                        comment: a.get("comment").and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty()).map(String::from),
                        in_library: None,
                    })
                })
                .filter(|a| a.mbid.len() == 36 && !a.name.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Marks artists that are in the library (by album artist or artist, ignoring case and accents).
pub fn mark_library(similar: &mut [SimilarArtist], library_names: &[String]) {
    let by_key: HashMap<String, &String> = library_names.iter().map(|n| (super::search::fold(n), n)).collect();
    for s in similar.iter_mut() {
        s.in_library = by_key.get(&super::search::fold(&s.name)).map(|n| (*n).clone());
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn fetch_similar(mbid: &str) -> Result<Vec<SimilarArtist>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent(concat!("Musikplayer/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut r = agent
        .get(LB_SIMILAR)
        .query("artist_mbids", mbid)
        .query("algorithm", LB_ALGORITHM)
        .call()
        .map_err(|e| err("recommend.unreachable", e))?;
    match r.status().as_u16() {
        200 => {}
        404 => return Ok(Vec::new()),
        s => return Err(err("recommend.http_status", s)),
    }
    let body = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    Ok(parse_similar(&v))
}

fn library_artist_names(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT DISTINCT album_artist FROM tracks WHERE album_artist <> '' UNION SELECT DISTINCT artist FROM tracks WHERE artist <> ''")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

// ---------- Commands ----------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recommendations {
    pub local: Vec<LocalRec>,
}

#[tauri::command]
pub async fn recommend_local(album_id: Option<i64>, artist: Option<String>, lib: State<'_, Library>) -> Result<Recommendations, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    let target = match (&album_id, &artist) {
        (Some(id), _) => Target::Album(*id),
        (None, Some(name)) => Target::Artist(name),
        _ => return Ok(Recommendations { local: Vec::new() }),
    };
    Ok(Recommendations { local: local(&conn, target).map_err(|e| e.to_string())? })
}

/// Similar artists for an artist (needs its MusicBrainz ID, see artist_info). Cached for 14 days.
#[tauri::command]
pub async fn recommend_discover(mbid: String, lib: State<'_, Library>) -> Result<Vec<SimilarArtist>, String> {
    if mbid.len() != 36 || !mbid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err(err0("recommend.bad_id"));
    }
    let cached: Option<Vec<SimilarArtist>> = {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row("SELECT json, fetched_at FROM similar_artists WHERE mbid = ?1", [&mbid], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .ok()
            .filter(|(_, at)| now() - at < SIMILAR_MAX_AGE_S)
            .and_then(|(j, _)| serde_json::from_str(&j).ok())
    };
    let mut list = match cached {
        Some(c) => c,
        None => {
            let id = mbid.clone();
            let fresh = tauri::async_runtime::spawn_blocking(move || fetch_similar(&id)).await.map_err(|e| e.to_string())??;
            let conn = lib.conn.lock().map_err(|e| e.to_string())?;
            conn.execute(
                "INSERT INTO similar_artists (mbid, json, fetched_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(mbid) DO UPDATE SET json = excluded.json, fetched_at = excluded.fetched_at",
                rusqlite::params![mbid, serde_json::to_string(&fresh).unwrap_or_default(), now()],
            )
            .map_err(|e| e.to_string())?;
            fresh
        }
    };
    list.truncate(MAX_DISCOVER);
    let names = {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        library_artist_names(&conn).map_err(|e| e.to_string())?
    };
    mark_library(&mut list, &names);
    Ok(list)
}

/// Opens an artist's ListenBrainz page (built here from the ID, never a free URL).
#[tauri::command]
pub fn recommend_open_artist(mbid: String, app: AppHandle) -> Result<(), String> {
    if mbid.len() != 36 || !mbid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err(err0("recommend.bad_id"));
    }
    app.opener().open_url(format!("https://listenbrainz.org/artist/{mbid}/"), None::<&str>).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(v: &[&str]) -> HashSet<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn comment_tokens_only_from_lists() {
        assert_eq!(comment_tokens("DJ; DJ-EBM; SW;"), vec!["dj", "dj-ebm", "sw"]);
        assert!(comment_tokens("Great track, bought in Brussels").is_empty());
    }

    #[test]
    fn idf_ignores_values_on_every_album() {
        let a = set(&["dj", "ebm"]);
        let b = set(&["dj", "synth-pop"]);
        let c = set(&["dj", "ebm"]);
        let w = idf([&a, &b, &c].into_iter());
        assert_eq!(w["dj"], 0.0);
        assert!(w["synth-pop"] > w["ebm"]);
    }

    fn feat(artist: &str, genres: &[&str], tokens: &[&str], year: Option<f64>) -> Features {
        Features { artist_key: artist.into(), genres: set(genres), tokens: set(tokens), year, bpm: None }
    }

    #[test]
    fn scores_genres_tokens_and_signals() {
        let target = feat("a", &["ebm"], &["dj", "dj-ebm"], Some(1986.0));
        let same_genre = feat("b", &["ebm"], &["dj"], Some(1987.0));
        let only_dj = feat("c", &["pop"], &["dj"], Some(1986.0));
        let all = [&target.genres, &same_genre.genres, &only_dj.genres, &set(&["rock"]), &set(&["jazz"])];
        let genre_w = idf(all.into_iter());
        let token_w = idf([&target.tokens, &same_genre.tokens, &only_dj.tokens].into_iter());
        let none = Signals { playlists: 0, together: 0 };

        let (s, r) = score(&target, &same_genre, &none, &genre_w, &token_w).unwrap();
        assert!(s > 2.0);
        assert_eq!(r, Reason::Genre("ebm".into()));
        // Only the token every album has plus a matching year: not enough.
        assert_eq!(score(&target, &only_dj, &none, &genre_w, &token_w), None);
        // Shared playlists and plays alone can carry a recommendation.
        let (_, r) = score(&target, &only_dj, &Signals { playlists: 3, together: 5 }, &genre_w, &token_w).unwrap();
        assert_eq!(r, Reason::Together(5));
    }

    #[test]
    fn local_recommendations_from_the_database() {
        let conn = crate::db::open_in_memory().unwrap();
        let add_album = |id: i64, artist: &str, title: &str, genre: &str, comment: &str| {
            conn.execute(
                "INSERT INTO albums (id, artist, title, artist_key, title_key, year) VALUES (?1, ?2, ?3, lower(?2), lower(?3), 1986)",
                rusqlite::params![id, artist, title],
            )
            .unwrap();
            for n in 0..3 {
                conn.execute(
                    "INSERT INTO tracks (path, title, artist, album_artist, album, album_id, genre, comment, year, duration_ms, format, added_at, file_size, file_mtime)
                     VALUES (?1, 't', ?2, ?2, ?3, ?4, ?5, ?6, 1986, 1000, 'MP3', 0, 0, 0)",
                    rusqlite::params![format!("/{id}/{n}.mp3"), artist, title, id, genre, comment],
                )
                .unwrap();
            }
        };
        add_album(1, "Front 242", "Official Version", "EBM", "DJ; Belgien;");
        add_album(2, "Front 242", "Tyranny", "EBM", "DJ;");
        add_album(3, "Nitzer Ebb", "That Total Age", "EBM", "DJ; Belgien;");
        add_album(4, "ABBA", "Arrival", "Pop", "DJ;");
        add_album(5, "Kraftwerk", "Computerwelt", "Electronic", "DJ;");
        let recs = local(&conn, Target::Album(1)).unwrap();
        let titles: Vec<&str> = recs.iter().map(|r| r.album.title.as_str()).collect();
        assert_eq!(titles, vec!["That Total Age"], "own artist excluded, unrelated albums left out");
        assert_eq!(recs[0].reason, Reason::Genre("EBM".into()), "reason in its original spelling");
        let recs = local(&conn, Target::Artist("Front 242")).unwrap();
        assert_eq!(recs.len(), 1);
    }

    #[test]
    fn parses_and_marks_similar_artists() {
        let v = serde_json::json!([
            {"artist_mbid": "69ee3720-a7cb-4402-b48d-a02c366f2bcf", "name": "The Cure", "comment": "", "score": 7368},
            {"artist_mbid": "5441c29d-3602-4898-b1a1-b77fa23b8e50", "name": "David Bowie", "comment": "English singer", "score": 6138},
            {"artist_mbid": "bad", "name": "Broken"}
        ]);
        let mut list = parse_similar(&v);
        assert_eq!(list.len(), 2);
        mark_library(&mut list, &["the cure".to_string(), "Kraftwerk".to_string()]);
        assert_eq!(list[0].in_library.as_deref(), Some("the cure"));
        assert_eq!(list[1].in_library, None);
        assert_eq!(list[1].comment.as_deref(), Some("English singer"));
    }
}
