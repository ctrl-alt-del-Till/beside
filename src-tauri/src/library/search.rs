//! Library search: one query over title, artist, album, genre and comment.
//!
//! - Full-text index (FTS5) kept up to date by triggers on `tracks`.
//! - Umlauts: "Björk" is indexed as "bjoerk" and "bjork", so both spellings find it.
//! - Typos: a word without any prefix match is replaced by similar index words
//!   (edit distance 1, or 2 for long words), so "Beatels" finds "Beatles".
//! - Filter chips become plain SQL conditions.
//! - Lyrics (from the tags, see `track_lyrics`): two or more words are looked up as a phrase,
//!   so a remembered line finds the song; the matching line comes along.

use super::views::{TRACK_COLUMNS, TrackRow, track_from_row};
use super::{AlbumSummary, Library};
use rusqlite::types::ToSql;
use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Instant;
use tauri::State;

const MAX_TRACKS: usize = 300;
const MAX_ALBUMS: usize = 12;
const MAX_ARTISTS: usize = 12;
const MAX_FUZZY_PER_WORD: usize = 8;
const MAX_LYRICS: usize = 20;
/// Lyrics are searched from this many words on (one word would match far too many songs).
const LYRICS_MIN_WORDS: usize = 2;
/// Column weights for ranking: title, artist, album, genre, comment.
const BM25: &str = "bm25(search_fts, 10.0, 8.0, 6.0, 3.0, 1.0)";

// ---------- Normalisation ----------

/// Lowercase, German umlauts spelled out (ä → ae, ß → ss), other accents removed.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            c => out.push(strip_accent(c)),
        }
    }
    out
}

fn strip_accent(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => 'i',
        'ł' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ş' => 's',
        'ť' | 'ţ' => 't',
        'ù' | 'ú' | 'û' | 'ū' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    }
}

/// Text stored in the index: the folded text plus, for words with umlauts, the plain-vowel
/// variant ("Björk" → "bjoerk bjork"), so both spellings match.
pub fn search_text(s: &str) -> String {
    let mut out = fold(s);
    for word in s.split(|c: char| !c.is_alphanumeric()) {
        if word.chars().any(|c| matches!(c, 'ä' | 'ö' | 'ü' | 'Ä' | 'Ö' | 'Ü')) {
            out.push(' ');
            out.extend(word.chars().flat_map(char::to_lowercase).map(|c| match c {
                'ä' => 'a',
                'ö' => 'o',
                'ü' => 'u',
                c => strip_accent(c),
            }));
        }
    }
    out
}

/// Query words, normalised like the index.
pub fn tokens(query: &str) -> Vec<String> {
    fold(query)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

/// Optimal string alignment distance (Levenshtein plus swapped neighbours), `None` above `max`.
pub fn edit_distance(a: &str, b: &str, max: usize) -> Option<usize> {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > max {
        return None;
    }
    let w = b.len() + 1;
    let mut d = vec![0usize; (a.len() + 1) * w];
    for (j, cell) in d.iter_mut().enumerate().take(w) {
        *cell = j;
    }
    for i in 1..=a.len() {
        d[i * w] = i;
        let mut row_min = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[(i - 1) * w + j] + 1).min(d[i * w + j - 1] + 1).min(d[(i - 1) * w + j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[(i - 2) * w + j - 2] + 1);
            }
            d[i * w + j] = v;
            row_min = row_min.min(v);
        }
        if row_min > max {
            return None;
        }
    }
    let dist = d[a.len() * w + b.len()];
    (dist <= max).then_some(dist)
}

// ---------- Typo tolerance ----------

/// Cached word list plus the database state (`data_version`, `total_changes`) it was built from.
pub type VocabCache = Option<((i64, u64), Arc<Vocab>)>;

/// All words in the index with their document counts, sorted for prefix lookups.
pub struct Vocab {
    terms: Vec<(String, i64)>,
}

