//! Song lyrics: lookup at LRCLIB (free, open, no key), reading them from files and writing them
//! into the tag, optionally also as a synced `.lrc` file next to the song.

use super::edit::EditResult;
use super::Library;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

/// "1": synced lyrics are also saved as `<song>.lrc`.
pub const SETTING_WRITE_LRC: &str = "lyrics.write_lrc";
pub const EVENT_LOOKUP_PROGRESS: &str = "lyrics://progress";

const API: &str = "https://lrclib.net/api";
/// A search hit counts only if its duration is this close to the file's.
const MAX_DURATION_DIFF_S: f64 = 5.0;
/// Pause between two requests, so a whole album does not hit LRCLIB's rate limit.
const MIN_REQUEST_GAP: Duration = Duration::from_millis(400);
/// Tries per request when LRCLIB answers 429 (too many requests) or 503.
const MAX_TRIES: u32 = 4;
/// Longest wait before a retry, even if `Retry-After` asks for more.
const MAX_RETRY_WAIT: Duration = Duration::from_secs(30);

// ---------- LRC ----------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub time_ms: u32,
    pub text: String,
    /// Word timing (enhanced LRC: `<mm:ss.xx>` before each word); empty for line timing only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<LyricWord>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    pub time_ms: u32,
    /// The word with the spaces that follow it, so the words joined give the line.
    pub text: String,
}

/// Splits `<mm:ss.xx>` word stamps off a line: the plain text and the timed words (if any).
/// Text before the first stamp starts with the line.
fn split_words(text: &str, line_ms: u32, shift: impl Fn(u32) -> u32) -> (String, Vec<LyricWord>) {
    let mut words: Vec<LyricWord> = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    let mut at = line_ms;
    let mut timed = false;
    loop {
        let stamp = rest.find('<').and_then(|i| {
            let end = rest[i..].find('>')? + i;
            parse_stamp(&rest[i + 1..end]).map(|ms| (i, end, ms))
        });
        let (piece, next) = match stamp {
            Some((i, end, ms)) => (&rest[..i], Some((end, ms))),
            None => (rest, None),
        };
        if !piece.is_empty() {
            plain.push_str(piece);
            words.push(LyricWord { time_ms: at, text: piece.to_string() });
        }
        match next {
            Some((end, ms)) => {
                timed = true;
                at = shift(ms);
                rest = &rest[end + 1..];
            }
            None => break,
        }
    }
    if !timed {
        words.clear();
    }
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    (plain, words)
}

/// Parses LRC text: `[mm:ss.xx]text`, several time stamps per line, `[offset:±ms]`.
/// Metadata tags like `[ar:…]` are skipped. Lines come back sorted by time.
pub fn parse_lrc(text: &str) -> Vec<LyricLine> {
    let mut offset_ms: i64 = 0;
    let mut lines = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some(inner) = rest.strip_prefix('[') {
            let Some(end) = inner.find(']') else { break };
            let tag = &inner[..end];
            if let Some(ms) = parse_stamp(tag) {
                stamps.push(ms);
            } else if let Some(v) = tag.strip_prefix("offset:") {
                offset_ms = v.trim().parse().unwrap_or(0);
            }
            rest = &inner[end + 1..];
        }
        // A positive offset makes the lyrics appear earlier.
        let shift = |ms: u32| (ms as i64 - offset_ms).max(0) as u32;
        for ms in stamps {
            let t = shift(ms);
            let (text, words) = split_words(rest.trim(), t, shift);
            lines.push(LyricLine { time_ms: t, text, words });
        }
    }
    lines.sort_by_key(|l| l.time_ms);
    lines
}