impl Vocab {
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let mut stmt = conn.prepare("SELECT term, doc FROM search_vocab")?;
        let mut terms: Vec<(String, i64)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        terms.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Ok(Self { terms })
    }

    #[cfg(test)]
    pub fn from_words(words: &[&str]) -> Self {
        let mut terms: Vec<(String, i64)> = words.iter().map(|w| (w.to_string(), 1)).collect();
        terms.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Self { terms }
    }

    fn has_prefix(&self, prefix: &str) -> bool {
        let i = self.terms.partition_point(|(t, _)| t.as_str() < prefix);
        self.terms.get(i).is_some_and(|(t, _)| t.starts_with(prefix))
    }

    /// Index words close to `word`. The word may still be typed, so it is also compared with
    /// the beginnings of longer index words.
    pub fn similar(&self, word: &str) -> Vec<String> {
        let len = word.chars().count();
        if len < 4 {
            return Vec::new();
        }
        let max = if len >= 8 { 2 } else { 1 };
        let mut hits: Vec<(usize, i64, &str)> = Vec::new();
        for (term, docs) in &self.terms {
            let tlen = term.chars().count();
            if tlen + max < len {
                continue;
            }
            // Whole word, or a beginning of about the same length.
            let mut best = edit_distance(word, term, max);
            if tlen > len {
                for cut in [len, len + 1] {
                    if let Some(prefix) = char_prefix(term, cut) {
                        best = match (best, edit_distance(word, prefix, max)) {
                            (Some(a), Some(b)) => Some(a.min(b)),
                            (a, b) => a.or(b),
                        };
                    }
                }
            }
            if let Some(d) = best {
                hits.push((d, -docs, term));
            }
        }
        hits.sort();
        hits.into_iter().take(MAX_FUZZY_PER_WORD).map(|(_, _, t)| t.to_string()).collect()
    }
}

fn char_prefix(s: &str, chars: usize) -> Option<&str> {
    s.char_indices().nth(chars).map(|(i, _)| &s[..i])
}

/// FTS5 query: every word must match (as prefix); words without any match are swapped for similar ones.
/// Returns `None` if a word has neither a match nor a similar word (no results possible).
pub fn build_match(words: &[String], vocab: &Vocab) -> Option<String> {
    let mut parts = Vec::with_capacity(words.len());
    for w in words {
        if vocab.has_prefix(w) {
            parts.push(format!("\"{w}\"*"));
            continue;
        }
        let alts = vocab.similar(w);
        if alts.is_empty() {
            return None;
        }
        let alts: Vec<String> = alts.iter().map(|a| format!("\"{a}\"*")).collect();
        parts.push(format!("({})", alts.join(" OR ")));
    }
    Some(parts.join(" AND "))
}

// ---------- Filters ----------

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchFilters {
    pub genres: Vec<String>,
    pub min_rating: Option<u8>,
    pub formats: Vec<String>,
    pub bpm_min: Option<f64>,
    pub bpm_max: Option<f64>,
    /// Camelot codes ("8A").
    #[serde(default)]
    pub keys: Vec<String>,
    /// Only Hi-Res: lossless with 24 bit or more than 48 kHz.
    #[serde(default)]
    pub hi_res: bool,
}

/// SQL condition for Hi-Res tracks on `t` (same rule as `isHiRes` in the frontend).
pub const HI_RES_SQL: &str = "(t.format IN ('FLAC', 'ALAC', 'WAV', 'DSF', 'DFF') AND (t.bit_depth >= 24 OR t.sample_rate > 48000))";

impl SearchFilters {
    pub fn is_empty(&self) -> bool {
        self.genres.is_empty() && self.min_rating.is_none() && self.formats.is_empty() && self.bpm_min.is_none() && self.bpm_max.is_none() && self.keys.is_empty() && !self.hi_res
    }