/// "mm:ss", "mm:ss.xx" or "mm:ss.xxx" in milliseconds.
fn parse_stamp(s: &str) -> Option<u32> {
    let (min, sec) = s.split_once(':')?;
    let min: u32 = min.trim().parse().ok()?;
    let (whole, frac) = sec.split_once(['.', ':']).unwrap_or((sec, ""));
    let whole: u32 = whole.trim().parse().ok()?;
    if whole >= 60 {
        return None;
    }
    let frac_ms = match frac.len() {
        0 => 0,
        1 => frac.parse::<u32>().ok()? * 100,
        2 => frac.parse::<u32>().ok()? * 10,
        _ => frac[..3].parse::<u32>().ok()?,
    };
    Some(min * 60_000 + whole * 1000 + frac_ms)
}

/// True if most non-empty lines carry a time stamp, i.e. the text is LRC.
pub fn looks_like_lrc(text: &str) -> bool {
    let (mut total, mut timed) = (0, 0);
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        total += 1;
        if l.strip_prefix('[').and_then(|r| r.split_once(']')).is_some_and(|(t, _)| parse_stamp(t).is_some()) {
            timed += 1;
        }
    }
    total > 0 && timed * 2 > total
}

/// Plain text of LRC lyrics (time stamps and metadata removed).
pub fn lrc_to_plain(text: &str) -> String {
    parse_lrc(text).into_iter().map(|l| l.text).collect::<Vec<_>>().join("\n").trim().to_string()
}

// ---------- Reading from files ----------

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackLyrics {
    pub plain: Option<String>,
    /// Synced lines, if the tag holds LRC or a `.lrc` file lies next to the song.
    pub lines: Vec<LyricLine>,
}

pub fn lrc_path(song: &Path) -> PathBuf {
    song.with_extension("lrc")
}

fn tag_lyrics(path: &Path) -> Option<String> {
    use lofty::file::TaggedFileExt;
    use lofty::tag::ItemKey;
    let file = lofty::read_from_path(path).ok()?;
    let tag = file.primary_tag().or_else(|| file.first_tag())?;
    tag.get_string(ItemKey::Lyrics)
        .or_else(|| tag.get_string(ItemKey::UnsyncLyrics))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn read_lyrics(path: &Path) -> TrackLyrics {
    let tag = tag_lyrics(path);
    let sidecar = std::fs::read_to_string(lrc_path(path)).ok().filter(|s| looks_like_lrc(s));
    let synced = sidecar.or_else(|| tag.clone().filter(|t| looks_like_lrc(t)));
    let lines = synced.as_deref().map(parse_lrc).unwrap_or_default();
    let plain = match tag {
        Some(t) if !looks_like_lrc(&t) => Some(t),
        _ => synced.as_deref().map(lrc_to_plain).filter(|s| !s.is_empty()),
    };
    TrackLyrics { plain, lines }
}

// ---------- LRCLIB ----------

/// One GET request; swappable for tests. Returns (status, body).
pub trait Http: Send + Sync {
    fn get(&self, path: &str, query: &[(&str, String)]) -> Result<(u16, String), String>;
}

pub struct UreqHttp {
    agent: ureq::Agent,
    last: Mutex<Option<Instant>>,
}

impl UreqHttp {
    pub fn new() -> Self {
        let agent = crate::util::http_agent(15);
        Self { agent, last: Mutex::new(None) }
    }

    /// Waits until `MIN_REQUEST_GAP` has passed since the previous request.
    fn pace(&self) {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = *last {
            let since = prev.elapsed();
            if since < MIN_REQUEST_GAP {
                std::thread::sleep(MIN_REQUEST_GAP - since);
            }
        }
        *last = Some(Instant::now());
    }
}

/// Wait before retry number `attempt` (1, 2, …): `Retry-After` in seconds if the server sent
/// it, otherwise 2, 4, 8 … seconds; never longer than `MAX_RETRY_WAIT`.
fn retry_wait(retry_after: Option<&str>, attempt: u32) -> Duration {
    let asked = retry_after.and_then(|v| v.trim().parse::<u64>().ok()).map(Duration::from_secs);
    asked.unwrap_or(Duration::from_secs(1 << attempt.min(5))).min(MAX_RETRY_WAIT)
}

impl Http for UreqHttp {
    fn get(&self, path: &str, query: &[(&str, String)]) -> Result<(u16, String), String> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            self.pace();
            let mut req = self.agent.get(format!("{API}{path}"));
            for (k, v) in query {
                req = req.query(*k, v);
            }
            let mut r = req.call().map_err(|e| crate::errors::err("lyrics.unreachable", e))?;
            let status = r.status().as_u16();
            if matches!(status, 429 | 503) && attempt < MAX_TRIES {
                let header = r.headers().get("retry-after").and_then(|v| v.to_str().ok());
                std::thread::sleep(retry_wait(header, attempt));
                continue;
            }
            return Ok((status, r.body_mut().read_to_string().map_err(|e| e.to_string())?));
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub plain: Option<String>,
    pub synced: Option<String>,
    pub instrumental: bool,
}

pub struct Query<'a> {
    pub artist: &'a str,
    pub title: &'a str,
    pub album: &'a str,
    pub duration_s: f64,
}