    /// SQL condition on `t` (tracks) and its parameters.
    pub fn to_sql(&self) -> (String, Vec<Box<dyn ToSql>>) {
        let mut cond = vec!["1".to_string()];
        let mut params: Vec<Box<dyn ToSql>> = Vec::new();
        if !self.genres.is_empty() {
            let marks = vec!["LOWER(TRIM(?))"; self.genres.len()].join(", ");
            cond.push(format!("LOWER(TRIM(t.genre)) IN ({marks})"));
            params.extend(self.genres.iter().map(|g| Box::new(g.clone()) as Box<dyn ToSql>));
        }
        if let Some(r) = self.min_rating {
            cond.push("t.rating >= ?".into());
            params.push(Box::new(r));
        }
        if !self.formats.is_empty() {
            cond.push(format!("t.format IN ({})", vec!["?"; self.formats.len()].join(", ")));
            params.extend(self.formats.iter().map(|f| Box::new(f.clone()) as Box<dyn ToSql>));
        }
        if let Some(min) = self.bpm_min {
            cond.push("t.bpm >= ?".into());
            params.push(Box::new(min));
        }
        if let Some(max) = self.bpm_max {
            cond.push("t.bpm <= ?".into());
            params.push(Box::new(max));
        }
        if self.hi_res {
            cond.push(HI_RES_SQL.into());
        }
        if !self.keys.is_empty() {
            cond.push(format!("camelot(t.musical_key) IN ({})", vec!["?"; self.keys.len()].join(", ")));
            params.extend(self.keys.iter().map(|k| Box::new(k.to_uppercase()) as Box<dyn ToSql>));
        }
        (cond.join(" AND "), params)
    }
}

// ---------- Search ----------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistHit {
    pub name: String,
    pub track_count: i64,
    pub cover: Option<String>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub albums: Vec<AlbumSummary>,
    pub artists: Vec<ArtistHit>,
    pub tracks: Vec<TrackRow>,
    /// All matching tracks; `tracks` holds at most `MAX_TRACKS` of them.
    pub track_total: i64,
    /// Songs whose lyrics contain the query as a phrase.
    pub lyrics: Vec<LyricHit>,
    /// Words that were replaced because of a likely typo, for "Meintest du …".
    pub corrected: bool,
    pub took_ms: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricHit {
    pub track: TrackRow,
    /// The lyrics line that matches best.
    pub line: String,
}

/// FTS phrase for the words, the last one as a prefix (still being typed).
fn lyrics_match(words: &[String]) -> String {
    format!("\"{}\" *", words.join(" "))
}

/// Line of `text` holding most of the query words (the first such line).
fn best_line(text: &str, words: &[String]) -> String {
    let mut best = ("", 0);
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let folded = fold(line);
        let n = words.iter().filter(|w| folded.contains(w.as_str())).count();
        if n > best.1 {
            best = (line, n);
        }
    }
    best.0.to_string()
}

fn lyric_hits(conn: &Connection, words: &[String], filter_sql: &str, filter_params: &[Box<dyn ToSql>]) -> rusqlite::Result<Vec<LyricHit>> {
    if words.len() < LYRICS_MIN_WORDS {
        return Ok(Vec::new());
    }
    let cols: String = TRACK_COLUMNS.split(',').map(|c| format!("t.{}", c.trim())).collect::<Vec<_>>().join(", ");
    let m = Some(lyrics_match(words));
    let mut stmt = conn.prepare_cached(&format!(
        "WITH m AS MATERIALIZED (SELECT rowid AS id, bm25(lyrics_fts) AS score FROM lyrics_fts WHERE lyrics_fts MATCH ?)
         SELECT {cols}, l.text FROM m JOIN tracks t ON t.id = m.id JOIN track_lyrics l ON l.track_id = t.id
         WHERE {filter_sql} ORDER BY m.score LIMIT {MAX_LYRICS}"
    ))?;
    let n = TRACK_COLUMNS.split(',').count();
    stmt.query_map(params_from_iter(bind_params(&m, filter_params)), |r| {
        let text: String = r.get(n)?;
        Ok(LyricHit { track: track_from_row(r)?, line: best_line(&text, words) })
    })?
    .collect()
}