fn found_from(v: &Value) -> Found {
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let synced = text("syncedLyrics");
    let plain = text("plainLyrics").or_else(|| synced.as_deref().map(lrc_to_plain));
    Found { plain, synced, instrumental: v.get("instrumental").and_then(Value::as_bool).unwrap_or(false) }
}

/// Closest search hit by duration (within 5 s); on a tie the one with synced lyrics.
fn best_hit(hits: &[Value], duration_s: f64) -> Option<&Value> {
    hits.iter()
        .filter_map(|h| {
            let d = h.get("duration").and_then(Value::as_f64)?;
            let diff = (d - duration_s).abs();
            let has_text = h.get("plainLyrics").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
                || h.get("instrumental").and_then(Value::as_bool).unwrap_or(false);
            (diff <= MAX_DURATION_DIFF_S && has_text).then_some((diff, h))
        })
        .min_by(|(da, a), (db, b)| {
            let synced = |h: &Value| h.get("syncedLyrics").and_then(Value::as_str).is_some_and(|s| !s.is_empty());
            da.round().total_cmp(&db.round()).then(synced(b).cmp(&synced(a)))
        })
        .map(|(_, h)| h)
}

/// Exact match first (artist, title, album, duration); if that fails, a search by artist and title.
pub fn lookup(http: &dyn Http, q: &Query) -> Result<Option<Found>, String> {
    let (status, body) = http.get(
        "/get",
        &[
            ("artist_name", q.artist.to_string()),
            ("track_name", q.title.to_string()),
            ("album_name", q.album.to_string()),
            ("duration", (q.duration_s.round() as u32).to_string()),
        ],
    )?;
    match status {
        200 => {
            let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
            return Ok(Some(found_from(&v)));
        }
        404 => {}
        s => return Err(crate::errors::err("lyrics.http_status", s)),
    }
    let (status, body) = http.get("/search", &[("artist_name", q.artist.to_string()), ("track_name", q.title.to_string())])?;
    if status != 200 {
        return Err(crate::errors::err("lyrics.http_status", status));
    }
    let hits: Vec<Value> = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    Ok(best_hit(&hits, q.duration_s).map(found_from))
}

// ---------- Commands ----------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsCandidate {
    pub track_id: i64,
    /// "found", "instrumental", "notFound" or "error"
    pub status: &'static str,
    pub plain: Option<String>,
    pub synced: Option<String>,
    /// The file already has lyrics (they would be replaced).
    pub has_existing: bool,
    pub error: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    done: usize,
    total: usize,
}

struct TrackRef {
    id: i64,
    path: PathBuf,
    artist: String,
    title: String,
    album: String,
    duration_ms: i64,
}

fn tracks(lib: &Library, ids: &[i64]) -> Result<Vec<TrackRef>, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare_cached("SELECT path, artist, title, album, duration_ms FROM tracks WHERE id = ?1")
        .map_err(|e| e.to_string())?;
    Ok(ids
        .iter()
        .filter_map(|&id| {
            stmt.query_row([id], |r| {
                Ok(TrackRef {
                    id,
                    path: PathBuf::from(r.get::<_, String>(0)?),
                    artist: r.get(1)?,
                    title: r.get(2)?,
                    album: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    duration_ms: r.get(4)?,
                })
            })
            .ok()
        })
        .collect())
}

/// Looks up lyrics for the tracks, one after another, and reports progress. Writes nothing.
#[tauri::command]
pub async fn lyrics_lookup(track_ids: Vec<i64>, app: AppHandle, lib: State<'_, Library>) -> Result<Vec<LyricsCandidate>, String> {
    let list = tracks(&lib, &track_ids)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = UreqHttp::new();
        let total = list.len();
        let mut out = Vec::with_capacity(total);
        for (i, t) in list.iter().enumerate() {
            let has_existing = tag_lyrics(&t.path).is_some();
            let q = Query { artist: &t.artist, title: &t.title, album: &t.album, duration_s: t.duration_ms as f64 / 1000.0 };
            let mut c = LyricsCandidate { track_id: t.id, status: "notFound", plain: None, synced: None, has_existing, error: None };
            match lookup(&http, &q) {
                Ok(Some(f)) if f.instrumental => c.status = "instrumental",
                Ok(Some(f)) if f.plain.is_some() => {
                    c.status = "found";
                    c.plain = f.plain;
                    c.synced = f.synced;
                }
                Ok(_) => {}
                Err(e) => {
                    c.status = "error";
                    c.error = Some(e);
                }
            }
            out.push(c);
            let _ = app.emit(EVENT_LOOKUP_PROGRESS, Progress { done: i + 1, total });
        }
        out
    })
    .await
    .map_err(|e| e.to_string())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveItem {
    pub track_id: i64,
    pub plain: String,
    pub synced: Option<String>,
}

/// Writes the lyrics into the file's tag (the `.lrc` next to it goes through the batch).
pub fn save_one(path: &Path, item: &SaveItem) -> Result<(), String> {
    if crate::navidrome::is_remote(&path.to_string_lossy()) {
        return Err(crate::errors::err0("navidrome.read_only"));
    }
    super::tag_writer::write_lyrics(path, Some(&item.plain))
}

/// Contents for a `.lrc` next to the song: only real synced lyrics.
pub fn lrc_contents(item: &SaveItem) -> Option<&str> {
    item.synced.as_deref().filter(|s| looks_like_lrc(s))
}