pub fn search(conn: &Connection, vocab: &Vocab, query: &str, filters: &SearchFilters) -> rusqlite::Result<SearchResults> {
    let started = Instant::now();
    let words = tokens(query);
    if words.is_empty() && filters.is_empty() {
        return Ok(SearchResults::default());
    }
    let (filter_sql, filter_params) = filters.to_sql();
    let lyrics = lyric_hits(conn, &words, &filter_sql, &filter_params)?;
    let fts = if words.is_empty() {
        None
    } else {
        match build_match(&words, vocab) {
            Some(m) => Some(m),
            None => return Ok(SearchResults { lyrics, took_ms: ms(started), ..Default::default() }),
        }
    };
    let corrected = fts.as_deref().is_some_and(|m| m.contains(" OR ") || words.iter().any(|w| !m.contains(&format!("\"{w}\""))));

    // Matching tracks with a score (lower is better), optionally restricted to some columns.
    let match_param = |columns: Option<&str>| -> Option<String> {
        fts.as_ref().map(|m| match columns {
            Some(c) => format!("{{{c}}} : ({m})"),
            None => m.clone(),
        })
    };
    // bm25() only works while the FTS query runs, so that part is materialized first.
    // Without words a plain view of `tracks` lets SQLite use the filter conditions directly.
    let source = |has_fts: bool| -> String {
        if has_fts {
            format!("MATERIALIZED (SELECT rowid AS id, {BM25} AS score FROM search_fts WHERE search_fts MATCH ?)")
        } else {
            "(SELECT id, 0.0 AS score FROM tracks)".to_string()
        }
    };
    let bind = |m| bind_params(m, &filter_params);

    // Tracks
    let all = match_param(None);
    let cols: String = TRACK_COLUMNS.split(',').map(|c| format!("t.{}", c.trim())).collect::<Vec<_>>().join(", ");
    let order = if fts.is_some() { "m.score, t.album_artist COLLATE NOCASE" } else { "t.album_artist COLLATE NOCASE, t.album COLLATE NOCASE, COALESCE(t.disc_no, 1), COALESCE(t.track_no, 9999)" };
    let mut stmt = conn.prepare_cached(&format!(
        "WITH m AS {} SELECT {cols} FROM m JOIN tracks t ON t.id = m.id WHERE {filter_sql} ORDER BY {order} LIMIT {MAX_TRACKS}",
        source(all.is_some())
    ))?;
    let tracks = stmt.query_map(params_from_iter(bind(&all)), track_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let track_total: i64 = if tracks.len() < MAX_TRACKS {
        tracks.len() as i64
    } else {
        conn.prepare_cached(&format!("WITH m AS {} SELECT COUNT(*) FROM m JOIN tracks t ON t.id = m.id WHERE {filter_sql}", source(all.is_some())))?
            .query_row(params_from_iter(bind(&all)), |r| r.get(0))?
    };

    // Albums: matched on album title or artist.
    let album_match = match_param(Some("album artist"));
    let mut stmt = conn.prepare_cached(&format!(
        "WITH m AS {} SELECT a.id, a.title, a.artist, a.year, COUNT(t.id), NULLIF(a.cover_path, ''), MIN(m.score) AS s
         FROM m JOIN tracks t ON t.id = m.id JOIN albums a ON a.id = t.album_id
         WHERE {filter_sql} GROUP BY a.id ORDER BY s, a.artist_key, a.year LIMIT {MAX_ALBUMS}",
        source(album_match.is_some())
    ))?;
    let albums = stmt
        .query_map(params_from_iter(bind(&album_match)), |r| {
            Ok(AlbumSummary { id: r.get(0)?, title: r.get(1)?, artist: r.get(2)?, year: r.get(3)?, track_count: r.get(4)?, cover: r.get(5)? })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // Artists: matched on the artist column.
    let artist_match = match_param(Some("artist"));
    let mut stmt = conn.prepare_cached(&format!(
        "WITH m AS {},
              g AS (SELECT MIN(t.artist) AS name, LOWER(TRIM(t.artist)) AS k, COUNT(*) AS n, MIN(m.score) AS s
                    FROM m JOIN tracks t ON t.id = m.id
                    WHERE {filter_sql} AND TRIM(t.artist) <> ''
                    GROUP BY LOWER(TRIM(t.artist)) ORDER BY s, n DESC LIMIT {MAX_ARTISTS})
         SELECT g.name, g.n,
                (SELECT NULLIF(a.cover_path, '') FROM albums a WHERE a.artist_key = g.k AND a.cover_path <> '' LIMIT 1)
         FROM g ORDER BY g.s, g.n DESC",
        source(artist_match.is_some())
    ))?;
    let artists = stmt
        .query_map(params_from_iter(bind(&artist_match)), |r| Ok(ArtistHit { name: r.get(0)?, track_count: r.get(1)?, cover: r.get(2)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(SearchResults { albums, artists, tracks, track_total, lyrics, corrected, took_ms: ms(started) })
}

/// The MATCH expression (if any) followed by the filter parameters.
fn bind_params<'a>(match_expr: &'a Option<String>, filters: &'a [Box<dyn ToSql>]) -> Vec<&'a dyn ToSql> {
    let mut p: Vec<&dyn ToSql> = Vec::new();
    if let Some(m) = match_expr {
        p.push(m);
    }
    p.extend(filters.iter().map(|b| b.as_ref()));
    p
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

// ---------- Library glue ----------

impl Library {
    /// The word list is rebuilt only when the database changed since the last search.
    fn vocab(&self, conn: &Connection) -> rusqlite::Result<Arc<Vocab>> {
        let version: i64 = conn.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let key = (version, conn.total_changes());
        let mut cache = self.vocab.lock().expect("vocab cache poisoned");
        if let Some((k, v)) = cache.as_ref()
            && *k == key
        {
            return Ok(v.clone());
        }
        let vocab = Arc::new(Vocab::load(conn)?);
        *cache = Some((key, vocab.clone()));
        Ok(vocab)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterOptions {
    pub genres: Vec<String>,
    pub formats: Vec<String>,
    /// Camelot codes present in the library.
    pub keys: Vec<String>,
}

#[tauri::command]
pub fn search_library(query: String, filters: SearchFilters, lib: State<'_, Library>) -> Result<SearchResults, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    let vocab = lib.vocab(&conn).map_err(|e| e.to_string())?;
    search(&conn, &vocab, &query, &filters).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn search_filter_options(lib: State<'_, Library>) -> Result<FilterOptions, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    let list = |sql: &str| -> rusqlite::Result<Vec<String>> {
        let mut stmt = conn.prepare_cached(sql)?;
        stmt.query_map([], |r| r.get(0))?.collect()
    };
    Ok(FilterOptions {
        genres: list(
            "SELECT MIN(genre) FROM tracks WHERE genre IS NOT NULL AND TRIM(genre) <> ''
             GROUP BY LOWER(TRIM(genre)) ORDER BY COUNT(*) DESC LIMIT 200",
        )
        .map_err(|e| e.to_string())?,
        formats: list("SELECT format FROM tracks GROUP BY format ORDER BY COUNT(*) DESC").map_err(|e| e.to_string())?,
        keys: list("SELECT DISTINCT camelot(musical_key) AS k FROM tracks WHERE k IS NOT NULL").map_err(|e| e.to_string())?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use rusqlite::params;

    #[test]
    fn folding() {
        assert_eq!(fold("Björk Guðmundsdóttir"), "bjoerk guðmundsdottir");
        assert_eq!(fold("Straße ÄÖÜ"), "strasse aeoeue");
        assert_eq!(fold("Beyoncé"), "beyonce");
        assert_eq!(search_text("Mötley Crüe"), "moetley cruee motley crue");
        assert_eq!(search_text("Abba"), "abba");
        assert_eq!(tokens("  Sgt. Pepper's  "), vec!["sgt", "pepper", "s"]);
    }

    #[test]
    fn edit_distances() {
        assert_eq!(edit_distance("beatels", "beatles", 1), Some(1)); // swapped letters
        assert_eq!(edit_distance("beatls", "beatles", 1), Some(1));
        assert_eq!(edit_distance("metalica", "metallica", 1), Some(1));
        assert_eq!(edit_distance("house", "techno", 2), None);
        assert_eq!(edit_distance("abc", "abcdef", 2), None);
    }

    #[test]
    fn fuzzy_only_when_no_prefix_matches() {
        let vocab = Vocab::from_words(&["beatles", "beat", "abbey", "road", "house", "hose"]);
        assert_eq!(build_match(&["beat".into()], &vocab).unwrap(), "\"beat\"*");
        assert_eq!(build_match(&["beatels".into()], &vocab).unwrap(), "(\"beatles\"*)");
        // Typing in progress: "beatel" is close to the start of "beatles".
        assert!(build_match(&["beatel".into()], &vocab).unwrap().contains("beatles"));
        assert_eq!(build_match(&["house".into()], &vocab).unwrap(), "\"house\"*");
        assert_eq!(build_match(&["xyzzy".into()], &vocab), None);
        // Short words are never guessed.
        assert_eq!(build_match(&["qq".into()], &vocab), None);
    }

    fn library() -> Connection {
        let conn = db::open_in_memory().unwrap();
        conn.execute("INSERT INTO albums (id, artist, title, artist_key, title_key, year) VALUES (1, 'The Beatles', 'Abbey Road', 'the beatles', 'abbey road', 1969)", []).unwrap();
        conn.execute("INSERT INTO albums (id, artist, title, artist_key, title_key, year) VALUES (2, 'Björk', 'Homogenic', 'björk', 'homogenic', 1997)", []).unwrap();
        type Row<'a> = (&'a str, &'a str, i64, &'a str, &'a str, Option<f64>, i64, Option<&'a str>);
        let rows: [Row; 5] = [
            ("Come Together", "The Beatles", 1, "Rock", "FLAC", None, 5, Some("Opener, great bass")),
            ("Something", "The Beatles", 1, "Rock", "FLAC", None, 3, None),
            ("Jóga", "Björk", 2, "Electronic", "MP3", Some(90.0), 4, None),
            ("Bachelorette", "Björk", 2, "Electronic", "MP3", Some(124.0), 0, Some("Strings, warm-up")),
            ("Hunter", "Björk", 2, "Electronic", "FLAC", Some(126.0), 2, None),
        ];
        for (i, (title, artist, album_id, genre, format, bpm, rating, comment)) in rows.iter().enumerate() {
            let album = if *album_id == 1 { "Abbey Road" } else { "Homogenic" };
            conn.execute(
                "INSERT INTO tracks (path, title, artist, album_artist, album, album_id, genre, format, bpm, rating, comment, added_at, file_size, file_mtime)
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, 0, 0)",
                params![format!("/m/{i}"), title, artist, album, album_id, genre, format, bpm, rating, comment],
            )
            .unwrap();
        }
        conn
    }

    fn run(conn: &Connection, q: &str, f: &SearchFilters) -> SearchResults {
        search(conn, &Vocab::load(conn).unwrap(), q, f).unwrap()
    }

    fn titles(r: &SearchResults) -> Vec<&str> {
        r.tracks.iter().map(|t| t.title.as_str()).collect()
    }

    #[test]
    fn finds_typos_and_groups_results() {
        let conn = library();
        let r = run(&conn, "Beatels", &SearchFilters::default());
        assert!(r.corrected);
        assert_eq!(r.track_total, 2);
        assert_eq!(r.albums.len(), 1);
        assert_eq!(r.albums[0].title, "Abbey Road");
        assert_eq!(r.artists[0].name, "The Beatles");
    }

    #[test]
    fn umlauts_both_spellings() {
        let conn = library();
        for q in ["björk", "bjoerk", "bjork", "BJÖRK"] {
            assert_eq!(run(&conn, q, &SearchFilters::default()).track_total, 3, "{q}");
        }
        assert_eq!(titles(&run(&conn, "joga", &SearchFilters::default())), vec!["Jóga"]);
    }

    #[test]
    fn prefix_while_typing_and_all_words_required() {
        let conn = library();
        assert_eq!(titles(&run(&conn, "come tog", &SearchFilters::default())), vec!["Come Together"]);
        assert_eq!(run(&conn, "beatles hunter", &SearchFilters::default()).track_total, 0);
    }

    #[test]
    fn comments_are_searchable_and_follow_edits() {
        let conn = library();
        assert_eq!(titles(&run(&conn, "warm-up", &SearchFilters::default())), vec!["Bachelorette"]);
        conn.execute("UPDATE tracks SET comment = 'Peak time' WHERE title = 'Bachelorette'", []).unwrap();
        assert_eq!(run(&conn, "warm", &SearchFilters::default()).track_total, 0);
        assert_eq!(titles(&run(&conn, "peak", &SearchFilters::default())), vec!["Bachelorette"]);
        conn.execute("DELETE FROM tracks WHERE title = 'Bachelorette'", []).unwrap();
        assert_eq!(run(&conn, "peak", &SearchFilters::default()).track_total, 0);
    }

    #[test]
    fn lyrics_lines_find_the_song() {
        let conn = library();
        conn.execute(
            "INSERT INTO track_lyrics (track_id, text) SELECT id, 'Here come old flat-top\nHe come grooving up slowly\nÜber den Wolken' FROM tracks WHERE title = 'Come Together'",
            [],
        )
        .unwrap();
        let r = run(&conn, "grooving up slo", &SearchFilters::default());
        assert_eq!(r.lyrics.len(), 1);
        assert_eq!(r.lyrics[0].track.title, "Come Together");
        assert_eq!(r.lyrics[0].line, "He come grooving up slowly");
        // Words of the line out of order are no phrase; one word alone is not looked up.
        assert!(run(&conn, "slowly grooving", &SearchFilters::default()).lyrics.is_empty());
        assert!(run(&conn, "grooving", &SearchFilters::default()).lyrics.is_empty());
        assert_eq!(run(&conn, "ueber den wolken", &SearchFilters::default()).lyrics[0].line, "Über den Wolken");
        // Filter chips apply; deleting the track removes its lyrics.
        let f = SearchFilters { formats: vec!["MP3".into()], ..Default::default() };
        assert!(run(&conn, "grooving up", &f).lyrics.is_empty());
        conn.execute("DELETE FROM tracks WHERE title = 'Come Together'", []).unwrap();
        assert!(run(&conn, "grooving up", &SearchFilters::default()).lyrics.is_empty());
        let left: i64 = conn.query_row("SELECT COUNT(*) FROM track_lyrics", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn filter_chips() {
        let conn = library();
        let f = SearchFilters { min_rating: Some(4), ..Default::default() };
        assert_eq!(run(&conn, "", &f).track_total, 2);
        let f = SearchFilters { formats: vec!["MP3".into()], ..Default::default() };
        assert_eq!(run(&conn, "björk", &f).track_total, 2);
        let f = SearchFilters { bpm_min: Some(120.0), bpm_max: Some(128.0), genres: vec!["electronic".into()], ..Default::default() };
        assert_eq!(titles(&run(&conn, "", &f)), vec!["Bachelorette", "Hunter"]);
        assert_eq!(run(&conn, "", &SearchFilters::default()).track_total, 0);
    }

    #[test]
    fn key_filter_by_camelot_whatever_the_notation() {
        let conn = library();
        conn.execute("UPDATE tracks SET musical_key = 'Am' WHERE title = 'Hunter'", []).unwrap();
        conn.execute("UPDATE tracks SET musical_key = '8A' WHERE title = 'Bachelorette'", []).unwrap();
        conn.execute("UPDATE tracks SET musical_key = 'C major' WHERE title = 'Jóga'", []).unwrap();
        let f = SearchFilters { keys: vec!["8a".into()], ..Default::default() };
        let r = run(&conn, "", &f);
        let mut t = titles(&r);
        t.sort();
        assert_eq!(t, vec!["Bachelorette", "Hunter"]);
        let f = SearchFilters { keys: vec!["8A".into(), "8B".into()], ..Default::default() };
        assert_eq!(run(&conn, "", &f).track_total, 3);
    }

    #[test]
    fn hi_res_filter() {
        let conn = db::open_in_memory().unwrap();
        for (i, (format, bits, rate)) in [("FLAC", 24, 96_000), ("FLAC", 16, 44_100), ("FLAC", 16, 96_000), ("MP3", 0, 48_000), ("ALAC", 24, 48_000)].iter().enumerate() {
            conn.execute(
                "INSERT INTO tracks (path, title, artist, album_artist, album, format, bit_depth, sample_rate, added_at, file_size, file_mtime)
                 VALUES (?1, 'Song', 'A', 'A', 'B', ?2, NULLIF(?3, 0), ?4, 0, 0, 0)",
                params![format!("/m/{i}"), format, bits, rate],
            )
            .unwrap();
        }
        let f = SearchFilters { hi_res: true, ..Default::default() };
        assert!(!f.is_empty());
        assert_eq!(run(&conn, "", &f).track_total, 3);
    }

    /// Timing check for milestone 5: `cargo test --release -- --ignored search_50k --nocapture`
    #[test]
    #[ignore]
    fn search_50k_timing() {
        let conn = db::open_in_memory().unwrap();
        let words = ["night", "drive", "summer", "love", "dance", "light", "city", "dream", "fire", "ocean", "heart", "shadow",
            "golden", "electric", "silent", "wild", "blue", "storm", "river", "echo", "neon", "midnight", "paradise", "Björk"];
        let artists = ["The Beatles", "Daft Punk", "Kraftwerk", "Röyksopp", "Massive Attack", "Moderat", "Bonobo", "Air"];
        let genres = ["House", "Techno", "Rock", "Ambient", "Pop"];
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..50_000usize {
            let title = format!("{} {} {}", words[i % 24], words[(i / 24) % 24], words[(i * 7) % 24]);
            let artist = format!("{} {}", artists[i % 8], i / 400);
            tx.execute(
                "INSERT INTO tracks (path, title, artist, album_artist, album, genre, format, bpm, rating, comment, added_at, file_size, file_mtime)
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5, 'FLAC', ?6, ?7, ?8, 0, 0, 0)",
                params![format!("/m/{i}"), title, artist, format!("Album {}", i / 12), genres[i % 5], 100 + (i % 40) as i64, (i % 6) as i64,
                    if i % 10 == 0 { Some("great for warm-up sets") } else { None }],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let started = Instant::now();
        let vocab = Vocab::load(&conn).unwrap();
        println!("vocab: {} words in {:?}", vocab.terms.len(), started.elapsed());
        let cases: [(&str, SearchFilters); 7] = [
            ("beatles", SearchFilters::default()),
            ("beatels", SearchFilters::default()),
            ("night drive", SearchFilters::default()),
            ("mi", SearchFilters::default()),
            ("roeyksopp", SearchFilters::default()),
            ("warm-up", SearchFilters { min_rating: Some(3), ..Default::default() }),
            ("", SearchFilters { genres: vec!["house".into()], bpm_min: Some(120.0), bpm_max: Some(128.0), ..Default::default() }),
        ];
        for (q, f) in cases {
            let r = search(&conn, &vocab, q, &f).unwrap();
            println!("{q:>12}: {:>6} hits, {:.1} ms", r.track_total, r.took_ms);
        }
    }
}