#[tauri::command]
pub async fn lyrics_save(items: Vec<SaveItem>, app: AppHandle, lib: State<'_, Library>) -> Result<EditResult, String> {
    let write_lrc = lib.setting(SETTING_WRITE_LRC).as_deref() == Some("1");
    let ids: Vec<i64> = items.iter().map(|i| i.track_id).collect();
    let refs = tracks(&lib, &ids)?;
    let paths: Vec<PathBuf> = refs.iter().map(|t| t.path.clone()).collect();
    super::safety::run(&app, "lyrics", &super::edit::batch_label(&paths), move |w| {
        for item in &items {
            let Some(t) = refs.iter().find(|t| t.id == item.track_id) else { continue };
            // Tag and `.lrc` belong together: one outcome per song.
            let saved = w.try_write(Some(t.id), &t.path, "lyrics", |p| save_one(p, item)).and_then(|()| match lrc_contents(item).filter(|_| write_lrc) {
                Some(s) => w.write_sidecar(Some(t.id), &lrc_path(&t.path), s.as_bytes(), "lrc"),
                None => Ok(()),
            });
            w.done(&t.path, saved);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn get_lyrics(track_id: i64, lib: State<'_, Library>) -> Result<TrackLyrics, String> {
    let Some(t) = tracks(&lib, &[track_id])?.into_iter().next() else { return Ok(TrackLyrics::default()) };
    tauri::async_runtime::spawn_blocking(move || read_lyrics(&t.path)).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn parses_lrc_with_metadata_multiple_stamps_and_offset() {
        let lrc = "[ar:Björk]\n[ti:Jóga]\n[offset:+500]\n[00:12.34]All these accidents\n[00:05.00][01:02.5]Chorus\n[00:20.123] \n";
        let lines = parse_lrc(lrc);
        assert_eq!(
            lines,
            vec![
                LyricLine { time_ms: 4500, text: "Chorus".into(), words: vec![] },
                LyricLine { time_ms: 11840, text: "All these accidents".into(), words: vec![] },
                LyricLine { time_ms: 19623, text: "".into(), words: vec![] },
                LyricLine { time_ms: 62000, text: "Chorus".into(), words: vec![] },
            ]
        );
    }

    #[test]
    fn word_timing_from_enhanced_lrc() {
        let lines = parse_lrc("[00:10.00]<00:10.00>Hello <00:10.50>big <00:11.20>world\n[00:12.00]plain line");
        assert_eq!(lines[0].text, "Hello big world");
        let words: Vec<(u32, &str)> = lines[0].words.iter().map(|w| (w.time_ms, w.text.as_str())).collect();
        assert_eq!(words, [(10_000, "Hello "), (10_500, "big "), (11_200, "world")]);
        assert!(lines[1].words.is_empty());
        assert_eq!(lines[1].text, "plain line");
        assert_eq!(lrc_to_plain("[00:01.00]<00:01.00>a <00:01.50>b"), "a b");
        // A '<' that is no time stamp stays text.
        assert_eq!(parse_lrc("[00:01.00]1 <3 you")[0].text, "1 <3 you");
    }

    #[test]
    fn recognizes_lrc_and_strips_it_to_plain_text() {
        assert!(looks_like_lrc("[00:01.00]a\n[00:02.00]b\n"));
        assert!(!looks_like_lrc("Strophe 1\n[Refrain]\nStrophe 2"));
        assert!(!looks_like_lrc(""));
        assert_eq!(lrc_to_plain("[ti:x]\n[00:01.00]eins\n[00:02.00]zwei"), "eins\nzwei");
    }

    struct FakeHttp {
        responses: Mutex<Vec<(u16, String)>>,
        calls: Mutex<Vec<String>>,
    }

    impl FakeHttp {
        fn new(responses: Vec<(u16, &str)>) -> Self {
            Self { responses: Mutex::new(responses.into_iter().rev().map(|(s, b)| (s, b.to_string())).collect()), calls: Mutex::default() }
        }
    }

    impl Http for FakeHttp {
        fn get(&self, path: &str, query: &[(&str, String)]) -> Result<(u16, String), String> {
            let q: Vec<String> = query.iter().map(|(k, v)| format!("{k}={v}")).collect();
            self.calls.lock().unwrap().push(format!("{path}?{}", q.join("&")));
            Ok(self.responses.lock().unwrap().pop().expect("unexpected request"))
        }
    }

    const Q: Query = Query { artist: "Björk", title: "Jóga", album: "Homogenic", duration_s: 305.4 };

    #[test]
    fn retry_waits_follow_retry_after_with_a_cap() {
        assert_eq!(retry_wait(Some("3"), 1), Duration::from_secs(3));
        assert_eq!(retry_wait(Some("600"), 1), MAX_RETRY_WAIT);
        assert_eq!(retry_wait(None, 1), Duration::from_secs(2));
        assert_eq!(retry_wait(Some("Wed, 21 Oct 2026 07:28:00 GMT"), 2), Duration::from_secs(4));
    }

    #[test]
    fn exact_match_is_used_directly() {
        let http = FakeHttp::new(vec![(200, r#"{"plainLyrics":"All these accidents","syncedLyrics":"[00:12.00]All these accidents","instrumental":false}"#)]);
        let f = lookup(&http, &Q).unwrap().unwrap();
        assert_eq!(f.plain.as_deref(), Some("All these accidents"));
        assert!(f.synced.is_some());
        assert_eq!(http.calls.lock().unwrap()[0], "/get?artist_name=Björk&track_name=Jóga&album_name=Homogenic&duration=305");
    }

    #[test]
    fn falls_back_to_search_and_picks_closest_duration() {
        let search = r#"[
            {"duration":250.0,"plainLyrics":"Radio Edit","syncedLyrics":null},
            {"duration":303.0,"plainLyrics":"Album ohne Sync","syncedLyrics":null},
            {"duration":307.0,"plainLyrics":"Album mit Sync","syncedLyrics":"[00:01.00]x"},
            {"duration":305.0,"plainLyrics":"","syncedLyrics":null}
        ]"#;
        let http = FakeHttp::new(vec![(404, "{}"), (200, search)]);
        let f = lookup(&http, &Q).unwrap().unwrap();
        // 303 and 307 are both ~2 s away: the synced one wins; the empty 305 entry does not count.
        assert_eq!(f.plain.as_deref(), Some("Album mit Sync"));
        assert!(http.calls.lock().unwrap()[1].starts_with("/search?"));
    }

    #[test]
    fn nothing_close_enough_means_not_found_and_errors_are_reported() {
        let http = FakeHttp::new(vec![(404, "{}"), (200, r#"[{"duration":250.0,"plainLyrics":"Edit"}]"#)]);
        assert_eq!(lookup(&http, &Q).unwrap(), None);
        let http = FakeHttp::new(vec![(500, "oops")]);
        assert!(lookup(&http, &Q).unwrap_err().contains("500"));
    }

    #[test]
    fn instrumental_and_synced_only_hits() {
        let http = FakeHttp::new(vec![(200, r#"{"plainLyrics":null,"syncedLyrics":null,"instrumental":true}"#)]);
        assert!(lookup(&http, &Q).unwrap().unwrap().instrumental);
        let http = FakeHttp::new(vec![(200, r#"{"plainLyrics":null,"syncedLyrics":"[00:01.00]eins\n[00:02.00]zwei"}"#)]);
        assert_eq!(lookup(&http, &Q).unwrap().unwrap().plain.as_deref(), Some("eins\nzwei"));
    }

    fn write_wav(path: &Path) {
        crate::util::write_test_wav(path, 8000, 1, std::iter::repeat_n(0, 8000));
    }

    #[test]
    fn save_and_read_back_with_and_without_lrc_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        write_wav(&path);
        let item = SaveItem { track_id: 1, plain: "Zeile 1\nZeile 2".into(), synced: Some("[00:01.00]Zeile 1\n[00:03.50]Zeile 2".into()) };

        save_one(&path, &item).unwrap();
        assert!(!lrc_path(&path).exists());
        let l = read_lyrics(&path);
        assert_eq!(l.plain.as_deref(), Some("Zeile 1\nZeile 2"));
        assert!(l.lines.is_empty());

        std::fs::write(lrc_path(&path), lrc_contents(&item).unwrap()).unwrap();
        let l = read_lyrics(&path);
        assert_eq!(l.plain.as_deref(), Some("Zeile 1\nZeile 2"));
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.lines[1].time_ms, 3500);
    }

    #[test]
    fn lrc_in_the_tag_counts_as_synced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        write_wav(&path);
        super::super::tag_writer::write_lyrics(&path, Some("[00:01.00]eins\n[00:02.00]zwei")).unwrap();
        let l = read_lyrics(&path);
        assert_eq!(l.plain.as_deref(), Some("eins\nzwei"));
        assert_eq!(l.lines.len(), 2);
    }

    /// Real request: `cargo test -- --ignored lrclib_live --nocapture`
    #[test]
    #[ignore]
    fn lrclib_live() {
        let f = lookup(&UreqHttp::new(), &Query { artist: "Björk", title: "Jóga", album: "Homogenic", duration_s: 305.0 }).unwrap();
        println!("{f:?}");
        assert!(f.is_some());
    }
}
